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

JSON import only exists as a menu command, so `importer.py` clicks it in the headless companion:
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

## Keeping it light

Every MCP session is a separate process, so its memory multiplies.

- **No MCP SDK at runtime.** Its type definitions cost about 46 MB per session, so `protocol.py`
  implements the small tools-only part of the spec. The tests run it against the official client.
  Together with the next point this took a session from 61 MB to 24 MB, and startup from 2.8 s to
  0.7 s.
- **Networking modules load on first use**, because many sessions only read.
- **One renderer process and no window manager** in the companion.
- **`--no-zygote` breaks Everdo's window.** It looks like a large saving because nothing renders.

## Remaining risk

If another computer's edit to the *same item* syncs in during the fraction of a second between the
snapshot and Everdo reading the file, that edit is overwritten on the companion.
