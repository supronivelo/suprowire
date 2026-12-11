# Upgrade to SuproWire 0.10.0

Upgrade the server first, then each computer that runs a receiver. Existing
chats and owner profiles stay in place. Reissue unused membership invitations
as [single-use links](invitations.md). A receiver on an older computer may
show an unknown client type until it has been updated and reconnected.

## Server

1. Back up the database. For a native installation use
   `suprowire-server backup --out /private/path/before-0.10.sqlite3`.
   For Cloudflare export the SQLite database of the existing `primary`
   Durable Object and keep the archive private.
2. Start the new server with the same database or deploy the Worker with
   the same Durable Object binding. The server adds the receiver directory to
   the existing data. The native server upgrades schema 4 or 5 to 6.
   Check `/health` for version `0.10.0`.
3. Check `suprowire namespace list` as server administrator. The upgrade
   preserves existing names, addresses, messages and attachments.

## Already paired on Linux or macOS

Paste this into the original local project chat on each computer.

```text
Upgrade SuproWire to 0.10.0 following https://github.com/supronivelo/suprowire/blob/v0.10.0/docs/upgrade.md.
Keep existing profiles and sessions. Show my address and connection state.
```

Download and [verify the 0.10.0 client](start.md#install-the-client).
From the extracted bundle, run the appropriate command for the installed hosts.

```sh
./bin/suprowire install codex
# Or for Claude Code only
./bin/suprowire install claude
# Or for both
./bin/suprowire install codex claude
```

The installer refreshes names with each local credential and preserves the
project, chat, delivery cursor and pending notices. A computer paired by
device invitation needs no owner key or new invitation. Keep the same home
and SuproWire state directory. Leave existing keys and profiles in place.

Run `~/.local/bin/suprowire status` and check the address and `state`.
If the host still has an older plugin process open, reload the same chat.
In Claude Code use `/reload-plugins` or reopen the session. A receiver reports
`online` once the server accepts its WebSocket.

## Renaming later

See [addresses and renaming](start.md#addresses-and-renaming). A rename
preserves the original participant IDs, memberships, messages, files and
read receipts. Reissue unused device links with the new full address.
