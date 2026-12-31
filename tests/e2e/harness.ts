/**
 * Two real Everdo instances: the companion (sync server) and a desktop (sync client).
 *
 * Run with scripts/e2e.sh (needs Docker and an installed Everdo app).
 */

import { afterAll, beforeAll } from 'bun:test';
import { join } from 'node:path';

import { Client } from '@modelcontextprotocol/client';
import { StdioClientTransport } from '@modelcontextprotocol/client/stdio';

const IMAGE = process.env.EVERDO_MCP_IMAGE ?? 'everdo-mcp:e2e';
const BUN_IMAGE = 'oven/bun:1.5.0-slim';
const APP_DIR = process.env.EVERDO_APP_DIR ?? '/snap/everdo/current';
const REPOSITORY = join(import.meta.dir, '../..');
// The same restrictions as in compose.yaml.
const LOCKED_DOWN = [
  '--read-only',
  ...['/tmp', '/run', '/root'].flatMap((path) => ['--tmpfs', path]),
  ...['--security-opt', 'no-new-privileges:true'],
  ...['--cap-drop', 'ALL', '--cap-add', 'DAC_OVERRIDE', '--cap-add', 'FOWNER'],
];
const SYNC_DEADLINE_MS = 25_000;
const STARTUP_MS = 180_000;

type Row = Record<string, string | number | null>;

export async function docker(...args: string[]): Promise<string> {
  const run = Bun.spawn(['docker', ...args], { stderr: 'pipe' });
  const [stdout, stderr] = await Promise.all([run.stdout.text(), run.stderr.text()]);
  if (await run.exited) throw new Error(`docker ${args[0]} failed: ${stderr}`);
  // Everdo logs to stderr, which `docker logs` passes through as such.
  return (args[0] === 'logs' ? stdout + stderr : stdout).trim();
}

export class Computer {
  readonly name: string;

  constructor(name: string) {
    this.name = name;
  }

  async start(network: string, env: Record<string, string>): Promise<void> {
    const settings = { TZ: 'Asia/Jerusalem', EVERDO_API_KEY: 'e2ekey', ...env };
    const variables = Object.entries(settings).flatMap(([key, value]) => ['-e', `${key}=${value}`]);
    const volumes = [`${APP_DIR}:/opt/everdo:ro`, `${REPOSITORY}:/repository:ro`, '/data'];
    await docker(
      ...['run', '--detach', '--init', '--shm-size=512m', '--name', this.name],
      ...['--network', network, '--health-interval=2s', ...LOCKED_DOWN, ...variables],
      ...volumes.flatMap((volume) => ['--volume', volume]),
      IMAGE,
    );
    await this.waitHealthy();
  }

  async waitHealthy(): Promise<void> {
    for (let second = 0; second < 60; second += 1) {
      const status = await docker('inspect', '--format', '{{.State.Health.Status}}', this.name);
      if (status === 'healthy') return;
      await Bun.sleep(1000);
    }
    throw new Error(`${this.name} is not healthy: ${await docker('logs', this.name)}`);
  }

  /** The image has no JavaScript runtime, so a container that shares its network and data helps. */
  run(...args: string[]): Promise<string> {
    const shared = ['--network', `container:${this.name}`, '--volumes-from', this.name];
    const script = '/repository/tests/e2e/in-container.ts';
    return docker('run', '--rm', ...shared, BUN_IMAGE, 'bun', script, ...args);
  }

  async sql(query: string, ...parameters: string[]): Promise<Row[]> {
    return JSON.parse(await this.run('sql', query, ...parameters));
  }

  async item(title: string): Promise<Row | undefined> {
    return (await this.sql('SELECT * FROM item WHERE title = ?', title))[0];
  }

  async keys(...keys: string[]): Promise<void> {
    for (let index = 0; index < keys.length; index += 1) {
      await docker('exec', this.name, 'xdotool', 'key', keys[index] ?? '');
      await Bun.sleep(600);
    }
  }

  async typeInboxItem(title: string): Promise<void> {
    await this.keys('Escape', 'i');
    await docker('exec', this.name, 'xdotool', 'type', '--delay', '15', title);
    await this.keys('Return');
  }

  /** Calls a tool through a new session, as MCP clients do. */
  async mcp<T = { id: string }[]>(name: string, args: Record<string, unknown>): Promise<T> {
    const client = new Client({ name: 'e2e', version: '1' });
    const command = { command: 'docker', args: ['exec', '-i', this.name, 'everdo-mcp'] };
    await client.connect(new StdioClientTransport(command));
    try {
      const options = { timeout: 120_000 };
      const { isError, content, structuredContent } = await client.callTool(
        { name, arguments: args },
        options,
      );
      if (isError) throw new Error(`${name} failed: ${JSON.stringify(content)}`);
      const value = structuredContent as { result?: T };
      return value.result ?? (value as T);
    } finally {
      await client.close();
    }
  }
}

/** Starts a synced pair for the calling test file. */
export function useComputers(): { companion: Computer; desktop: Computer } {
  const network = `everdo-e2e-${crypto.randomUUID().slice(0, 6)}`;
  const companion = new Computer(`${network}-srv`);
  const desktop = new Computer(`${network}-pc`);

  beforeAll(async () => {
    await docker('network', 'create', network);
    await companion.start(network, { EVERDO_SYNC_MODE: 'server' });
    await desktop.start(network, {
      EVERDO_SYNC_MODE: 'client',
      EVERDO_SERVER_HOST: companion.name,
      EVERDO_SERVER_KEY: 'e2ekey',
    });
    await desktop.run('ready');
  }, STARTUP_MS);

  afterAll(async () => {
    await docker('rm', '--force', '--volumes', companion.name, desktop.name);
    await docker('network', 'rm', network);
  }, STARTUP_MS);

  return { companion, desktop };
}

export async function eventually<T>(
  condition: () => Promise<T>,
  description: string,
): Promise<NonNullable<T>> {
  const started = performance.now();
  while (performance.now() - started < SYNC_DEADLINE_MS) {
    const value = await condition();
    if (value) {
      console.error(`${description}: ${((performance.now() - started) / 1000).toFixed(1)}s`);
      return value;
    }
    await Bun.sleep(500);
  }
  throw new Error(`Not synced within ${SYNC_DEADLINE_MS} ms: ${description}`);
}
