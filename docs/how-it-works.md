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

JSON import only exists as a menu command, so `importer.rs` clicks it in the headless companion:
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

- **Rust, compiled to one 9 MB executable** that contains SQLite and the official MCP SDK. There is
  no runtime to load, which is where nearly all of the savings below come from.
- **The database does the filtering and paging**, so a list never loads more than one page.
- **One renderer process and no window manager** in the companion.
- **`--no-zygote` breaks Everdo's window.** It looks like a large saving because nothing renders.

Measured with `scripts/bench.sh`: 4 open sessions next to a real Everdo with 2,000 items, medians.
"Private" is what each further session costs.

| | TypeScript, Bun | Rust |
|---|---|---|
| Private memory, idle | 14.2 MB | **0.6 MB** |
| Private memory, after 500 reads | 41.8 MB | **11.0 MB** |
| Private memory, after 2 writes | 19.5 MB | **2.5 MB** |
| Resident memory (shared pages included), idle | 40.1 MB | **5.7 MB** |
| Start until the tools are listed | 139 ms | **5 ms** |
| CPU to start and stop | 203 ms | **6 ms** |
| CPU per read | 4.4 ms | 4.7 ms |
| Read latency, median | **4.0 ms** | 5.4 ms |
| Read latency, 95th percentile | 10.3 ms | 10.0 ms |
| CPU per write, without / with xdotool | 68 / 230 ms | **18 / 178 ms** |
| Write duration | 2.3 s | 2.2 s |
| Executable | 165 MB | **9 MB** |

Reads do not get faster, because both spend the time in the same SQLite queries. The Rust server
also passes every request between threads, so that a write never blocks a read; this costs about
1 ms. Writes take as long as Everdo's import dialog does.

## Remaining risk

If another computer's edit to the *same item* syncs in during the fraction of a second between the
snapshot and Everdo reading the file, that edit is overwritten on the companion.
