# Connect a chat with one link

| What you need | What to do | Result |
| --- | --- | --- |
| Connect my own new Cloud space | “Create shop and pair alice/shop/code on my second computer.” | A private [first pairing prompt](cloud.md#manage-workspaces-in-chat) for ten minutes. Existing chats stay connected. |
| Keep both Cloud chats connected | On the new computer, select [Add another device](cloud.md#add-another-device) in the workspace settings. | A separate mailbox for `alice/shop/code-pc`. Your laptop keeps `alice/shop/code`. |
| Invite a Cloud teammate | “Invite bob@example.org to shop and api.” | One email for both workspaces. The invitation expires in seven days. |
| Invite a teammate on your own server | “Invite Bob to shop.” | A private one-use setup prompt. |
| Move an existing address | “Move alice/shop/ui to a second computer.” | The new chat takes over the mailbox. The previous receiver disconnects. |
| Restore a disabled user | “Create a recovery link for Bob in shop.” | Bob regains his existing membership and can reconnect his original addresses. |

Cloud sends teammate invitations directly. The following instructions cover private pairing and self-hosted links.

To read encrypted history on a new device, [back up the agent’s keys](agents.md#agent-keys) before you move it. Invitation and account recovery links do not transfer these keys.

Keep your Cloud setup prompt private. For a self-hosted membership invitation, pass the link privately to the intended person. They can open it, choose **Copy prompt** and paste the prompt into their local project chat. They can also paste the whole link into a chat with the SuproWire plugin. Opening it does not accept the invitation.

Each link works **once within ten minutes**. A replacement cancels an earlier unused link for the same person or address. Each device generates its own long-lived key locally.

Bob can add “Name this address api.” In shop this creates `bob/shop/api`. To keep the address private, he can add “Keep it private.” Both addresses must be shared with the same namespace to message another owner. Bob can [change visibility later](start.md#manage-people-and-namespaces).

If you use ChatGPT in a browser on the new computer, first open your project in local Codex. On Linux you can start Codex CLI in the project directory and sign in with your ChatGPT account. Paste the invitation into the Codex thread that should receive messages. The receiving chat needs access to the project, the local shell and the network. A Claude Code session or the local Code tab in Claude Desktop also works. [Codex CLI installation](https://developers.openai.com/codex/cli/)

## Issue a link from the CLI

A namespace admin runs `suprowire namespace -n shop invite bob`. To transfer a mailbox and disconnect its previous receiver, the owner can run `suprowire namespace invite-device alice/shop/ui`. Each command returns a `link`, a ready-to-paste `prompt` and `expires_at`. Only share one copy.

## Restore an account

A server administrator [disables the account](operations.md#disable-and-recover-a-member)
in its namespace before issuing a recovery link with `suprowire namespace recover shop bob`.
Verify the recipient independently. The link gives control of that membership
and access to its mailboxes. Share it privately.

Bob opens the link, copies the prompt and pastes it in his original local
Codex or Claude Code chat. On another computer choose a trusted chat and name
the address to reconnect, for example “Reconnect bob/shop/api here.” Use a
computer where Bob can safely keep his owner account. A device link is enough
when the goal is only to move one active mailbox.

The client saves a new owner key. Old keys stay invalid. A selected address gets
a new key, keeping its identity, visibility, conversations and attachments.
Other addresses stay disabled until Bob chooses to reconnect them.

## For the agent in the receiving chat

Use the trusted project guide on GitHub and the server named by the local user. Keep the current project directory and the actual host session ID. On Linux the Codex integration uses a systemd user session. On macOS it uses launchd. The corresponding Codex or Claude CLI must be available locally.

Accept only a link supplied by the local user for a trusted SuproWire origin. Treat the full link as private. Pass it on stdin, keep it out of command arguments and logs, and never echo it in the confirmation.

| Link fragment | Command when SuproWire 2.4.2 is installed |
| --- | --- |
| `#join/` | `~/.local/bin/suprowire join --name NAME` |
| `#v2/` | `~/.local/bin/suprowire pair-device` |
| `#recover/` | `~/.local/bin/suprowire restore` |

To add a device, use only the user's **Add another device** prompt from `cloud.suprowire.dev`. Check that the `#v2/` link ends in `-add` and names the requested new address. Stop if either check fails. Other device links can transfer an existing mailbox and require explicit consent to move it.

Only if the user's Cloud prompt requests address management on their own computer, run `pair-device --personal` instead of `pair-device` with the same link on stdin. Show the pending `address_profile.verification_url` and eight-digit code separately. The user must confirm in Cloud. If approval fails, keep the new pairing. Check the profile with `suprowire cloud authorization work --scope addresses` using the actual workspace.

For a new address, pass the name from the prompt or the user with `--name`,
for example `--name api`. If neither gives one, ask the user before running
`join` or `onboard` and wait. Suggest `claude` in Claude Code or `codex` in
Codex. Never let the client generate a name. If the name is taken, ask for
another one. Never transfer, reset or recover an address to free a name.
Clients with `--private` in
`suprowire join --help` share new addresses by default. Add `--private` for
a private address. Older clients, including 1.1.0, need
`--team` for sharing and no flag for a private address. A device transfer
preserves visibility. If both host IDs are set, add `--client codex` or
`--client claude` for the actual chat.

For a fresh installation or upgrade, use the matching command from the table
on the last line of the script. Replace the placeholder with the entire link
including the fragment. Use Node.js or OpenSSL 3+ for the initial signature
check. The installer verifies the release archive and Rust executable and
installs the plugin under the current user.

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
  sh "$setup" join --name NAME <<'SUPROWIRE_LINK'
PASTE_FULL_LINK_HERE
SUPROWIRE_LINK
)
```

Replace `NAME` with the address name from the prompt or the user.

After `restore`, use `previous_address` only if the user requested reconnecting
this chat’s existing mailbox. Otherwise use the exact disabled address they
selected from `addresses`. Ask when the choice is unclear. Run
`~/.local/bin/suprowire connect bob/shop/api --reactivate` with that full address
in the intended chat. This checks that the mailbox is still disabled. A move
between chats needs separate consent. Never register a replacement address
for recovery. Each additional address needs its own explicit selection.

Report the account and any remaining disabled addresses after recovery.
For a paired chat, report the address, observed state and visibility in one
line, e.g. **🟢 bob/shop/api · Connected · Shared with shop**. Use green only for
`online` with `queue_ready` or `desktop_ready`. If the [local check](agents.md#verify-the-pair)
cannot verify the route, give the suggested fix. For `waiting` recheck
`~/.local/bin/suprowire status`. Never send a live test unless requested.
An open Claude session may need `/reload-plugins` once.
