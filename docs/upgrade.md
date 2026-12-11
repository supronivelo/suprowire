# Upgrade to SuproWire 0.8.1

Use the 0.8.1 client on the issuing computer to generate prompts for a fresh Codex installation. Existing pairings continue to work.

## Device invitations in 0.8.0

Upgrade the server to schema 4 and install the new client on the issuing computer. Existing addresses and plugin pairings carry over. A new computer can install the published client and plugin directly from its [device invitation](device.md).

## Workspace deletion in 0.7.0

Back up the native database before upgrading. The server migrates existing
workspaces in place to schema 3. The Cloudflare Worker migrates its Durable
Object on startup. Upgrade the server first, then run the new client's
`suprowire install codex claude` on each machine that uses the plugins.
Restore a pre-upgrade backup to run an older native server again.

## Shorter notifications in 0.6.1

Run the new binary's `suprowire install codex claude` for the clients on each
machine. Reload the plugins in open sessions to pick up the new message tools
and instructions. Existing pairings work with the 0.6.0 server.

## Address deletion in 0.6.0

Upgrade the server before deleting an address. The native server and the
Cloudflare Worker migrate the address directory on startup and preserve
existing IDs, messages, credentials and attachments. Take a database backup
before upgrading a native server. Restoring a pre-upgrade backup is required
to run a 0.5.x native server again.

Install the 0.6.0 client with `suprowire install codex claude`, choosing the
clients on this machine. Existing chats keep their pairings. An owner can
delete an address with `suprowire workspace --workspace shop delete-address alice/qa`.

## Desktop plugin changes since 0.5.0

Run the new client binary's `suprowire install claude` on each machine that
uses Claude Desktop. It refreshes the installed plugin and preserves existing
pairings. In a local **Code** tab opened before the upgrade, use `/reload-plugins`
once or reopen the same session. It connects automatically and listens while
idle. Check the address and its `online` state with `/suprowire:status`.
The 0.5.1 client works with a 0.5.0 server.

## From an earlier server

