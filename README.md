# everdo-mcp

Lets Claude (or any MCP client) manage your [Everdo](https://everdo.net) GTD lists. Changes made
by the MCP or in the Everdo app sync automatically between your computers, usually within 5 seconds.

```
 this machine                                       your other computers
┌──────────────────────────────────────────┐      ┌──────────────────────┐
│ Claude ──stdio──▶ everdo-mcp             │      │ Everdo desktop app   │
│                    │ read:  SQLite (ro)  │      │ Settings ▸ Sync:     │
│                    │ add:   HTTP API     │      │   Client             │
│                    │ edit:  JSON import  │      └──────────┬───────────┘
│                    ▼                     │                 │
│        Everdo "companion" (headless) ◀───┼── Everdo's own ─┘
│        sync server, port 11111           │   sync, every ~5 s
└──────────────────────────────────────────┘
```

The companion is your own installed Everdo app, running in Docker without a window. Every change
goes through Everdo itself, so its built-in sync does the rest. This is an unofficial project.

## Install

**With an AI agent:** paste this into Claude Code, Cline or a similar agent.

```
Install the Everdo MCP server by following
https://raw.githubusercontent.com/ErezAmihud/everdo-mcp/main/llms-install.md
```

**By hand:** follow the steps below.

You need Linux (x86-64), Docker with the compose plugin, and
[Everdo](https://everdo.net) installed, for example with `sudo snap install everdo`.

**1. Start the companion.** This creates an `everdo-mcp` folder that holds your settings and data.

```bash
curl -L https://github.com/ErezAmihud/everdo-mcp/releases/latest/download/everdo-mcp.tar.gz | tar xz
cd everdo-mcp
scripts/setup.sh                 # try it on this machine only
scripts/setup.sh 192.168.1.20    # or: this machine's LAN / Tailscale IP, to sync with others
```

**2. Connect your MCP client.** For Claude Code:

```bash
claude mcp add --scope user everdo -- docker exec -i everdo-companion everdo-mcp
```

For clients configured with JSON, such as Claude Desktop:

```json
{
  "mcpServers": {
    "everdo": {
      "command": "docker",
      "args": ["exec", "-i", "everdo-companion", "everdo-mcp"]
    }
  }
}
```

**3. Connect your other computers.** Back each one up first (menu ▸ Export Data as JSON). Then open
Settings ▸ Sync, choose **Client**, enter the address, port and key that the script printed, press
Apply and restart Everdo.

> Everdo's terms forbid exposing this port to the internet or untrusted networks. To sync across
> networks, use a VPN such as Tailscale.

**Update:** run the `curl` line again in the same parent folder, then `scripts/setup.sh`. Your
`.env` and `data/` are kept.
**Uninstall:** run `docker compose down` in the folder, then delete it. `data/` is this computer's
copy of your tasks.

## Tools

| Tool | Does |
|---|---|
| `list_items`, `get_item`, `list_tags` | Read lists, projects, notes and tags |
| `capture` | Add to the inbox (instant) |
| `create_items`, `update_items` | Create, edit, move, schedule, tag (about 3 s per batch) |
| `complete_items`, `trash_items` | Finish, reopen or trash |
| `sync_status` | Time since the last sync with another computer |

## Good to know

- **Free version:** Everdo allows 5 projects and silently drops the rest; the MCP reports it. For
  Pro, put your `everdo.key` file in `data/` (with `sudo` unless Docker is rootless) and run
  `docker compose restart`.
- **Timezone:** `TZ` in `.env` must match your computers, because Everdo stores dates as local
  midnight. Run `docker compose up -d` after changing `.env`.
- **After an Everdo update:** `docker compose restart` picks up the new version.
- **Already have a sync server?** Set `EVERDO_SYNC_MODE=client` and `EVERDO_SERVER_*` in `.env`.
- **Not supported:** creating repeating schedules, and Everdo's paid Encrypted Sync Service
  (untested).

## Resource use

Measured on Everdo 1.11.15 with one idle MCP session. Memory is what each part does not share.

| Part | Memory | CPU, idle |
|---|---|---|
| Companion: Everdo and its virtual screen, always on | about 170 MB | 1 to 3% of one core |
| MCP server, one per open session | 0.6 MB, 11 MB after many reads | none |

The first session adds about 5 MB that all sessions share. The image takes 540 MB on disk. To free
the companion's memory, run `docker compose stop`; sync and the MCP pause until
`docker compose start`.

## Development

Written in Rust, on the official [MCP SDK](https://github.com/modelcontextprotocol/rust-sdk). The
end-to-end tests are in TypeScript for [Bun](https://bun.com) 1.5 and only need the image.

```bash
scripts/setup.sh   # in a source checkout, builds and runs your code
cargo test         # unit tests
cargo fmt && cargo clippy --all-targets
bun install && scripts/e2e.sh   # real Everdo instances in Docker, about 2 minutes
scripts/bench.sh old=<image> new=<image>   # compares speed and memory
```

**Releasing:** raise `version` in `Cargo.toml` and merge to `main`. CI tests the image
against real Everdo instances and scans it with Trivy, then publishes it to GitHub's registry and
Docker Hub and creates the GitHub release. Docker Hub needs the repository variable
`DOCKERHUB_USERNAME` and the secret `DOCKERHUB_TOKEN`; without them it is skipped.

Design decisions and measured Everdo behaviour: [docs/how-it-works.md](docs/how-it-works.md).
