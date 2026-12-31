# How it works, and why

Everdo has no public API for editing. This is what is available, and what we use:

| Need | Interface | Status |
|---|---|---|
| Read | SQLite file, read-only | [Endorsed by the developer](https://forum.everdo.net/t/read-only-api-features/2006) |
| Add to inbox | `POST /api/items` | [Documented](https://everdo.net/docs/advanced/api/) |
| Edit, complete, move | JSON import | [Format](https://everdo.net/docs/advanced/json) and [upsert behaviour](https://everdo.net/docs/advanced/export) documented |
| Sync | Local network sync | [Documented](https://everdo.net/docs/sync/network/) |
| Second instance | `--dataDir`, `config.json` | [Documented](https://everdo.net/docs/advanced/cli-options) |

Rejected alternatives:

- **Writing to SQLite.** The developer
  [warns against it](https://forum.everdo.net/t/python-library-and-command-line-tool/4457):
  silent corruption, and no refresh in the app.
- **Speaking the sync protocol, or reading the app's source.** Undocumented, and Everdo's terms
  prohibit reverse engineering.

## The fragile part

JSON import only exists as a menu command, so `importer.ts` clicks it in the headless companion:
DevTools for the menu, xdotool for the native file dialog. It relies on:

- the element `#settings` and the menu text "Import Data as JSON"
- the dialog title "Import Everdo Json"

If an Everdo update changes these, reading, `capture` and sync keep working, and edits fail with a
clear error. Every write is checked in the database before a tool reports success.

```
lock ─▶ open menu ─▶ open dialog ─▶ type path ─▶ snapshot DB + write file ─▶ Enter ─▶ verify in DB
                                                 └─ as late as possible, see below
```

## Measured on Everdo 1.11.15

Everdo does not document these. `tests/e2e` guards the ones we depend on.

1. **Import replaces the whole row.** Omitted fields are wiped, including `notification_time`,
   which Everdo's own export leaves out. We therefore send every database column back, taken from
   a snapshot made just before confirming the dialog.
2. **Incremental sync skips old changes.** An imported item whose `changed_ts` is older than a
   peer's last sync never reaches that peer. Even `changed_ts = now` lost some edits to a race
   with the 5-second sync tick, so we date it 15 seconds ahead (`SYNC_MARGIN_SECONDS`).
3. **Conflicts resolve per field** by the newest `<field>_ts`, which we set truthfully.
4. **Items need `sync_id`** to replicate
   ([developer's advice](https://forum.everdo.net/t/migrating-from-rtm-would-this-help-others/1520)).
5. **Dates are local midnight**, stored as Unix time.
6. **Completing** sets `completed_on` and leaves `list` alone. A project's open actions stay open.
7. **The free version drops** imports that would exceed 5 projects, without any message.

8. **Everdo may read the import file after its dialog closes**, or so one lost write under heavy load
   suggested; we could not reproduce it. The file is therefore kept until the change is in the
   database.

## Security

- **The container is locked down** (`compose.yaml`): read-only, no new privileges, and only the two
  capabilities needed to write to `data/`. This matters because Everdo runs with its own sandbox
  off, as it does in the snap.
- **Only Everdo's sync port is reachable from outside**, and it refuses requests without the key.
  The DevTools port, which could control Everdo, listens on the container's loopback.
- **It runs as root inside the container.** With rootless Docker that is your own user, and any
  other user could not write to `data/`.
- **CI blocks an image that has a high or critical vulnerability with an available fix.** Debian
  has known ones without a fix, mostly in the libraries that Everdo's window needs.

## Keeping it light

Every MCP session is a separate process, so its memory multiplies.

- **Bun, compiled to one executable.** It brings SQLite, HTTP, WebSocket and a bundler, so the
  official MCP SDK and its schema library are the only dependencies. Precompiled bytecode and
  dropping unused SDK code keep startup short. Node.js needed about 8 MB more per session.
- **The database does the filtering and paging**, so a list never loads more than one page.
- **One renderer process and no window manager** in the companion.
- **`--no-zygote` breaks Everdo's window.** It looks like a large saving because nothing renders.

Measured with 4 open sessions next to a real Everdo, on a database of 2,000 items. "Private" is
what each further session costs.

| | Python, own protocol code (v0.1.0) | Python, MCP SDK | TypeScript, MCP SDK |
|---|---|---|---|
| Private memory, idle | 17 MB | 51 MB | **14 MB** |
| Private memory, after 500 reads | **20 MB** | 58 MB | 22 MB |
| Private memory, after 2 writes | 20 MB | 53 MB | **15 MB** |
| Resident memory (shared pages included), idle | **32 MB** | 73 MB | 40 MB |
| Start until the tools are listed | 0.40 s | 1.27 s | **0.30 s** |
| CPU to start | 0.28 s | 1.13 s | 0.26 s, then 0.3 s once while idle |
| CPU per read | 9.9 ms | 13.5 ms | **6.7 ms** |
| CPU per write | 79 ms | **77 ms** | 138 ms |

Reads are faster mostly because of the paging above, which the Python versions did not have.

## Remaining risk

If another computer's edit to the *same item* syncs in during the fraction of a second between the
snapshot and Everdo reading the file, that edit is overwritten on the companion.
