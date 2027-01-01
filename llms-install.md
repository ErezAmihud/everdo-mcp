# Installing everdo-mcp (guide for AI agents)

You are installing two things on the user's computer: the **companion**, a Docker container that
runs the user's own Everdo app without a window, and an entry in your MCP client's settings that
starts the server inside that container. `README.md` explains what the project does.

## 1. Check the computer

```bash
uname -sm                          # must be: Linux x86_64
docker compose version             # must succeed
docker info --format '{{.ServerVersion}}'   # must succeed without sudo
ls -d /snap/everdo/current /opt/Everdo      # one of them must exist
docker ps -a --filter name=everdo-companion # must list no container
```

- **Another system or processor:** stop and tell the user that it is not supported.
- **Docker or Everdo is missing:** ask the user to install it, because that needs their password.
  For Everdo: `sudo snap install everdo`.
- **The companion already exists:** it is installed. If it is stopped, run
  `docker start everdo-companion`. Continue with step 4.

Done when all five checks pass.

## 2. Ask the user

1. **Should Everdo on other computers sync with this one?** If yes, ask which LAN or Tailscale
   address of this computer to use; `hostname -I` lists the candidates. Everdo's terms forbid
   exposing the port to the internet or untrusted networks, so accept only a private address.
2. **Which folder should it live in?** Suggest the home folder. It will hold the user's tasks, so it
   must be permanent.

## 3. Start the companion

Run this in the folder from step 2:

```bash
curl -fL https://github.com/ErezAmihud/everdo-mcp/releases/latest/download/everdo-mcp.tar.gz | tar xz
cd everdo-mcp
scripts/setup.sh >/dev/null                  # this computer only
scripts/setup.sh 192.168.1.20 >/dev/null     # or: with the address from step 2
```

Run one of the two `setup.sh` lines. It prints the sync password, and `>/dev/null` keeps that out of
your context; errors still appear. The first run downloads the image, so allow it several minutes.

Done when `setup.sh` exits with 0. It waits until Everdo is healthy.

## 4. Add the server to your MCP client

Add it to the client you are running in. The server needs no keys or environment variables here.

Claude Code:

```bash
claude mcp add --scope user everdo -- docker exec -i everdo-companion everdo-mcp
```

Clients with a JSON settings file, such as Cline, Cursor or Claude Desktop: add this entry and keep
the existing ones.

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

Done when the `sync_status` tool returns a `mode`. Most clients load new servers only after a
restart; if yours does, ask the user to restart it and then try `sync_status`.

## 5. Hand over to the user

The companion starts with its own empty database, so the user's tasks appear only after their Everdo
app syncs with it. Only the user can do this, in the app. Tell them:

1. Back up first: menu ▸ Export Data as JSON.
2. Open Settings ▸ Sync and choose **Client**.
3. Enter the address, port and key. To see them, run this in the `everdo-mcp` folder:
   `grep -E '^EVERDO_(BIND_ADDRESS|PORT|API_KEY)=' .env`
4. Press Apply and restart Everdo.

An address of `127.0.0.1` works only for the Everdo app on this same computer.

Done when `sync_status` returns a number in `seconds_since_last_sync`.

## If something fails

| Symptom | Do |
|---|---|
| `unauthorized` or `denied` while pulling the image | Build it instead: delete the new `everdo-mcp` folder if it has no `data/`, run `git clone https://github.com/ErezAmihud/everdo-mcp`, then `setup.sh` from there as in step 3 |
| `port is already allocated` or `address already in use` | Another program, often an Everdo sync server, uses 11111. Set a free `EVERDO_PORT` in `.env` and run `setup.sh` again |
| `cannot assign requested address` | The address is not one of this computer's. Run `setup.sh` again with the right one |
| The companion is unhealthy or restarts | Read `docker logs --tail 50 everdo-companion` |
| Dates are off by a day | Set `TZ` in `.env` to the timezone of the user's computers, then run `docker compose up -d` |

Running `setup.sh` again is safe: it keeps `.env` and `data/`. Ask the user before you delete `data/`
or `.env`, which hold their tasks and the sync password.

An existing Everdo sync server, Everdo Pro, updating and uninstalling are covered in `README.md`.
