import { beforeEach, expect, test } from 'bun:test';
import { existsSync, mkdtempSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

import { provision } from '../../src/provision.ts';

const SERVER = { EVERDO_API_KEY: 'abc123' };
let directory: string;
let path: string;

beforeEach(() => {
  directory = mkdtempSync(join(tmpdir(), 'everdo-mcp-test-'));
  path = join(directory, 'config.json');
});

const load = () => JSON.parse(readFileSync(path, 'utf8'));

test('server mode listens for other computers', () => {
  provision(directory, SERVER);
  expect(load()).toEqual({
    sync: { mode: 'master' },
    api: { enable: true, server: { host: '0.0.0.0', port: 11111, key: 'abc123' } },
  });
});

test('client mode joins an existing server', () => {
  provision(directory, {
    ...SERVER,
    EVERDO_SYNC_MODE: 'client',
    EVERDO_SERVER_HOST: 'desktop',
    EVERDO_SERVER_KEY: 'xyz789',
  });
  expect(load().sync).toEqual({
    mode: 'slave',
    server: { host: 'desktop', port: 11111, key: 'xyz789' },
  });
});

test('other settings survive, and the file becomes private', () => {
  writeFileSync(path, '{"archiveDays": 30, "sync": {"mode": "none"}}', { mode: 0o644 });
  provision(directory, SERVER);
  expect(load().archiveDays).toBe(30);
  // eslint-disable-next-line no-bitwise -- file modes are bit masks
  expect(statSync(path).mode & 0o077).toBe(0);
});

test.each([
  [{}, 'EVERDO_API_KEY'],
  [{ EVERDO_API_KEY: 'not-alnum!' }, 'alphanumeric'],
  [{ ...SERVER, EVERDO_SYNC_MODE: 'cloud' }, 'EVERDO_SYNC_MODE'],
  [{ ...SERVER, EVERDO_SYNC_MODE: 'client' }, 'EVERDO_SERVER_HOST'],
])('bad settings are explained: %p', (env, message) => {
  expect(() => provision(directory, env)).toThrow(message);
  expect(existsSync(path)).toBe(false);
});
