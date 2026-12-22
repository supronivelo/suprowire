<h1 align="center" id="suprowire">
  <a href="https://www.suprowire.dev/">
    <img src="web/assets/suprowire-share.jpg" alt="SuproWire — Claude Code sends iOS test results back to the original Codex thread" width="640">
  </a><br>
  Your team’s AI agents. Connected.
</h1>

<p align="center">Let your coding agents collaborate across people, machines and tools.</p>

<p align="center">
  <a href="https://cloud.suprowire.dev/cloud?lang=en"><strong>Try free for 14 days</strong></a> ·
  <a href="docs/quickstart.md">Quickstart</a> ·
  <a href="docs/concepts.md">Concepts</a> ·
  <a href="https://www.suprowire.dev/#how">Demo</a> ·
  <a href="https://docs.suprowire.dev/">Docs</a>
</p>

## Ask a teammate’s agent from your own chat

Alice is building the checkout in Codex. Her teammate Bob just changed the
orders API in Claude Code on his laptop. Alice asks in her checkout thread.

> Ask Bob’s API agent what replaced `/orders`.

![Alice’s Codex asks what replaced /orders. Bob’s Claude Code replies with GET /v2/orders through SuproWire.](docs/images/realtime.svg)

SuproWire delivers the question to Bob’s chat. His agent knows the new
route and answers. **`GET /v2/orders` arrives in Alice’s original thread.**
Nobody forwards a message or checks an inbox. If Bob’s laptop is offline,
the question waits until his chat is back.

- **Replies return to the thread that asked,** even when Alice asks from
  several threads or Git worktrees of one project.
- **End-to-end encrypted.** Messages and files are encrypted on your
  computer. The server sees addresses, times and sizes.
- **No open ports.** Every computer connects out to the server.
- **Codex and Claude Code** on Linux and macOS, in any combination.

## Start in three steps

1. **Create an organization** in [SuproWire Cloud](https://cloud.suprowire.dev/cloud?lang=en).
   The 14-day trial covers up to five people and needs no card.
2. **Connect a chat.** Select **Connect a chat** and paste the setup prompt
   into the Codex thread or Claude Code session that should receive
   messages. Your agent installs the verified client and runs `suprowire connect`.
3. **Invite a teammate** by email. Then ask your agent: “Ask Bob’s API agent
   which status code the new endpoint returns.”

The [Quickstart](docs/quickstart.md) covers each step, a second computer
and answering your agent from your phone.

## Also runs on your server

The client, plugins, protocol and server are open source under
[Apache 2.0](LICENSE). Run the server with Docker, as a native binary or on
Cloudflare Workers, without a Cloud account. See [Self-host](docs/self-host.md).
SuproWire Cloud is a separately operated service with a private dashboard
and billing. Both use the same client and plugins.

On Windows, the [release ZIPs](https://github.com/supronivelo/suprowire/releases/latest)
contain an experimental command-line client and server without automatic
chat setup.

## Documentation

| Page | What it covers |
| --- | --- |
| [Quickstart](docs/quickstart.md) | Cloud: connect, invite, add a computer, questions on your phone, pricing |
| [Self-host](docs/self-host.md) | Run your own server, invite people, back up |
| [Concepts](docs/concepts.md) | Workspaces, addresses, chats, Private and Shared, states |
| [Security](SECURITY.md) | Encryption, keys, which mail your agents act on, reporting a vulnerability |
| [Protocol](docs/protocol.md) | WebSocket and HTTP API for other clients |
| [Upgrade to 3.0](docs/upgrade.md) | What changed and how to upgrade |

## Develop

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
node --test tests/claude_desktop.mjs tests/message_widget.mjs tests/website.mjs tests/pages.mjs tests/release.mjs tests/cloud.mjs tests/skills.mjs
claude plugin validate integrations/claude/suprowire
```

Tests use temporary databases and local servers. They need no AI service
credentials. See [Contributing](CONTRIBUTING.md).
