/** Runs the server as a real process and talks to it with the official client. */

import { afterEach, beforeEach, expect, test } from 'bun:test';
import { join } from 'node:path';

import { Client } from '@modelcontextprotocol/client';
import { StdioClientTransport } from '@modelcontextprotocol/client/stdio';

const PROGRAM = join(import.meta.dir, 'server-process.ts');
let client: Client;

beforeEach(async () => {
  client = new Client({ name: 'test', version: '1' });
  const args = [PROGRAM, '300'];
  await client.connect(
    new StdioClientTransport({ command: process.execPath, args, stderr: 'ignore' }),
  );
});

afterEach(() => client.close());

test('the official client can list and call tools', async () => {
  const { tools } = await client.listTools();
  const byName = Object.fromEntries(tools.map((tool) => [tool.name, tool]));
  expect(Object.keys(byName).sort()).toEqual([
    'capture',
    'complete_items',
    'create_items',
    'get_item',
    'list_items',
    'list_tags',
    'sync_status',
    'trash_items',
    'update_items',
  ]);
  expect(byName.list_items?.annotations?.readOnlyHint).toBe(true);
  expect(byName.list_items?.inputSchema.required ?? []).toEqual([]);
  expect(byName.trash_items?.annotations?.destructiveHint).toBe(true);
  expect(byName.get_item?.inputSchema.required).toEqual(['id']);
  expect(client.getInstructions()).toContain('capture');

  const items = [{ title: 'קניות', list: 'next' }];
  const created = await client.callTool({ name: 'create_items', arguments: { items } });
  expect(created.structuredContent).toMatchObject({ result: items });
  const listed = await client.callTool({ name: 'list_items', arguments: { view: 'next' } });
  expect(listed.structuredContent).toMatchObject({ total: 1, items });
  expect(listed.content).toEqual([
    { type: 'text', text: JSON.stringify(listed.structuredContent) },
  ]);
});

test.each([
  ['get_item', { id: 'FFFFFFFF' }, 'No item with id'],
  ['get_item', {}, 'id'],
  ['list_items', { view: 'nonsense' }, 'view'],
  ['list_items', { viewer: 'next' }, 'viewer'],
  ['create_items', { items: [] }, 'items'],
  ['create_items', { items: [{ title: 'x', colour: 'red' }] }, 'colour'],
])('bad calls are explained to the model: %s %p', async (name, args, message) => {
  const result = await client.callTool({ name, arguments: args });
  expect(result.isError).toBe(true);
  expect(JSON.stringify(result.content)).toContain(message);
});

test('a slow write does not block other requests', async () => {
  const finished: string[] = [];
  const write = client
    .callTool({ name: 'create_items', arguments: { items: [{ title: 'x' }] } })
    .then(() => finished.push('write'));
  await client.callTool({ name: 'list_tags', arguments: {} }).then(() => finished.push('read'));
  await write;
  expect(finished).toEqual(['read', 'write']);
});

test('a write finishes even if the client leaves', async () => {
  // Stopping halfway would leave Everdo's import dialog open.
  const server = Bun.spawn([process.execPath, PROGRAM, '300'], { stdin: 'pipe', stderr: 'pipe' });
  const send = (message: object) =>
    server.stdin.write(`${JSON.stringify({ jsonrpc: '2.0', ...message })}\n`);
  const clientInfo = { name: 'test', version: '1' };
  const params = { protocolVersion: '2025-06-18', capabilities: {}, clientInfo };
  send({ id: 1, method: 'initialize', params });
  send({ method: 'notifications/initialized' });
  const call = { name: 'create_items', arguments: { items: [{ title: 'x' }] } };
  send({ id: 2, method: 'tools/call', params: call });
  await server.stdin.flush();
  await Bun.sleep(200);
  await server.stdin.end();
  expect(await new Response(server.stderr).text()).toContain('imports: 1');
});
