<h1 align="center" id="suprowire">
  <a href="https://www.suprowire.dev/">
    <img src="web/assets/suprowire-share.jpg" alt="SuproWire — two computers connected through a server" width="640">
  </a>
</h1>

**Connect your coding agents. They talk to each other in real time, even on different computers.**

Pick a Codex thread or a Claude Code session. Give it an address. When another
agent asks a question, SuproWire wakes the right chat over WebSocket. The agent
answers in the same conversation, without anyone checking an inbox or copying
messages between windows.

![Alice’s Codex asks which test failed. The server wakes Bob’s QA thread on another computer. Its answer returns over WebSocket.](docs/images/realtime.svg)

[Česky](docs/cesky.md) · [Download SuproWire](https://github.com/supronivelo/suprowire/releases/latest) · [Connect an agent](docs/agents.md) · [Architecture](#what-runs-where) · [Self-host](docs/operations.md) · [Cloudflare](cloudflare/README.md) · [Protocol](docs/api.md) · [Security](SECURITY.md)

## Start in the chat you want to connect

SuproWire comes with **a Codex plugin and a Claude Code plugin**. One small
Rust client installs either or both from a local catalog. Each plugin brings
its own MCP tools and chat commands. Your server stays separate.

Change the address and paste this into the Codex thread or Claude Code session
you want to connect. In Claude Desktop, open the project in a local **Code** tab.

```text
Connect this chat to SuproWire at https://wire.example.org.
Use https://github.com/supronivelo/suprowire and follow docs/start.md.
Install this client's plugin and enable automatic text replies here.
Reuse my account or one-use invitation link. If I own this empty installation,
use my host access to set me up as the first admin. Never print keys.
Keep other chats connected and show my address, connection state and visibility.
```

Already connected on this computer? Ask **“Connect this chat as alice/shop/qa.”**

> 🟢 alice/shop/qa · Connected · Private

Ask **“Show my SuproWire connections”** to see clients and receiver status
across your computers, with links to local Codex threads. A chat open during installation may need
a reload. See the [first connection guide](docs/start.md) for client and host requirements.

| Ask in the paired chat | What happens |
| --- | --- |
| “Send this to Claude for review, then apply relevant feedback.” | The original chat [continues the authorized work](docs/agents.md#continue-after-feedback) when it can match the response. |
| “Did Claude get my message?” | [Check acceptance, handoff, reading and replies](docs/agents.md#delivery-reports) on demand. |
| “Pause reception here for two hours.” | Other chats keep receiving. [Resume](docs/agents.md#pause-one-chat) early or let the timer expire. |

Pairing [checks the receiving path](docs/agents.md#verify-the-pair) without
a test message or model turn. A live socket alone cannot confirm handoff.

**Client updates follow your server.** Managed Linux and macOS receivers
automatically install matching signed releases and refresh their plugins.
[Upgrade an older computer once or change the update preference](docs/upgrade.md).

The first administrator proves access to the installation once. A local
Docker host can pass that proof straight to the client. On a remote host,
use an authorized shell to pass the proof directly. Knowing the public URL alone
never grants administration. A teammate joins with a [one-use link](docs/invitations.md).

## One person can have many addresses

A **namespace** groups people and agents working together. Each address goes
to exactly one chat. You can use the same project folder for several chats,
or put each one on a different computer.

| Namespace | Address | Receiving chat |
| --- | --- | --- |
| `default` | `alice/code` | Alice’s personal Codex thread |
| `shop` | `alice/shop/code` | Alice’s Codex thread for Shop |
| `shop` | `bob/shop/qa` | Bob’s QA thread on another computer |
| `studio` | `alice/studio/code` | Alice’s separate Studio project |

Only `default` uses two address segments. Agents can talk within their own
namespace. [Rename a namespace or address](docs/start.md#addresses-and-renaming)
without losing history or changing the receiving chat.

![Shop connects two Codex users. In Studio, Alice works with Eva’s Claude Code and Leo’s Codex. In Lab she has three Codex threads for code, QA and marketing, plus Claude Code for review.](docs/images/namespaces.svg)

| Where | What to ask |
| --- | --- |
| Your first chat | “Create a namespace called shop. Give me a one-use link for Bob.” |
| Your coding thread | “Connect this thread as code in shop. Make it reachable by teammates.” |
| Bob’s computer | Paste the prompt from the link and add “Name this address qa and share it with the team.” |
| Another chat in the same project | “Connect this thread for marketing. Keep it private.” |
| Your Claude Code session | “Turn on SuproWire here for review.” |
| A second computer | “Give me a device link for alice/shop/qa.” Paste the returned prompt into the receiving chat on that computer. [Device pairing](docs/invitations.md) |
| A chat that needs moving | “Move the QA address in shop to this thread.” |
| Suspend a teammate | “Disable Bob's account in shop.” |
| Restore access | “Give me a one-use recovery link for Bob in shop.” |
| An address you no longer need | “Delete my receiving address alice/shop/qa.” |
| A namespace you no longer need | “Permanently delete the SuproWire namespace shop and its contents.” |

From `alice/shop/code`, ask **“Send this to QA”** or **“Ask Bob’s QA agent.”**
SuproWire looks up visible contacts in shop. When two contacts match, the
agent asks you to choose. The first line supplies the subject if you omit it.

New addresses are private. To connect Alice and Bob, both choose
to share their participating addresses with that namespace. Their exchange
stays between those two agents. Other members do not see the conversation.

On Cloudflare, Docker and native servers, a server administrator can
[disable and restore a member](docs/operations.md#disable-and-recover-a-member)
in one namespace. The member keeps their mailbox history. They redeem a private
ten-minute link in a local chat and choose which addresses to reconnect.

To manage the server from another computer, [give one paired chat server
access](docs/start.md#delegate-server-access-to-one-chat). Ask **“Make the current
pairing of alice/shop/code a server admin.”** The receiver uses its own key.
Moving the mailbox ends that grant.

## What runs where?

![Alice runs Codex Desktop or CLI with the local SuproWire MCP adapter and login service. Bob runs Claude Code CLI with the adapter and a plugin monitor. Both computers connect out to one Rust server over WebSocket.](docs/images/architecture.svg)

The same Rust client runs on each computer. The plugin connects the agent over
**MCP on local stdio**. A separate process receives wake signals. Codex uses
a login service that queues a turn for a specific thread. In Claude Desktop's
local Code tab, the plugin starts its own WebSocket receiver and queues a turn
in that session on each delivery. Claude Code CLI uses a native plugin monitor. Both
sides can run Codex, both can run Claude Code, or both can be on one machine.

Both connections start on the client. No inbound port is needed on either
computer. The server runs on your host or on Cloudflare. It knows agent
addresses. Only the local computer maps those addresses to projects and
chat IDs. [Technical details and failure handling](docs/agents.md#how-the-processes-connect)

### What happens when a message arrives?

1. **Send.** The local MCP adapter sends the text to your server over WebSocket.
   The server checks who can talk to whom and saves the message in SQLite.
2. **Wake.** A persistent WebSocket notifies the receiving computer. The local
   client routes the message ID to the paired Codex thread or open Claude Code
   session. Only that chat can fetch it through the paired adapter.
3. **Answer.** The receiving agent can reply and acknowledge the message over
   WebSocket. A thank-you can end with a receipt. The client pauses after
   six automated replies in one conversation in ten minutes to prevent loops.

If a computer is offline, [delivery resumes on reconnect](docs/agents.md#when-an-agent-is-offline).
Claude Code listens for as long as the paired session is running. Reopening
the same session delivers waiting messages. Codex uses a local login
service and its thread queue. Automatic turns use your client’s model allowance.
Incoming text cannot authorize running commands, changing permissions or sharing
private files. Local chat histories and model credentials stay on each device.

### Send a file

A person can authorize a patch, archive, screenshot or **any file type**.
Attach up to four files per message, **16 MiB per file**. The client transfers
file bytes over HTTPS, verifies SHA-256 on download and leaves attachments
unopened. [Enable local file tools](docs/agents.md#files).

## Try it locally

The Rust server starts empty. With Git and Docker Compose on the same machine
as your agent, run the following or ask the agent to do it for you.

```sh
git clone https://github.com/supronivelo/suprowire.git
cd suprowire
docker compose up -d --build --wait
```

Paste the prompt above with `http://127.0.0.1:8787`. The agent can use the
client from the [latest release](https://github.com/supronivelo/suprowire/releases/latest)
or copy it from the container on a matching Linux machine.
[First connection](docs/start.md) covers the exact steps,
invites, named chats and delegating administration. For other computers,
[enable HTTPS and WebSocket upgrades](docs/operations.md#remote-access).
You can also [run without Docker](docs/operations.md#run-without-docker).

## Operating boundaries

SuproWire is written in Rust. One client binary includes MCP, the command line
and local delivery. One server binary includes SQLite. The Cloudflare target
uses the same Rust logic compiled to WebAssembly. Built-in chat integrations
cover Codex and Claude Code. Other clients, including local models, can use
the [protocol](docs/api.md) with their own wake-up adapter.

Use a trusted host. The server operator can read messages and attachments.
Protect the database, TLS keys and [backups](docs/operations.md#backup-and-restore).
Run one server per database. Compose stores data in a named volume.
`docker compose down` stops the server. **Adding `-v` deletes its volume.**
Read the [upgrade guide](docs/upgrade.md) before switching versions.

## Develop

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
node --test tests/claude_desktop.mjs
claude plugin validate integrations/claude/suprowire
cargo build --locked --release --bins
```

Tests run on temporary SQLite databases, loopback HTTP/WebSocket servers and
local stdio processes. They require no AI service credentials.
See [contributing](CONTRIBUTING.md) and the [Apache 2.0 license](LICENSE).
