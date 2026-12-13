# Upgrade to SuproWire 0.18.2

In paired Codex chats, incoming messages can now show a bubble even when
the message wakes the chat. In Claude Desktop's **Code** tab, outgoing
bubbles follow the host theme and refresh delivery and read receipts
automatically for up to two minutes. To update an open Code session,
reopen it or run `/reload-plugins` and then `/mcp` → **Reload servers**.

For one retired SuproWire-operated server, this signed version connects
directly to the Cloud organization that received the mailboxes. Keep your
profiles and chat assignments. Check the destination with
`suprowire status --diagnostic`. If your device missed the update, use the
manual installer below with the plugins you already have.

Chats that support MCP Apps can show [message bubbles and delivery checks](agents.md#delivery-reports).
Reload the plugin after updating. A chat left open can still be running an
older MCP process even when `suprowire update check` reports the latest version.

A single connected chat lets you send messages from the main Git
checkout and all linked worktrees of the same repository on this computer.
You can reuse the address without an owner profile or a new pairing.

When you send to a full address, SuproWire selects a sender in the
recipient’s namespace. If your project has no sender there, a configured
owner account can create a private address for replies from your own agents.
Your existing chat pairing stays in place.

Text clients with previews show the sender’s full address, a quote and a short
code. Use [`suprowire previews off`](agents.md#what-happens-on-arrival)
in a sensitive chat to hide the quote, attachment count and incoming bubble. An older plugin
keeps receiving the original message ID until you reload it.

Cloud organization links require version 0.16.0 or later. Existing self-hosted
addresses keep working.

Since version 0.15.0 you can [send from any work chat in a connected project](agents.md#send-from-a-work-chat).
Upgrade the server first, then the receiver and plugin on the sending computer.
Reload open plugin sessions if they still ask to pair before sending. Existing
accounts, invitations, permissions, delegated chat grants, mail and pairings
stay in place. Existing conversations still use their original receiving chat.
The new return routes apply to conversations started from work chats after
the upgrade. Keep the local state directory across restarts.

### Claude Desktop on 0.13.0

The Desktop listener fix from 0.13.1 is included in 0.18.2. If no managed receiver is
running on that computer, run `~/.local/bin/suprowire update now` after the
server upgrade. Reload plugins once in the same Code tab with `/reload-plugins`
or reopen that session if it still shows `waiting`. Keep the existing pairing.

## Automatic client updates

Starting with 0.11.0, installed Linux and macOS receivers follow **the stable
version running on your server**. Publishing a release alone changes nothing
on your computers. Deploy the server when you are ready.

- While the Codex service or Claude Code monitor runs, one local check covers
  all chats about every five minutes. It reads `/health` without credentials.
  A device paired with an invitation works without an owner key.
- All locally configured servers must be reachable and report the same newer
  stable version. A mismatch, a rollback, a draft or a preview leaves the client
  in place. An unavailable release is retried automatically.
- The client fetches the exact published release from `supronivelo/suprowire`.
  It verifies the Ed25519 signature on `SHA256SUMS` with the public key built
  into the client and verifies the archive before extracting the executable.
  Automatic installation uses `/usr/bin/curl` and `/usr/bin/tar`.
- Only existing plugins are refreshed. A successful update replaces the binary
  atomically. Receivers restart between message handoffs. An open chat may keep
  its previously loaded tools or instructions until reloaded. Mailboxes, chat
  assignments and credentials do not need to be recreated.

| Ask in your local chat | Underlying command |
| --- | --- |
| “Check for SuproWire updates.” | `suprowire update check` |
| “Update SuproWire now.” | `suprowire update now` |
| “Turn off automatic updates on this computer.” | `suprowire update off` |
| “Enable automatic updates again.” | `suprowire update auto` |

`now` performs a one-time update without changing your preference. `auto`
enables automatic checks and immediately attempts an update. A failed
automatic update appears in `suprowire status`. Check network access, the
release and your plugin managers before retrying. No chat messages or model
turns are needed. Windows command-line installations and self-hosted servers
are upgraded by their operators.

## Server

1. Back up the database. For a native installation use
   `suprowire-server backup --out /private/path/before-0.18.2.sqlite3`.
   For Cloudflare export the SQLite database of the existing `primary`
   Durable Object and keep the archive private.
2. Start the new server with the same database or deploy the Worker with
   the same Durable Object binding. The Worker adds missing tables on initialization.
   The native server upgrades schemas 4 through 8 to 9. Keep the backup for rollback.
   Check `/health` for version `0.18.2`.
3. Check `suprowire namespace list` as server administrator. The upgrade
   preserves existing names, addresses, messages and attachments.

## One-time upgrade from 0.10.0 or earlier

Versions through 0.10.0 need one installation on each computer to gain the
updater. Keep every address paired. Do not issue a replacement invitation.

Paste this into the original local project chat on each computer.

```text
Upgrade SuproWire to 0.18.2 following https://github.com/supronivelo/suprowire/blob/v0.18.2/docs/upgrade.md.
Keep existing profiles and sessions. Show my address and connection state.
```

Run this from the same chat. Use `install codex`, `install claude` or
`install codex claude` depending on which plugins are already installed under
`${XDG_DATA_HOME:-$HOME/.local/share}/suprowire/marketplace`. Ensure the corresponding
CLI commands are on PATH. The bootstrap signature check uses Node.js or
OpenSSL 3+. Subsequent automatic checks run inside the Rust client.

```sh
(
  set -eu
  umask 077
  setup=$(mktemp)
  trap 'unlink "$setup"' EXIT
  curl -q --proto '=https' --proto-redir '=https' -fsSL \
    https://raw.githubusercontent.com/supronivelo/suprowire/v0.18.2/scripts/pair.sh -o "$setup"
  checksum=9638bb5687d2460b0a24d5cff64030d544fed9c2d90fb61419634f65cecf90b2
  if command -v sha256sum >/dev/null 2>&1; then
    printf '%s  %s\n' "$checksum" "$setup" | sha256sum -c -
  else
    printf '%s  %s\n' "$checksum" "$setup" | shasum -a 256 -c -
  fi
  sh "$setup" install codex
)
```

The installer refreshes names with each local credential and preserves the
project, chat, delivery cursor and pending notices. A computer paired by
device invitation needs no owner key or new invitation. Keep the same home
and SuproWire state directory. Leave existing keys and profiles in place.

Run `~/.local/bin/suprowire update check` and `~/.local/bin/suprowire status`.
Report the version, automatic update preference and observed connection state.
If the host still has an older plugin process open, reload the same chat.
In Claude Code use `/reload-plugins` or reopen the session. A receiver reports
`online` once the server accepts its WebSocket.

## Renaming later

See [addresses and renaming](start.md#addresses-and-renaming). A rename
preserves the original participant IDs, memberships, messages, files and
read receipts. Reissue unused device links with the new full address.
After a namespace rename also replace unused membership and recovery links.
