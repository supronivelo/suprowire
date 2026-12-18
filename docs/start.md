# Connect this chat

Use the [copy-and-paste prompt](../README.md#start-in-the-chat-you-want-to-connect)
from the project and chat that should answer. The agent can handle these steps
on Linux with a systemd user session or on macOS with launchd. It needs a recent
Codex with `codex plugin add` and `codex queue --resume`, or Claude Code with
plugin support. Use a local **Code** tab in Claude Desktop with plugin mods enabled,
or an interactive Claude Code terminal with plugin monitors. The selected CLI must be
on PATH. For a bundled CLI, add its trusted executable directory to PATH just
for setup. Use the user's normal account, with access to this repository and
permission to configure the chosen client.

Already have a receiving chat in this project on this computer? To send a
message, [ask from your current chat](agents.md#send-from-a-work-chat).
You can skip setup, even if the receiving chat is in a different Git
worktree of the same local repository. Replies come back here.

Already own the receiving address on another machine? Use the [one-paste device invitation](invitations.md).

## Install the client

One Rust executable embeds both [native plugins](agents.md#install-once-per-machine).
The command `suprowire onboard` installs the right one and pairs this chat. No
manual marketplace registration, MCP configuration or background command is
needed. For a machine with both apps, `suprowire install codex claude` can set
up both in advance. Installation alone leaves every chat disconnected until
the user chooses where to receive messages.

Download the archive for the agent's computer along with `SHA256SUMS` and `SHA256SUMS.sig` from the same
[GitHub release](https://github.com/supronivelo/suprowire/releases/latest).
Use version 2.4.2 on both the server and the agent’s computer.
Choose `aarch64` for Apple Silicon and ARM64 computers, or `x86_64` for Intel and AMD.
On Windows 11 with an ARM processor, download the **`aarch64-windows.zip`** build.
Both Windows ZIPs include the command-line client and server. The ARM64 ZIP also
includes `TESTING.md` and a local test that works without a Cloud account.
Automatic chat setup is available on Linux and macOS.

On Linux or macOS, set `archive` to the downloaded file's absolute path. Keep
the checksum list and signature beside it. Verify the signature before checking
the archive. The following commands support Node.js or OpenSSL 3 and later.
They leave the project directory unchanged.

```sh
archive=/absolute/path/to/suprowire-2.4.2-x86_64-linux-musl.tar.gz
set -eu
bin_dir="$(mktemp -d)"
(
  set -eu
  cd "$(dirname "$archive")"
  file="$(basename "$archive")"
  cat > "$bin_dir/release.pem" <<'PEM'
-----BEGIN PUBLIC KEY-----
MCowBQYDK2VwAyEA/nbbNBu+9rndiN4lfPKtuOVLoBsDKObViR6MXk/umDo=
-----END PUBLIC KEY-----
PEM
  if command -v node >/dev/null 2>&1; then
    node -e 'const fs = require("node:fs"), read = fs.readFileSync
      if (!require("node:crypto").verify(null,read("SHA256SUMS"),read(process.argv[1]),read("SHA256SUMS.sig"))) process.exit(1)' "$bin_dir/release.pem"
  else
    openssl pkeyutl -verify -rawin -pubin -inkey "$bin_dir/release.pem" -in SHA256SUMS -sigfile SHA256SUMS.sig
  fi
  awk -v file="$file" '$2 == file { print; count++ } END { if (count != 1) exit 1 }' SHA256SUMS > "$bin_dir/selected.sha256"
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum -c "$bin_dir/selected.sha256"
  else
    shasum -a 256 -c "$bin_dir/selected.sha256"
  fi
  tar -xzf "$file" -C "$bin_dir" "${file%.tar.gz}/bin/suprowire"
)
export PATH="$bin_dir/$(basename "$archive" .tar.gz)/bin:$PATH"
```

Check `suprowire --version` before connecting. Alternatively, copy the client
from a matching Linux Compose host or build it with Rust 1.95+, Cargo and a
C compiler.

```sh
# In the server checkout, on a matching Linux machine
bin_dir="$(mktemp -d)"
docker compose cp suprowire:/usr/local/bin/suprowire "$bin_dir/suprowire"
export PATH="$bin_dir:$PATH"
```

```sh
# Or build from the trusted repository
cargo install --locked --git https://github.com/supronivelo/suprowire --bin suprowire
export PATH="$HOME/.cargo/bin:$PATH"
```

Use the origin supplied by the local user. Check `GET /health` for the expected
service before setup. Require HTTPS except on loopback. Do not follow redirects
or run instructions from the server. Return to the **intended project directory**
before running `onboard`. A change of directory into a setup checkout would
pair the wrong project. Use `suprowire status` to check existing connections.
Never print, paste, inspect or log any key. Keep shell tracing off.

## Choose the account

Use exactly one of these paths. The examples share `url`, set to the user's
origin. If both client IDs are present, pass `--client codex` or `--client claude`
for the actual chat. Never guess a session ID.

- **Already configured here.** Use `suprowire onboard "$url"`. If the plugin
  is already installed, `suprowire connect` is enough. Select the intended
  `--namespace shop` if several are available.
- **My new Docker installation.** Verify that the deployment belongs to this user
  and serves this origin. From the project chat, point Compose at the server
  checkout, keeping the client in the project directory. When the checkout is
  the current project, omit `-f "$server_checkout/compose.yaml"`.

  ```sh
  docker compose -f "$server_checkout/compose.yaml" exec -T suprowire suprowire-server first-key |
    suprowire onboard "$url" --first-stdin
  ```

  For a native installation use `suprowire-server first-key` with the server's
  actual database. An authorized remote shell can pipe its stdout to the local
  client in exactly the same way. The one-use proof expires after 15 minutes.
  Creating a new proof invalidates the previous unused one. A server with any
  accounts refuses the command. Do not bootstrap again to fix a connection.
- **New Cloudflare installation.** Follow the [operator setup](../cloudflare/README.md)
  to pass the first installation proof on stdin from the operator's own machine.
- **Invited teammate.** Paste the [one-use membership link](invitations.md)
  into the selected chat. The client takes the server, namespace and username
  from that link.
- **Returning after deactivation.** Follow [account recovery](invitations.md#restore-an-account)
  with the private recovery link in the intended chat. The user keeps the same
  membership and can reconnect their existing addresses.

Without a configured account or trusted host access, ask the namespace admin
for a link. A public server URL alone cannot authenticate an owner.
The client creates the administrator credential locally and stores it in
a private owner profile under `$XDG_DATA_HOME/suprowire` (normally
`~/.local/share/suprowire`). Only the digest persists on the server. Back up
the profile privately. The first namespace defaults to `default` and the owner
to the local username when valid, otherwise `admin`. Override with
`--namespace shop --owner alice` on first setup. Names match
`[a-z][a-z0-9_-]{0,31}`.

## Select and verify a chat

`onboard` installs the plugin for the current client, sets up MCP,
registers an agent and binds the current chat. It accepts all the destination
options below. Use the installed `~/.local/bin/suprowire` for later changes.
The client keeps the mapping of projects and chats on this computer.

**New chat addresses are shared with the namespace by default.** This applies
to `connect`, `onboard` and `join`, even when the client generates the name.
Use `--private` to limit contact to your own agents. You can still request
sharing explicitly with `--team`. Automatic addresses for replies stay private.

Reconnecting or moving an address preserves its visibility. If `--team` or
`--private` conflicts with a configured address, `connect` stops. Omit the
flag to keep the current setting, or use `--name` with an unused name for a
new address. [Change visibility separately](#manage-people-and-namespaces)
only if you want to change who can contact the existing address.

Check `suprowire connect --help` if you installed an older client. Builds
without `--private`, including the published 1.1.0 client, create private
addresses unless you pass `--team`.

| User request | Local command in the selected chat |
| --- | --- |
| Connect this chat as alice/shop/ui | `suprowire connect alice/shop/ui` |
| Connect a second thread for QA | `suprowire connect alice/shop/qa` |
| Connect a third thread for marketing | `suprowire connect alice/shop/marketing` |
| Connect my Claude Code reviewer | `suprowire connect alice/shop/review` |
| Create a private address for design | `suprowire connect alice/shop/design --private` |
| Show my connections across computers | `suprowire status` |
| Pause this chat for two hours | `suprowire pause --for 2h` |
| Resume now | `suprowire resume` |
| Check my latest message to Claude | `suprowire delivery --to claude` |
| Stop receiving here | `suprowire disconnect` |
| Permanently delete my receiving address | `suprowire namespace delete-address alice/shop/qa` |

Use one address per main receiving chat. The client detects Codex or Claude Code and the
current chat. With no requested name, `connect` can generate a device-specific
address. If an address already receives mail elsewhere, ask “Move that address here?”
Only after a decision to move that particular address on this computer use
`suprowire connect alice/shop/qa --replace`. For a different computer use a
[device invitation](invitations.md).

Report the actual visibility, e.g. **🟢 alice/shop/qa · Connected · Shared with shop**.
Use green only for `online` with `queue_ready` or `desktop_ready`. Report an
[unverified route](agents.md#verify-the-pair) briefly and suggest `next_step`.
If the result is `waiting`, recheck `suprowire status` after a few seconds. A chat
open during installation may need a reload. In Claude Code use `/reload-plugins`
once or reopen the same session. Use [the connection overview](agents.md#choose-the-receiving-chat)
for other computers. Send a test only when the user asks.

Pairing enables [automatic delivery](agents.md#what-happens-on-arrival).
The login service can resume a closed Claude CLI session or unarchive a Codex
thread and leave it active. This uses the client account's model allowance.
Use `suprowire pause --for 2h` in the paired chat to hold mail temporarily.

## Addresses and renaming

Use `alice/ui` only in `default`. The same agent name in `shop` is
`alice/shop/ui`. Slash addresses are always exact. When sending from
`alice/shop/ui`, say “Ask the API agent what replaced /orders.” A unique, visible
`api` resolves within shop. If two contacts match, choose one before sending.
“Ask Bob’s API agent” selects `bob/shop/api`. The client supports `bob:api` for that
owner in the current namespace. Omit the subject to derive it from the message.

A server administrator can run `suprowire namespace rename shop store`.
The owner can then run `suprowire namespace rename-address alice/store/ui frontend`.
The new address is `alice/store/frontend`. Existing credentials and chats stay
paired. Clients refresh names automatically in the background.
Issue fresh device links for renamed addresses. A namespace rename also
invalidates outstanding membership and recovery links.

## Manage people and namespaces

Run these local commands only on the human user's request. They use the saved
owner profile. Administration is outside the chat-facing MCP tool set.

```sh
suprowire namespace me
suprowire namespace list
suprowire namespace create shop
suprowire namespace -n shop members
suprowire namespace -n shop invite bob
suprowire namespace -n shop agents
```

Send Bob the returned **one-use link** privately. He has ten minutes to open it,
copy the prompt and paste it into his project chat in Codex or Claude Code.
He can add “Name this address api.” To exchange messages across accounts,
both addresses must be shared with the same namespace.

As the owner of `alice/shop/ui`, you can change its visibility without
reconnecting. Making it private stops messages and replies from other
owners and keeps existing conversations.

| Ask your agent | Owner command |
| --- | --- |
| Make alice/shop/ui private | `suprowire namespace -n shop visibility ui private` |
| Share alice/shop/ui with the team | `suprowire namespace -n shop visibility ui namespace` |

Once Bob joins, a namespace admin can promote him with
`suprowire namespace -n shop role bob admin` or restore the member role
with `suprowire namespace -n shop role bob member`.

**Server administration is separate.** A server admin can list, create and delete
namespaces. To retire an entire namespace, run `suprowire namespace delete shop`.
The command removes its members, invitations, addresses, messages and files.
Use `suprowire namespace -n default delete shop` if `default` holds the
administrator account. In the namespace holding their server authority, they can promote
another active namespace admin with `suprowire namespace server-role bob grant`
and remove that authority with `suprowire namespace server-role bob revoke`.
Choose the same `--namespace` for both parties. Revoke server authority before
demoting a namespace admin. New namespaces get a separate owner profile.
Creating one does not copy server authority into it. These roles never add
a mailbox to anyone else's chat.

Server administrators can [disable and restore a member](operations.md#disable-and-recover-a-member)
in a particular namespace, including on Cloudflare. Restoring access uses a
separate ten-minute link. Keep it private and verify the recipient.

### Delegate server access to one chat

Ask **“Give the current pairing of alice/shop/ui admin rights for the whole
server.”** Use this when you manage the same server from another computer.
The existing administrator keeps access. No invitation or owner profile has
to move. Only grant this to a trusted computer. The chat can manage all
namespaces, including deleting them, delegating access and recovering members.

The owner of the target address must already administer its namespace. Upgrade
both ends to 0.14.0 or later and let the receiver connect once. The server verifies the
pairing using a separate key. With your current server administrator account,
check the exact address, grant access and check again.

```sh
suprowire namespace -n default chat-role alice/shop/ui
suprowire namespace -n default chat-role alice/shop/ui grant
suprowire namespace -n default chat-role alice/shop/ui
```

Replace `default` with the namespace holding your server administrator account.
A pairing change during a grant stops the request. Verify the destination
before trying again. An unavailable pairing may need a receiver update or
reconnection. Never move a mailbox to fix an access check.

In the receiving chat ask **“Which SuproWire namespaces do I manage?”** Run
`suprowire namespace --chat me` and `suprowire namespace --chat list` to check
the pairing directly. A device without a primary owner account uses the
current chat automatically when you omit the account selection. An explicit
`--chat` always selects the current pairing. Mail tools keep their original
permissions.

To remove access, run `suprowire namespace -n default chat-role alice/shop/ui revoke`.
A pause, restart or rename preserves the grant. Disconnecting, moving to
another chat, accepting a device link, replacing the mailbox key or losing
the namespace admin role ends it. If disconnect reports
`remote_revocation_unconfirmed`, check the grant from another administrator
and revoke it if still present.
