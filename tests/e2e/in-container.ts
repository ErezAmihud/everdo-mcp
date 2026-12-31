/** Runs inside a test container. Usage: in-container.ts sql <query> [parameter...] | text | ready */
import { Database } from 'bun:sqlite';

import { DevToolsPage } from '../../src/devtools.ts';
import { reachMainWindow } from '../../src/importer.ts';

const [command, query = '', ...parameters] = process.argv.slice(2);

if (command === 'sql') {
  using db = new Database('/data/db', { readonly: true });
  db.run('PRAGMA busy_timeout = 5000');
  const rows = db.query(query).all(...parameters);
  process.stdout.write(
    JSON.stringify(rows, (_, value) =>
      value instanceof Uint8Array ? value.toHex().toUpperCase() : value,
    ),
  );
} else {
  using page = await DevToolsPage.open('http://127.0.0.1:9222');
  if (command === 'ready') await reachMainWindow(page);
  else process.stdout.write(String(await page.find('(() => document.body.innerText)', '')));
}
