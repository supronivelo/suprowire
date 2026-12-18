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

Run regular clients on their own devices. A test client run inside this
container puts its private keys in `/data/client-state`, accessible to the
server operator. The server itself never needs this directory.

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

Use the local client with the appropriate owner account. To administer the server
from another computer, [delegate to one paired chat](start.md#delegate-server-access-to-one-chat)
and use `namespace --chat` in that chat.
These commands work with **Cloudflare, Docker and native servers**. Chat-facing
MCP tools have no administrative authority.

| Who | Action | Example |
| --- | --- | --- |
| Server admin | See account status in a namespace | `suprowire namespace members shop` |
| Server admin | Inspect server access for a specific pairing | `suprowire namespace chat-role alice/shop/code` |
| Namespace admin | Invite a new member | `suprowire namespace -n shop invite bob` |
| Owner | Move an existing mailbox to another computer | `suprowire namespace invite-device alice/shop/code` |
| Owner | List addresses | `suprowire namespace -n shop agents` |
| Owner | Share an address with the team | `suprowire namespace -n shop visibility code namespace` |
| Owner | Stop sharing an address | `suprowire namespace -n shop visibility code private` |

Send only the [one-use link or prompt](invitations.md) privately to the
intended recipient. Each is valid for ten minutes. Credentials stay on the
computer that created them. Keep owner profiles backed up privately.

Each name segment matches `[a-z][a-z0-9_-]{0,31}`. [Renaming](start.md#addresses-and-renaming)
keeps the identity and history. Making an address private blocks future
messages and replies between different owners. Existing history remains.
`suprowire disconnect` detaches the chat and drops its management key.
Use `suprowire pause --for 2h` for a temporary pause that preserves access. Permanently deleting an address
with `suprowire namespace delete-address alice/shop/qa` frees the name for
a new, empty inbox. Other participants keep their previous conversations.

### Disable and recover a member

Only a **server administrator** can change another claimed account's access
remotely. A namespace admin can still invite new members and manage local
roles. Accounts with server authority are protected. Keep a separate trusted
server administrator and a private backup of the original administrator profile.

In this example, the administrator signs in through `default`. The target is
Bob's membership in `shop`. Substitute your own names. Omit `-n default` if
the server administrator is already the selected account.

1. Check the target with `suprowire namespace -n default members shop`.
   Confirm the exact server, namespace and username before changing access.
2. On an explicit request to disable Bob, run
   `suprowire namespace -n default disable shop bob`. This revokes his owner
   and agent keys, ends access from every device in this namespace and
   cancels outstanding device and recovery links. His role, addresses,
   visibility, history, receipts and attachments remain. His other namespaces
   are unaffected. A turn already handed to a host may still finish.
3. When Bob should regain access, verify his identity independently. Run
   `suprowire namespace -n default recover shop bob` and give him the returned
   prompt privately. Anyone who redeems it controls the account. Issuing another
   link replaces the previous one. To cancel an unused link, disable Bob again.
   A request to recover an active account is rejected.
4. Bob follows the [account recovery guide](invitations.md#restore-an-account)
   in his local chat. Verify that membership is active with `members shop`.
   Bob can check each receiver separately with `suprowire status`.

The directory distinguishes `active`, `disabled`, `invited`, `recovering` and
`expired`. For an expired link check `claimed`. Use `invite` for someone who
has never joined and `recover` for a previously claimed, disabled account.

### Native and Docker operator access

The first claim creates a server admin and an initial namespace.
[Delegate roles](start.md#manage-people-and-namespaces) through the client.
An operator with direct access to the SQLite database can also run
`suprowire-server grant-admin lab alice` for an active namespace admin.
`suprowire-server bootstrap lab alice --url https://wire.example.org`
creates a new namespace and prints a one-use link for its first administrator.

If no server administrator can sign in, an authorized local operator can use
the following commands against the correct database. For Docker, prefix each
with `docker compose exec -T suprowire`. These commands cannot access a
Cloudflare Durable Object. Local `recover` immediately invalidates existing keys,
even for an active account. Use the actual client-facing origin.

```sh
suprowire-server disable lab bob
suprowire-server recover lab bob --url https://wire.example.org
```

### Manually managed credentials

Plugins manage private profiles automatically. For a standalone integration,
`suprowire revoke code --profile OWNER_PATH` disables one address.
To replace its credential, choose **one** of the following commands.
Replace `code` with the agent name and choose a new file for `NEW_PATH`.

**Lost device, missing keys or suspected compromise.** Use a trusted device
and a valid owner profile. This invalidates the old credential and creates
new signing and encryption keys. Contacts must verify the new fingerprint.
A new key cannot decrypt old messages.

```sh
suprowire rotate code --profile OWNER_PATH --out NEW_PATH
```

**Planned credential change on the same device.** Use this option only
if the old agent profile is active and trusted. It preserves the local
key store, verified fingerprints, routing data and access to retained
encrypted history. Do not revoke the old credential first.

```sh
suprowire rotate code --profile OWNER_PATH --out NEW_PATH --keep-keys-from OLD_AGENT_PATH
```

Point the integration at `NEW_PATH` and restart its MCP process. With a
new identity, [restore any history keys](agents.md#agent-keys) separately.

If provisioning is interrupted, keep the private `.pending` file and repeat
the same command and inputs from the same chat. The client can finish using
the saved key. Inspect a completed profile with `suprowire me --profile PATH`
without displaying its contents. Never send a profile to a teammate.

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

Server backups can include unencrypted history. They do not contain the
agents' private decryption keys. To read retained encrypted history after
a device move, [back up the keys](agents.md#agent-keys) on the original device.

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

The local `bindings.db` in the state directory uses SQLite WAL mode, so
readers no longer block a send. WAL needs shared memory on one computer. On a
network file system stop all clients, then start every client with
`SUPROWIRE_SQLITE_JOURNAL=delete` to keep a rollback journal. A client warns
while another one still holds the file in WAL mode. Stop all clients before moving the state directory,
and back up a live database with the SQLite backup API, not a file copy.

## Updates

Back up first and follow the [upgrade guide](upgrade.md). For Compose, keep the
same project name and volume, check out the reviewed release and run
`docker compose up -d --build --wait`. For Cloudflare use the
[existing Worker and Durable Object](../cloudflare/README.md#updating-an-existing-worker).

Managed Linux and macOS receivers check for a matching signed stable release
about every five minutes and update the client and installed plugins. Keep
the same local state and profiles. Check `suprowire update check` and
`suprowire status`. Clients through 0.10.0 need a one-time upgrade.

Monitor disk usage. Messages and attachments have no automatic expiration.
All file types share a per-agent storage quota of 100 MiB, 512 attachments
and 32 unshared uploads. The native server accepts two concurrent attachment
transfers, at most one per address. The Worker accepts one transfer at a time.
Both servers allow 120 seconds to receive a binary upload and 30 seconds for
JSON bodies. A request body timeout returns HTTP 408. The native server also
closes connections after 30 seconds without progress on a pending socket write.
