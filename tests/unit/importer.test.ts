import { expect, test } from 'bun:test';
import { existsSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

import { HeadlessImporter } from '../../src/importer.ts';

// "dialog" exists while the import dialog is open; Return closes it, like in Everdo.
const XDOTOOL = `#!/bin/sh
cd "$(dirname "$0")"
case "$1 $2" in
  search*) [ -e dialog ] && echo 1 ;;
  "key Return") rm dialog ;;
esac`;

test('the document outlives the dialog until the write is confirmed', async () => {
  const directory = mkdtempSync(join(tmpdir(), 'everdo-mcp-test-'));
  const documentPath = join(directory, 'import.json');
  const dialog = join(directory, 'dialog');
  writeFileSync(join(directory, 'xdotool'), XDOTOOL, { mode: 0o755 });
  process.env.PATH = `${directory}:${process.env.PATH}`;

  let menuIsOpen = false;
  using everdo = Bun.serve({
    port: 0,
    fetch(request, server) {
      if (server.upgrade(request)) return undefined;
      const webSocketDebuggerUrl = `ws://127.0.0.1:${server.port}/`;
      return Response.json([{ url: 'file:///everdo/index.html', webSocketDebuggerUrl }]);
    },
    websocket: {
      message(socket, data) {
        const { id, method, params } = JSON.parse(String(data));
        if (params.type === 'mouseReleased') {
          if (menuIsOpen) writeFileSync(dialog, '');
          menuIsOpen = true;
        }
        const visible = menuIsOpen || params.expression?.includes('#settings');
        const result = method === 'Runtime.evaluate' ? { value: visible ? [1, 1] : null } : {};
        socket.send(JSON.stringify({ id, result: { result } }));
      },
    },
  });

  const document = { items: [{ id: 'A1' }], tags: [] };
  let seen: unknown;
  await new HeadlessImporter(`http://127.0.0.1:${everdo.port}`, documentPath).run(
    () => document,
    async () => {
      expect(existsSync(dialog)).toBe(false);
      seen = JSON.parse(readFileSync(documentPath, 'utf8'));
    },
  );
  expect(seen).toEqual(document);
  expect(existsSync(documentPath)).toBe(false);
});
