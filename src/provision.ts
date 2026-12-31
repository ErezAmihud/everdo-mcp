/** Writes the companion's sync and API settings into Everdo's documented config.json. */

import { chmodSync, existsSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

import { EverdoError } from './errors.ts';
import { log } from './log.ts';

type Env = Record<string, string | undefined>;

const DEFAULT_PORT = 11111;
// Everdo's own names for the modes its settings screen calls Server, Client and None.
const SYNC_MODES: Record<string, string> = { server: 'master', client: 'slave', none: 'none' };

export function provision(dataDir: string, env: Env): void {
  const mode = env.EVERDO_SYNC_MODE || 'server';
  if (!Object.hasOwn(SYNC_MODES, mode)) {
    const modes = Object.keys(SYNC_MODES).join(', ');
    throw new EverdoError(`EVERDO_SYNC_MODE must be one of ${modes}, not '${mode}'`);
  }
  const server = mode === 'client' && {
    host: required(env, 'EVERDO_SERVER_HOST'),
    port: port(env.EVERDO_SERVER_PORT),
    key: key(env, 'EVERDO_SERVER_KEY'),
  };
  const sync = { mode: SYNC_MODES[mode], ...(server && { server }) };
  const api = {
    enable: true,
    server: {
      // Inside the container; compose.yaml decides which host address publishes it.
      host: mode === 'server' ? '0.0.0.0' : 'localhost',
      port: DEFAULT_PORT,
      key: key(env, 'EVERDO_API_KEY'),
    },
  };
  const path = join(dataDir, 'config.json');
  if (existsSync(path)) chmodSync(path, 0o600);
  const config = existsSync(path) ? JSON.parse(readFileSync(path, 'utf8')) : {};
  writeFileSync(path, JSON.stringify({ ...config, sync, api }, null, 4), { mode: 0o600 });
  log(`Configured Everdo as sync ${mode} in ${dataDir}`);
}

function required(env: Env, name: string): string {
  const value = env[name];
  if (!value) throw new EverdoError(`${name} is not set`);
  return value;
}

function key(env: Env, name: string): string {
  const value = required(env, name);
  // https://everdo.net/docs/sync/network/ - other characters break connections.
  if (!/^[a-z0-9]+$/i.test(value)) throw new EverdoError(`${name} must be alphanumeric`);
  return value;
}

function port(value: string | undefined): number {
  const number = Number(value || DEFAULT_PORT);
  if (!Number.isInteger(number)) {
    throw new EverdoError(`EVERDO_SERVER_PORT must be a number, not '${value}'`);
  }
  return number;
}
