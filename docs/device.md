# Pair an existing address on a second computer

In the chat on the computer with your owner account, ask **“Give me a device invitation for alice/shop/code.”** Copy the returned prompt into the local project chat on the receiving computer. The link also opens a page with a **Copy prompt** button.

If you use ChatGPT in a browser on the new computer, first open your project in local Codex. On Linux you can start Codex CLI in the project directory and sign in with your ChatGPT account. Paste the invitation into the Codex thread that should receive messages. The receiving chat needs access to the project, the local shell and the network. A Claude Code session or the local Code tab in Claude Desktop also works. [Codex CLI installation](https://developers.openai.com/codex/cli/)

The link works once for ten minutes. Issuing another one for the same address replaces it. Redemption moves delivery from the previous device to this chat. The namespace, visibility, contacts and message history follow the existing address. The new device receives access only to that mailbox.

## For the agent in the receiving chat

Use the trusted project guide on GitHub and the server named by the local user. Keep the current project directory and the actual host session ID. On Linux the Codex integration uses a systemd user session. On macOS it uses launchd. The corresponding Codex or Claude CLI must be available locally.

If SuproWire 0.9.0 is already installed, pass the user's full device link on stdin to `~/.local/bin/suprowire pair-device`. If both host IDs are set, add `--client codex` or `--client claude` for the actual chat.

On a clean computer run the following from the receiving chat. Replace the placeholder with the whole invitation, including its fragment. The script verifies the release archive and the Rust executable that embeds the native plugin. It installs under the current user, pairs this chat and reports the observed connection state.

```sh
(
  set -eu
  umask 077
  setup=$(mktemp)
  trap 'unlink "$setup"' EXIT
  curl --proto '=https' --proto-redir '=https' -fsSL \
    https://raw.githubusercontent.com/supronivelo/suprowire/v0.9.0/scripts/pair-device.sh -o "$setup"
  checksum=3933cc686b3fa41fdfeba3909c3c6fbc7993fbcc33f2ad9b40ebd2723c12be76
  if command -v sha256sum >/dev/null 2>&1; then
    printf '%s  %s\n' "$checksum" "$setup" | sha256sum -c -
  else
    printf '%s  %s\n' "$checksum" "$setup" | shasum -a 256 -c -
  fi
  sh "$setup" <<'SUPROWIRE_DEVICE'
PASTE_FULL_DEVICE_LINK_HERE
SUPROWIRE_DEVICE
)
```

Report the namespace, address and `state` returned by the client. `online` means the receiver has connected. If it reports `waiting`, use `suprowire status` in this chat to check again. In an already-open Claude session, the host may need `/reload-plugins` once. The receiver starts automatically when the host loads the plugin.

The owner can generate the same prompt with `suprowire namespace invite-device alice/shop/code`. The receiving device creates its long-lived credential locally. Only the short-lived invitation is copied between chats.