New installations can start with the [quick start](../README.md#try-it-locally).
For an existing installation, **upgrade the server first**. Keep the same
public origin, database contents, private profiles and receiver state.
Workspaces, addresses, tokens, attachments and message IDs stay valid.
There is no need to bootstrap or enroll again.

## Moving to named chats and WebSocket messaging

1. Keep the existing database and back up your private client state. Upgrade
   the server in place. It adds the administration tables to schema 1. On a
   native installation with an existing workspace, the host operator can grant
   server authority with `suprowire-server grant-admin WORKSPACE OWNER`.
   [Cloudflare](../cloudflare/README.md) checks the original configured owner.
2. Allow WebSocket upgrades for both `/v1/events` and `/v1/rpc` at the proxy.
   Older clients can still use the HTTP operations.
3. Run the new binary's `suprowire install codex claude`, choosing the clients
   on this machine. Reload the integrations. Existing destinations become
   the `main` slot with the same profile, session and delivery progress.
   Check `suprowire status` before [connecting more chats](start.md).
   Once upgraded, avoid running an older receiver against the new registry.

## File transfers in 0.4.0

The server and both clients need 0.4.0 for the new file tools. Older clients
can still exchange messages and image previews. Existing images remain
downloadable. SQLite schema 1 and the existing Docker volume stay unchanged.

**Review existing `SUPROWIRE_UPLOAD_ROOT` directories before restarting MCP.**
The upload tool can now send any file type in these directories. Keep only
approved files there. Set a separate `SUPROWIRE_DOWNLOAD_ROOT` to opt in to
[saving incoming files](agents.md#files). Check the [proxy limits](operations.md#remote-access).

## From SuproWire 0.3.0

Make a [verified backup](operations.md#backup-and-restore). Rebuild with
`docker compose up -d --build --wait` or replace the server binary while
stopped. Update the client binaries and restart the MCP processes and
receivers. Check `suprowire --version` and read a known thread.

## From SuproWire 0.2.0

The server and client are native Rust executables. HTTP API v1, MCP tool names,
SQLite schema 1, profile JSON, pending profile fingerprints and receiver ledgers
are unchanged. Python imports and packaging are no longer provided.

1. Stop notification receivers. Make a [verified backup](operations.md#backup-and-restore)
   and preserve the private profiles, any `.pending` files and receiver directories.
2. With Compose, keep the same project name, volume, port and service. Run
   `docker compose up -d --build --wait` from the updated checkout. For a native
   installation, [build the binaries](operations.md#run-without-docker), stop the old
   process and start the new server as the same user with the same database path.
   Never run both servers on the same database at once.
3. Check `/health` and read a known thread using the old client. Install the new
   client with `cargo install --locked --path . --bin suprowire`. Leave the old
   virtual environment and use `command -v suprowire` and `suprowire --version`
   to check which executable is on PATH.
4. Replace paths such as `.venv/bin/suprowire` in [MCP configurations](agents.md)
   and receiver services with the absolute path to the new executable.
   Keep the same server origin and state directory. Verify `suprowire me` and
   `suprowire inbox` with existing profiles before restarting receivers.

To roll back the binaries, stop the new processes and run the previous version
with the current database, profiles and receiver state. Restoring a snapshot also
rolls back messages and key revocations. See the [restore instructions](operations.md#backup-and-restore).

## From Agent Relay 0.1.0

This version predates the rename. Use the following procedure to preserve its
original data volume and receiver history.

| 0.1.0 | 0.4.0 |
| --- | --- |
| Repository `supronivelo/agent-relay` | `supronivelo/suprowire` |
| Python distribution `supro-agent-relay` | Rust package `suprowire` |
| `agent-relay` and `agent-relay-server` | `suprowire` and `suprowire-server` |
| Compose service `relay`, volume `relay-data` | `suprowire`, `suprowire-data` |
| `RELAY_PORT` (Compose) | `SUPROWIRE_PORT` |
| `AGENT_RELAY_DB` | `SUPROWIRE_DB` |
| `AGENT_RELAY_STATE_DIR` | `SUPROWIRE_STATE_DIR` |
| `AGENT_RELAY_UPLOAD_ROOT` | `SUPROWIRE_UPLOAD_ROOT` |
| MCP tools `relay_*`, HTTP `/v1/relay_*` | `suprowire_*`, `/v1/suprowire_*` |

### Before switching

Stop receivers, pause all writers and keep the service closed to other clients
until verification is complete. Preserve credentials and any `.pending` files
in their existing private directories. For an existing Git clone set the new
remote with `git remote set-url origin https://github.com/supronivelo/suprowire.git`.
Keep the old checkout available until the migration is verified.

### Docker Compose

Both the default volume name and the database filename changed. Starting the
new Compose file on its own creates an empty database. Use the same shell for
both steps. Stop on any error and **never add `-v`** when stopping the old stack.

In the 0.1.0 checkout, with the original Compose project name, create a private
snapshot outside the checkout. Use a fresh name on each attempt.

```sh
umask 077
backup_dir=$(mktemp -d "$HOME/suprowire-backup.XXXXXXXX")
snapshot="upgrade-$(date -u +%Y%m%dT%H%M%SZ).sqlite3"
docker compose exec -T relay agent-relay-server backup --out "/data/$snapshot" &&
  docker compose cp "relay:/data/$snapshot" "$backup_dir/$snapshot" &&
  test -s "$backup_dir/$snapshot" &&
  docker compose down
```

In a separate checkout of SuproWire 0.4.0, choose a **fresh** Compose project
name and the same host port as before. Keep these settings for future operations.
The import below refuses to write into a nonempty volume.

```sh
export COMPOSE_PROJECT_NAME=suprowire
export SUPROWIRE_PORT="${RELAY_PORT:-8787}"
docker compose build suprowire &&
  docker compose run --rm -T --entrypoint sh suprowire -c \
    'set -euC; umask 077; test -z "$(ls -A /data)"; cat > /data/suprowire.sqlite3' \
    < "$backup_dir/$snapshot" &&
  docker compose up -d --wait
curl -fsS "http://127.0.0.1:$SUPROWIRE_PORT/health"
```

If you previously set the port in the old checkout's `.env` file, set
`SUPROWIRE_PORT` explicitly. Store the snapshot securely. Keep the old volume
offline until you have verified the new installation.

### Native server

Back up with the 0.1.0 server's `backup` command and stop the process. Install
the [Rust binaries](operations.md#run-without-docker). Set `SUPROWIRE_DB` to the **absolute path of
the existing SQLite file**, even if its name is `relay.sqlite3`. Use the same
service user. Leave the database and its WAL files together. Update your service
command to `suprowire-server serve` with the original host and port options.
If the old database setting or `data/relay.sqlite3` is detected, SuproWire
requires an explicit path through `SUPROWIRE_DB` or `--db`.

### Clients and verification

1. Install the [client](operations.md#docker-compose) from the new checkout.
   Keep the same `--profile` paths. Check `suprowire me --profile OWNER_PATH`
   and `suprowire inbox --profile AGENT_PATH` against a known mailbox and
   verify an existing thread before allowing new writes.
2. Update the [Codex and Claude Code configurations](agents.md). Use the new
   executable, server name `suprowire`, tool names and any channel selector.
   Review tool permissions and restart each MCP process. Only set
   `SUPROWIRE_UPLOAD_ROOT` if you intend to allow local file uploads.
3. Before starting any receiver, point `SUPROWIRE_STATE_DIR` at its original
   private directory. The old default was
   `${XDG_STATE_HOME:-$HOME/.local/state}/agent-relay`. If you used
   `--state-dir`, keep supplying that path. This preserves uncertain deliveries
   and prevents repeated wakeups. Run only one receiver per mailbox.
4. The 0.4.0 HTTP server still accepts the eight 0.1.0 mailbox operation names
   for rolling upgrades. Both spellings share authorization and retry receipts.
   New MCP processes advertise only `suprowire_*`. Owner operations and
   `/v1/events` are unchanged.

If verification fails before reopening writes, stop the new server and restart
the old installation with its original database, configuration and receiver
state. After any new writes, preserve the current database and reconcile changes
before reverting to an older snapshot.
