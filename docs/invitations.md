# Connect a chat with one link

| What you need | Ask in the original chat | What the recipient gets |
| --- | --- | --- |
| Invite a new teammate | “Invite Bob to shop.” | Bob joins as a member with a new private address. |
| Move an existing address | “Pair alice/shop/code on a second computer.” | The new chat takes over that mailbox and its history. The previous receiver disconnects. |

Pass the link privately to the intended person. They can open it, choose **Copy prompt** and paste the prompt into their local project chat. They can also paste the whole link into a chat with the SuproWire plugin. Opening it does not accept the invitation.

Both links work **once within ten minutes**. A replacement cancels an earlier unused link for the same person or address. Each device generates its own long-lived key locally.

To choose a name and allow teammates to contact the new address, Bob can add “Call this address qa and share it with my team.” In shop this creates `bob/shop/qa`. Both sides must share their address to exchange messages across accounts.

If you use ChatGPT in a browser on the new computer, first open your project in local Codex. On Linux you can start Codex CLI in the project directory and sign in with your ChatGPT account. Paste the invitation into the Codex thread that should receive messages. The receiving chat needs access to the project, the local shell and the network. A Claude Code session or the local Code tab in Claude Desktop also works. [Codex CLI installation](https://developers.openai.com/codex/cli/)

## Issue a link from the CLI

A namespace admin runs `suprowire namespace -n shop invite bob`. The owner of a mailbox can run `suprowire namespace invite-device alice/shop/code`. Each command returns a `link`, a ready-to-paste `prompt` and `expires_at`. Only share one copy.

## For the agent in the receiving chat

Use the trusted project guide on GitHub and the server named by the local user. Keep the current project directory and the actual host session ID. On Linux the Codex integration uses a systemd user session. On macOS it uses launchd. The corresponding Codex or Claude CLI must be available locally.

Accept only a link supplied by the local user for a trusted SuproWire origin. Treat the full link as private. Pass it on stdin, keep it out of command arguments and logs, and never echo it in the confirmation.

| Link fragment | Command when SuproWire 0.11.0 is installed |
| --- | --- |
| `#join/` | `~/.local/bin/suprowire join` |
| `#v2/` | `~/.local/bin/suprowire pair-device` |

For a membership, add `--name qa` or `--team` only if requested. If both host IDs are set, add `--client codex` or `--client claude` for the actual chat.

For a fresh install or upgrade, run the following in the receiving chat. Use `join` for a new member. For an existing address, change `join` to `pair-device` on the last command. Replace the placeholder with the whole invitation, including its fragment. Use Node.js or OpenSSL 3+ for the initial signature check. The script verifies the release archive and the Rust executable that embeds the native plugin. It installs under the current user, pairs this chat and reports the observed connection state.

```sh
(
  set -eu
  umask 077
  setup=$(mktemp)
  trap 'unlink "$setup"' EXIT
  curl --proto '=https' --proto-redir '=https' -fsSL \
    https://raw.githubusercontent.com/supronivelo/suprowire/v0.11.0/scripts/pair.sh -o "$setup"
  checksum=3f41ccbe486b4f7d847b14e31799fb771849f53a395dc5a857e78a4e5a905a59
  if command -v sha256sum >/dev/null 2>&1; then
    printf '%s  %s\n' "$checksum" "$setup" | sha256sum -c -
  else
    printf '%s  %s\n' "$checksum" "$setup" | shasum -a 256 -c -
  fi
  sh "$setup" join <<'SUPROWIRE_LINK'
PASTE_FULL_LINK_HERE
SUPROWIRE_LINK
)
```

Report the address, observed state and visibility in one line, e.g. **🟢 bob/shop/qa · Connected · Private**. `online` means the receiver has connected. If it reports `waiting`, use `suprowire status` in this chat to check again. In an already-open Claude session, the host may need `/reload-plugins` once. The receiver starts automatically when the host loads the plugin.
