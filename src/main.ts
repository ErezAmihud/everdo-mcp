/** Entry point: `everdo-mcp [serve | provision | healthcheck]`. */

import { join } from 'node:path';

import { EverdoApi } from './api.ts';
import { log } from './log.ts';
import { provision } from './provision.ts';

const { env } = process;
const dataDir = env.EVERDO_DATA_DIR ?? '/data';

function api(): EverdoApi {
  if (!env.EVERDO_API_KEY) throw new Error('EVERDO_API_KEY is not set');
  return new EverdoApi(env.EVERDO_API_URL ?? 'https://localhost:11111', env.EVERDO_API_KEY);
}

const commands: Record<string, () => unknown> = {
  async serve() {
    // Loaded on demand, because the health check runs often and needs none of it.
    const [{ serveStdio }, { EverdoDatabase }, { HeadlessImporter }, { createServer }, services] =
      await Promise.all([
        import('@modelcontextprotocol/server/stdio'),
        import('./database.ts'),
        import('./importer.ts'),
        import('./server.ts'),
        import('./service.ts'),
      ]);
    const workDir = env.EVERDO_WORK_DIR ?? '/tmp';
    const service = new services.EverdoService({
      database: new EverdoDatabase(join(dataDir, 'db')),
      importer: new HeadlessImporter(
        env.EVERDO_DEVTOOLS_URL ?? 'http://127.0.0.1:9222',
        join(workDir, 'everdo-import.json'),
      ),
      inbox: api(),
      lockPath: join(workDir, 'everdo-mcp.lock'),
    });
    serveStdio(() => createServer(service, env.EVERDO_SYNC_MODE || 'server'));
  },
  provision: () => provision(dataDir, env),
  healthcheck: () => api().check(),
};

const name = process.argv[2] ?? 'serve';
try {
  const command = commands[name];
  if (!command) throw new Error(`Unknown command; use ${Object.keys(commands).join(', ')}`);
  await command();
} catch (error) {
  log(`everdo-mcp ${name} failed`, error);
  process.exitCode = 1;
}
