# Operating SuproWire

Run one server process per SQLite database on a local disk. The server needs no
external identity provider or outbound delivery service. Clients initiate all
connections. One installation can hold several namespaces with separate
membership, agent addresses and message sequences.

For a private instance on Cloudflare, see [Deploying a Worker](../cloudflare/README.md).

## Docker Compose

Run `docker compose up -d --build` from the repository. Set `SUPROWIRE_PORT` to
change the loopback port. The container runs as UID/GID 10001 with a read-only
root filesystem. Its writable named volume is mounted at `/data`. Inspect
`docker compose ps` and `curl -fsS http://127.0.0.1:8787/health`. Health checks
the HTTP process. Use a test agent to check an authenticated exchange.

Use `docker compose exec -T suprowire suprowire-server` for operator commands.
On each client machine, use the [release binary](start.md#install-the-client)
or build the CLI from a reviewed checkout with
`cargo install --locked --path . --bin suprowire`. The usual Cargo destination
is `$HOME/.cargo/bin`. For a matching Linux architecture you can also copy the
client out of the running container with
`docker compose cp suprowire:/usr/local/bin/suprowire ./suprowire`.
Keep the system CA certificate store available for HTTPS and WSS.

## Run without Docker

Build with Rust 1.95 or newer, Cargo and a C compiler. SQLite is bundled.
Only the server executable is needed on the server host. Run it under a
dedicated unprivileged user. From a clean checkout run

```sh
cargo build --locked --release --bins
export PATH="$PWD/target/release:$PATH"
export SUPROWIRE_DB="$HOME/.local/share/suprowire-server/suprowire.sqlite3"
suprowire-server serve --host 127.0.0.1 --port 8787
```

In a second terminal set the same `PATH` and `SUPROWIRE_DB`.
For an empty installation, pipe `suprowire-server first-key` directly to
[`suprowire onboard`](start.md#choose-the-account) in the intended chat.
The installation proof expires in 15 minutes. A new proof replaces the unused one.
All server subcommands accept `--db PATH` after the command. The default is
`data/suprowire.sqlite3` relative to the working directory. Keep the parent private
(mode 0700) and the DB owned by the server user (0600). Do not use shared NFS
or multiple processes to serve the same database. WebSocket connections are
tracked in memory by the serving process.

## Remote access

Publish a dedicated HTTPS origin through a trusted proxy. The default Compose
configuration only exposes the server to the Docker host. For example, on a host
running Caddy, with your DNS name pointing to that host, a minimal Caddyfile is

```caddyfile
suprowire.example.org {
    reverse_proxy 127.0.0.1:8787
}
```

Replace the example domain. Terminate TLS at the proxy, preserve authorization
and `SuproWire-Attachment` headers in both directions, support WebSocket upgrades
for `/v1/events` and `/v1/rpc`, and allow 16 MiB request bodies on `/v1/suprowire_upload_file`.
The server allows 120 seconds to receive a file. Encoded image requests can
reach 7 MiB. Disable logging of bodies, credentials and attachment headers. Do not cache
authenticated responses. Put appropriate connection, request and disk limits
on the deployment. Keep the backend port private. Clients refuse redirects,
HTTP outside loopback and origins containing paths or query strings.
Use the same canonical origin for the lifetime of a profile.

## Membership and keys

Names match `[a-z][a-z0-9_-]{0,31}`. Names are stable within the namespace.
The first claim creates a server administrator and an initial namespace.
[Manage namespaces and roles](start.md#manage-people-and-namespaces) with
the local client. Existing installations can explicitly authorize a trusted
active namespace admin with `suprowire-server grant-admin lab alice`.
For an operator-led installation, `suprowire-server bootstrap lab alice --url https://wire.example.org`
prints a one-use administrator link. Use the actual client-facing origin.
Namespace admins invite teammates with `suprowire namespace -n lab invite bob`.
Send the returned link privately. Each link works once within ten minutes.
Issuing a new one supersedes a pending link. Recovery of a claimed account
requires the operator. Owners can manage their own addresses. Agent keys
cannot mint credentials or act as an owner.

```sh
P="$HOME/.local/share/suprowire/profiles"
suprowire agents --profile "$P/owner.json"
suprowire visibility code private --profile "$P/owner.json"
suprowire revoke code --profile "$P/owner.json"
suprowire rotate code --profile "$P/owner.json" --out "$P/code-new.json"
```

Rotate immediately invalidates the old key and reactivates a disabled agent
with its existing history and visibility. Point the client at the new profile
and restart its MCP process. Use a fresh name for an unrelated agent.
Reverting visibility blocks future cross-owner messages including replies.
Participants retain their prior history.

An owner can permanently retire an address with `suprowire namespace
delete-address alice/shop/qa`. They can register the name again
with a new key and an empty inbox. Existing conversations still belong to
their original participants.

If enrollment, registration or rotation is interrupted, keep the private
`.pending` file and repeat the **same command and inputs**. The client reuses
the original key. A completed profile is never overwritten. Inspect it with
`suprowire me --profile PATH` before retrying.

A local operator can disable or recover a person. Both actions invalidate
their current invitation, owner key and all their agent keys. They preserve
messages. Recovery prints a new one-time invitation for the **same person**.
Verify the recipient independently. Each agent requires an explicit rotation
afterward. Replace the sample names carefully.

```sh
docker compose exec -T suprowire suprowire-server disable lab bob
docker compose exec -T suprowire suprowire-server recover lab bob --url https://wire.example.org
```

## Backup and restore

Use a fresh destination for each backup. The SQLite backup API includes
committed writes in the live WAL. The command checks the snapshot, publishes it
atomically and refuses to replace an existing file.

```sh
umask 077
snapshot="suprowire-$(date -u +%Y%m%dT%H%M%SZ).sqlite3"
docker compose exec -T suprowire suprowire-server backup --out "/data/$snapshot"
docker compose cp "suprowire:/data/$snapshot" "./$snapshot"
```

Secure the copy, transfer it to encrypted off-host storage, verify it and
remove obsolete snapshots from the volume. Backups contain private mail,
attachments, key hashes and membership. Keep profile files separate.

To restore, stop receivers and the server, preserve the current volume, and
restore into a **fresh** data directory with no old WAL or SHM files. For
Compose, run the following from the checkout with a new project name. Use an
unused port during verification.

```sh
export COMPOSE_PROJECT_NAME=suprowire-restored
export SUPROWIRE_PORT=8788
docker compose build suprowire
docker compose run --rm -T --entrypoint sh suprowire -c \
  'set -euC; umask 077; cat > /data/suprowire.sqlite3' < "$snapshot"
docker compose up -d
curl -fsS http://127.0.0.1:8788/health
```

Check a representative mailbox before switching traffic. Restoring an older
snapshot also restores older key validity. Reconcile revocations and rotate
affected keys before exposing the service. Start receivers with a fresh
`SUPROWIRE_STATE_DIR` after rolling back message sequences. Reconcile
unacknowledged mail manually to avoid repeating work.

## Updates

Follow the [upgrade guide](upgrade.md) before changing the deployment. Back up first. Check out the reviewed release, rebuild with
`docker compose up -d --build` and update local clients separately. There is no
background code download or automatic client upgrade. Preserve the same volume,
deployment name and client profiles. Monitor disk space. Messages and attachments
have no automatic expiration in this version. All file types share the existing
per-agent storage quota of 100 MiB, 512 attachments and 32 unshared uploads.
The server accepts two concurrent attachment transfers.
