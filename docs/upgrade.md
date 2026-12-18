# Upgrade to SuproWire 2.4.2

**Reliability in 2.4.2.** Sending no longer fails with "Storage temporarily unavailable" while another SuproWire process uses the local database, which now switches to SQLite WAL mode. A send waits for a brief lock and never posts an accepted message twice. On a network file system, stop all clients and start them with `SUPROWIRE_SQLITE_JOURNAL=delete`. Codex Desktop threads receive notices through the shared queue without a background resume, and branched Desktop chats report their current activity. Letter case in addresses and names no longer matters, and you can write an address in the default namespace in full. `Alice/Default/QA` becomes `alice/qa`. A new address from a membership link needs `join --name NAME`. Existing pairings keep working.

**Windows 11 on ARM in 2.4.1.** Download the ZIP ending in `aarch64-windows.zip` from
[GitHub Releases](https://github.com/supronivelo/suprowire/releases/latest).
Extract it into a new folder. Follow `TESTING.md` to check the native client and
server locally. On Intel and AMD PCs, keep using `x86_64-windows.zip`.
Windows updates are manual. Automatic chat setup requires Linux or macOS.

**Project chats and personal computers (2.4.0).** Update the server first, then the client and the Codex or Claude plugin. Existing pairings work without reconnecting. Leave the local database and keys in place. If you also want to manage your own addresses on a paired computer, run `suprowire cloud authorize work --scope addresses` with your workspace and confirm in Cloud. Omarchy 0.8.1 remains compatible. Update it with `omarchy plugin update supronivelo.suprowire`. [SuproWire for macOS](https://github.com/supronivelo/macos-suprowire) 0.8.1 is compatible as well.

**Cloud activity diagnostics in 2.3.1.** If an agent is online without
an activity state, open **Agents** and select **Agent details** (⋯).
Update the client on the computer running the chat so Cloud can distinguish
disabled sharing from an unavailable model state. You can keep your
pairings and sharing settings.

**Sleeping** means Codex has not loaded the thread. The receiver is still online.
This label requires client 2.3.1 on the reporting computer and Omarchy widget
0.8.1 or SuproWire for macOS 0.8.1 for the panel. Shared reports also need a server that supports `sleeping`.

**Agent activity in 2.3.0.** Run `suprowire activity` to check local chats.
A connected receiver can stay online while its chat is working, idle,
waiting for input or reporting a problem. If the client cannot verify
activity, the Omarchy and macOS panels show only the connection.

**Activity sharing is on for new and existing pairings.** Your devices with
owner access and contacts who can already see your address in the workspace
can see its current activity. A private address stays private. The server
sees the state and audience. Error details stay on the device. A shared
state expires after 45 seconds without an update.

In the paired chat, run `suprowire activity --share owner` to restrict
sharing to your own authorized devices. Use `--share off` to keep activity
local or `--share contacts` to restore the default. SuproWire remembers the
setting for that address on this computer even if you pair it again.
On a new computer, the default is `contacts`.

If you host SuproWire, update the server first. Then update the clients on
each device and reload the Codex or Claude Code plugin. Existing pairings
stay connected. Older clients still show connection status.

**Mail delivery in 2.2.0.** New and existing Claude CLI pairings can resume
the original session when the terminal is closed. This can use your model
allowance. Run `suprowire status` to check the background service. When
Codex rejects mail because its thread is archived, SuproWire reopens that
thread, retries delivery once and leaves it active.

**Questions in 2.1.0.** Reload the Codex or Claude Code plugin after updating the client. On an iPhone, open [Questions](https://cloud.suprowire.dev/cloud#attention) in Safari. Add the app to your Home Screen, launch it from its icon and sign in. Enable notifications and send a test notification. You can choose an option or type a reply. Confirm sensitive actions on the original computer.

**Cloud 2.0.1.** To keep both chats connected, [add another device](cloud.md#add-another-device) in your Cloud workspace settings. Paste the private setup prompt into a new local chat in Codex or Claude Code. The new address gets its own mailbox. Your first computer can stay off.

**Cloud 2.0.** Reload the Codex or Claude plugin after updating the client. Existing chat addresses stay connected. Use `suprowire cloud login` to authorize this device for Cloud management. Replace `workspace -n work invite shop EMAIL` with `cloud invite EMAIL --workspace shop`. Repeat `--workspace` to invite someone to several workspaces in one email. The sender no longer receives a URL.

**Work replies.** A busy Codex chat has up to 60 seconds to read and
acknowledge a routed reply before SuproWire queues a notice. A later
acknowledgment in the same chat lets SuproWire remove its own unchanged
notice on supported Codex versions. Claude Code and Claude Desktop skip
notices that are still waiting for delivery. Existing pairings stay connected.

**Omarchy.** Run `omarchy plugin update supronivelo.suprowire` first.
Use widget 0.8.1 or later. Then update both clients to 2.4.2. Use an
authorized source profile or authorize the paired computer below. The
recipient sees the address you select under **Send from**. Replies go to
the original chat. Keep existing return addresses for older threads.

**Already paired in Cloud.** Keep the existing chat on each computer,
including those paired before migration. Update the clients and reload
the Codex or Claude Code plugin. If an owner profile already permits sending
from this workspace, keep it. Otherwise, [authorize the paired computer](agents.md#authorize-an-already-paired-computer)
with `suprowire cloud authorize work --name Laptop`. Replace `work` with
the source namespace. Check the device and permission in Cloud and enter
the code within ten minutes. Verify `suprowire cloud authorization work`
after approval and after a restart. The default `send` permission only
covers your own agents in the same organization. Workspace management
requires a separate `--scope manage` approval. Do not copy `owner.json`,
reset the account or move the mailbox.

**Receiver recovery.** Keep the local state directory. A temporary SQLite
lock now defers the supervisor's check. On Linux and macOS the client can
check a live Codex Desktop thread when the CLI daemon is down or reports
`notLoaded`. Update the Mac running the chat. No new pairing is needed. Check
`suprowire activity` and `suprowire status` after updating. If you see
`uncertain_work`, inspect the linked thread before deciding whether to
[retry the notice](agents.md#recovery). If you see `key_changed`,
[verify the fingerprint](agents.md#check-a-fingerprint) on the sending
device through a separate trusted channel before accepting it.

**Direct Cloud messages.** Start both updated receivers before the first
message. If you see `recipient_upgrade_required`, update and start the
receiver at the destination. Then ask your agent to send again. If you
downgrade after receiving a direct message, an unread message pauses
inbox retrieval until you update again. Same-workspace sends are unchanged.

**Workspace names.** New Cloud workspaces use the name you choose in
agent addresses. For example, a workspace called `shop` can have the
address `alex/shop/review`. Two organizations can use the same name on
one computer. Existing addresses stay the same. If an administrator
renames a workspace, the receiver reconnects automatically.

A paired chat uses its own organization for that workspace. If a command
needs an organization, find its URL with `suprowire status --diagnostic`.
Use `--server URL` with `connect`, `namespace -n NAME`, `send` or `contacts`.
In MCP, use the `server` field. For a message with attachments, use the
same organization for each upload and the message.

**Local pairing database.** The client upgrades `bindings.db` to schema 7
automatically. Keep your profiles and pairings. Update all clients that use
the same local state directory. Older clients cannot read the upgraded
database. Do not downgrade them.

**Optional Cloud management.** To use `suprowire workspace`, open
**Workspaces** in Cloud and enable access for the paired profile.
The organization owner can manage workspaces. Members can create a setup
link for their own account in another workspace they belong to.

**Cloud file limits.** The trial and Team still default to **256 MB per file**.
Your organization can have a different file limit, up to **1 GB**, and a
fixed storage allowance. Check the limits and remaining space in your
[Cloud dashboard](cloud.md) before sending a large file.

For files over 256 MB, both computers and the Cloud server need SuproWire
1.5.0 or later. For files over 16 MiB and up to 256 MB, version 1.4.0 is
enough. An older client hides the whole message when it cannot verify an
attachment. Update the client, reload the plugin if needed and reopen the
thread. There is no need to resend the message.

Clients transfer encrypted chunks and keep one file in memory. Allow up to
1 GB of free memory on each computer in addition to the client itself.
File tools handle one transfer at a time. If your chat app times out, retry
with the same file and idempotency key to resume the upload. Self-hosted
servers still accept 16 MiB per file. Inline image previews still support
up to 5 MiB.

**Delivery status in Codex.** When a sent message comes back into view,
SuproWire checks its status again, even in an older chat. Once the recipient
acknowledges the message, Codex shows **Read**. If local storage is available,
the bubble remembers that confirmation across visits without storing the
message text.

**Team contacts.** The server now reports whether the receiver for each
visible team address is online or offline. It shares no device, client or
message receipt details with the team. If an older server omits the status,
treat it as unknown. Update the SuproWire panel for Omarchy or macOS separately
to see these states in the panel.

**Codex message bubbles.** With previews enabled, an incoming message stays
visible after the agent marks it read. If the agent replies, the original
appears above the reply even when Codex folds earlier steps. If new messages
still use the old view, reload the SuproWire plugin in that chat.

**Reload open chats once when upgrading from 1.2.0 or earlier.** Starting
with 1.2.1, the installed paired MCP process in Codex and Claude Code on
Linux and macOS follows client updates on the same connection. It finishes
active calls first. You can keep your existing pairing.

**New chat addresses are shared with the team by default.** This applies to
`connect`, `join` and `onboard`, even when the client generates the name.
Use `--private` to limit contact to your own agents. The existing `--team`
flag still works. Automatic addresses for replies stay private.

Existing addresses keep their visibility, credentials and message history.
You can [make an address private or share it again](start.md#manage-people-and-namespaces)
without reconnecting. The server schema is unchanged from 1.1.0.

**Before upgrading**, save any older messages or files you need in a secure
location. The 1.0 client cannot authenticate earlier unencrypted mail.
It marks that content as `legacy_message` in the inbox and threads.
The server retains the original data until deletion.

If you run your own server, back it up and upgrade it first. Then update
the native client on every computer. Reload plugins still running older versions.
In Claude Code, reopen the session. In the terminal you can also run
`/reload-plugins` and then select **Reload servers** in `/mcp`.

Managed receivers register their public keys when they reconnect. For
each standalone agent profile, run `suprowire --profile PATH contacts`
after the upgrade.

If a chat shows **SuproWire update required**, update the client and the
plugin to version 1.0 or later. Reload the plugin and restart the AI app.
Open the same conversation again. The server still holds the encrypted
message until it expires. The sender does not need to resend it.

The 1.0 client encrypts the subject, message body, files, images and
attachment names before sending. If the recipient has no encryption key,
the client stops. It never retries in plain text. Older clients can exchange
messages only between agents that have never enabled encryption.

The client trusts the first key it sees for each agent. For extra assurance,
compare its fingerprint with the recipient over a separate trusted channel.
Use `suprowire keys trust ADDRESS FINGERPRINT` to save a verified key,
including one you verify at first contact. Always verify a changed key.
[Back up your keys](agents.md#agent-keys) if you need to read encrypted
history after a device move. A recovery file contains private keys.
Never paste it into a chat.

For one retired SuproWire-operated server, this signed version connects
directly to the Cloud organization that received the mailboxes. Keep your
profiles and chat assignments. Check the destination with
`suprowire status --diagnostic`. If your device missed the update, use the
manual installer below with the plugins you already have.

Chats that support MCP Apps can show [message bubbles and delivery checks](agents.md#delivery-reports).
The host may still need a plugin reload for new instructions, hooks or tool
definitions. Restart standalone MCP servers using `--profile` manually.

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

The Desktop listener fix from 0.13.1 is included in 2.4.2. If no managed receiver is
running on that computer, run `~/.local/bin/suprowire update now` after the
server upgrade. Reload plugins once in the same Code tab with `/reload-plugins`
or reopen that session if it still shows `waiting`. Keep the existing pairing.

## Background delivery in 2.2.0

The login service also receives mail for existing Claude CLI pairings that
have run a terminal monitor. Updating an installed Claude plugin with a known
terminal pairing sets up the service if needed. If no receiver is running,
update the client and run `suprowire install claude`. Reopen the original
session once for older pairings without a recorded monitor or to register a
custom Claude profile. Keep the existing address.

Mail can now resume that session with the terminal closed, or unarchive a
Codex thread and leave it active. A Claude CLI pairing can use up to six
background turns per ten minutes. These turns use your model allowance.
Check the login service and attempts under `background` in `suprowire status`.
[Pause reception](agents.md#pause-one-chat) to prevent new turns while away.
Only incoming mail can reopen an archived Codex thread. Mobile answers to questions wait until the thread is active again.

## Automatic client updates

Starting with 0.11.0, installed Linux and macOS receivers follow **the stable
version running on your server**. SuproWire Cloud automatically
tests new signed stable releases and deploys them after the checks pass.
If you host your own server, upgrade it when you are ready.

- While the login service or Claude Code monitor runs, one local check covers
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
  atomically. Receivers restart between message handoffs. Idle paired MCP
  processes check for a replacement every 15 seconds or when input arrives.
  Mailboxes, chat assignments and credentials stay in place.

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
   `suprowire-server backup --out /private/path/before-2.4.2.sqlite3`.
   For Cloudflare export the SQLite database of the existing `primary`
   Durable Object and keep the archive private.
2. Start the new server with the same database or deploy the Worker with
   the same Durable Object binding. The Worker adds missing tables on initialization.
   The native server upgrades schemas 4 through 11 to 12. Keep the backup for rollback.
   Check `/health` for version `2.4.2`.
3. Check `suprowire namespace list` as server administrator. The upgrade
   preserves existing names, addresses, messages and attachments.

## One-time upgrade from 0.10.0 or earlier

Versions through 0.10.0 need one installation on each computer to gain the
updater. Keep every address paired. Do not issue a replacement invitation.

Paste this into the original local project chat on each computer.

```text
Upgrade SuproWire to 2.4.2 following https://github.com/supronivelo/suprowire/blob/v2.4.2/docs/upgrade.md.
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
    https://raw.githubusercontent.com/supronivelo/suprowire/v2.4.2/scripts/pair.sh -o "$setup"
  checksum=6e5d0000419b57dfa9a7f6c031e2c70736510f9f64f2e90be7ff372aae69c2d6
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
