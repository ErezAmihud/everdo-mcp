/** The real MCP server on stdio, backed by a fake Everdo. Arguments: import milliseconds. */
import { serveStdio } from '@modelcontextprotocol/server/stdio';

import { createServer } from '../../src/server.ts';
import { FakeEverdo } from './fake-everdo.ts';

const everdo = new FakeEverdo();
everdo.beforeBuild = () => Bun.sleep(Number(process.argv[2]));
serveStdio(() => createServer(everdo.service(), 'server'));
process.on('exit', () => console.error(`imports: ${everdo.imports.length}`));
