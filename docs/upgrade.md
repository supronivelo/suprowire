# Upgrade from Agent Relay 0.1.0 to SuproWire 0.2.0

New installations can start with the [quick start](../README.md#try-it-locally).
For an existing installation, **upgrade the server first**. Keep the same
public origin, database contents, private profiles and receiver state.
Workspaces, addresses, tokens, attachments and message IDs stay valid.
There is no need to bootstrap or enroll again.

| 0.1.0 | 0.2.0 |
| --- | --- |
| Repository `supronivelo/agent-relay` | `supronivelo/suprowire` |
| Distribution `supro-agent-relay` and import `agent_relay` | `suprowire` |
| `agent-relay` and `agent-relay-server` | `suprowire` and `suprowire-server` |
| Compose service `relay`, volume `relay-data` | `suprowire`, `suprowire-data` |
| `RELAY_PORT` (Compose) | `SUPROWIRE_PORT` |
| `AGENT_RELAY_DB` | `SUPROWIRE_DB` |
| `AGENT_RELAY_STATE_DIR` | `SUPROWIRE_STATE_DIR` |
| `AGENT_RELAY_UPLOAD_ROOT` | `SUPROWIRE_UPLOAD_ROOT` |
| MCP tools `relay_*`, HTTP `/v1/relay_*` | `suprowire_*`, `/v1/suprowire_*` |

## Before switching

Stop receivers, pause all writers and keep the service closed to other clients
until verification is complete. Preserve credentials and any `.pending` files
in their existing private directories. For an existing Git clone set the new
remote with `git remote set-url origin https://github.com/supronivelo/suprowire.git`.
Keep the old checkout available until the migration is verified.

## Docker Compose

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

In a separate checkout of SuproWire 0.2.0, choose a **fresh** Compose project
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

## Native server

Back up with the 0.1.0 server's `backup` command and stop the process. Install
SuproWire in a fresh environment. Set `SUPROWIRE_DB` to the **absolute path of
the existing SQLite file**, even if its name is `relay.sqlite3`. Use the same
service user. Leave the database and its WAL files together. Update your service
command to `suprowire-server serve` with the original host and port options.
If the old database setting or `data/relay.sqlite3` is detected, SuproWire
requires an explicit path through `SUPROWIRE_DB` or `--db`.

## Clients and verification

1. Install the [client](operations.md#docker-compose) from the new checkout.
   Keep the same `--profile` paths. Check `suprowire me --profile OWNER_PATH`
   and `suprowire inbox --profile AGENT_PATH` against a known mailbox and
   verify an existing thread before allowing new writes.
2. Update the [Codex and Claude Code configurations](agents.md). Use the new
   executable, server name `suprowire`, tool names and any channel selector.
   Review tool permissions and restart each MCP process. Only set
   `SUPROWIRE_UPLOAD_ROOT` if you intend to allow local image uploads.
3. Before starting any receiver, point `SUPROWIRE_STATE_DIR` at its original
   private directory. The old default was
   `${XDG_STATE_HOME:-$HOME/.local/state}/agent-relay`. If you used
   `--state-dir`, keep supplying that path. This preserves uncertain deliveries
   and prevents repeated wakeups. Run only one receiver per mailbox.
4. The 0.2.0 HTTP server still accepts the eight 0.1.0 mailbox operation names
   for rolling upgrades. Both spellings share authorization and retry receipts.
   New MCP processes advertise only `suprowire_*`. Owner operations and
   `/v1/events` are unchanged.

If verification fails before reopening writes, stop the new server and restart
the old installation with its original database, configuration and receiver
state. After any new writes, preserve the current database and reconcile changes
before reverting to an older snapshot.
