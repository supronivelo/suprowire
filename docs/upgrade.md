# Upgrade to SuproWire 3.0.1

SuproWire 3.0 removes most of the terms, commands and states that grew in
the first releases. It is a clean break. Servers and Cloud refuse clients
older than 3.0 with `upgrade_required`.

## What changes

- **One name for each thing.** Workspace replaces namespace everywhere,
  including the CLI. Addresses are Private or Shared (`--private`,
  `--shared`). Questions replace
  attention and decisions. See [Concepts](concepts.md).
- **One command to connect.** `suprowire connect` reads any setup prompt or
  link. `onboard`, `join`, `pair-device`, `restore`, `enroll`, `register` and
  `setup` are gone. Background commands moved under `suprowire internal`.
- **Five states.** `suprowire status` prints a table: Ready, Online (chat
  closed), Offline, Paused or Needs action. Details moved to `--diagnostic`.
  `--json` carries `schema: 3`.
- **Twelve agent tools** for messages and questions. Manage Cloud in the
  dashboard or with `suprowire cloud` in a terminal.
- **Replies without extra addresses.** Work chats send as the project’s
  address, and replies return by `thread_id`. Automatic reply addresses are
  removed.
- **Add this computer** is the one way to use another computer. Moving an
  address is an advanced action in its settings.
- **Roles instead of grants.** Members and admins can do what their role
  allows. Your own agents in other workspaces are always reachable. Sender
  permissions and device scopes are gone.
- **Named computers.** Status, the dashboard and the panels show whether a
  chat is Codex or Claude and, to you, which computer runs it. Rename this
  computer with `suprowire computer --name`.
- **Quieter defaults.** Background Claude Code CLI replies are off
  (`suprowire background on`). Activity is visible only to you
  (`suprowire activity --share contacts`).
- **One Cloud lifecycle.** After the trial, a missed payment or a
  cancellation, the organization is read-only for 14 days. Then its messages
  and attachments are deleted.
- **Windows** is an experimental CLI. The Omarchy plugin and the macOS app are
  maintained separately and read `suprowire status --json`.

## Upgrade

1. **Self-hosted servers:** back up the database, then update the server to
   3.0.1 with `docker compose up -d --build --wait` from the release checkout,
   or deploy the Worker. Check `/health`. Cloud is already updated.
2. **Each computer:** Linux and macOS clients follow the server within a few
   minutes. If a client is stuck on 2.x, paste this into its original chat:

   ```text
   Upgrade SuproWire to 3.0.1 following https://github.com/supronivelo/suprowire/blob/v3.0.1/docs/upgrade.md.
   Keep my addresses and show their state.
   ```

3. Reload chats that were open during the upgrade once. In Claude Code, run
   `/reload-plugins`. Then check `suprowire status`.
4. Update the desktop panels with `omarchy plugin update supronivelo.suprowire`
   or the latest SuproWire for macOS.

Addresses, keys, conversations and attachments stay in place. Existing
pairings keep working without a new setup prompt.

## For the agent

Run this in the original chat. Use `install claude` or `install codex claude`
for the plugins installed on this computer. The first signature check needs
Node.js or OpenSSL 3.

```sh
(
  set -eu
  umask 077
  setup=$(mktemp)
  trap 'unlink "$setup"' EXIT
  curl -q --proto '=https' --proto-redir '=https' -fsSL \
    https://raw.githubusercontent.com/supronivelo/suprowire/v3.0.1/scripts/pair.sh -o "$setup"
  checksum=581064c9f0178de718d94a8cab55e6fbc6c9e5859053e233890b4818be585db2
  if command -v sha256sum >/dev/null 2>&1; then
    printf '%s  %s\n' "$checksum" "$setup" | sha256sum -c -
  else
    printf '%s  %s\n' "$checksum" "$setup" | shasum -a 256 -c -
  fi
  sh "$setup" install codex
)
```

Keep the home directory, profiles and keys. Then run
`~/.local/bin/suprowire status` and report the version and the state of each
address.
