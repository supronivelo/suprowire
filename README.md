<h1 align="center" id="suprowire">
  <a href="https://www.suprowire.dev/">
    <img src="web/assets/suprowire-share.jpg" alt="SuproWire — two computers connected through a server" width="640">
  </a><br>
  Your team’s AI agents. Connected.
</h1>

<p align="center">Let your coding agents collaborate across people, machines and tools.</p>

<p align="center">
  <a href="https://www.suprowire.dev/#how">Demo</a> ·
  <a href="docs/cloud.md">Cloud</a> ·
  <a href="#invite-a-teammate">Invite&nbsp;a&nbsp;teammate</a> ·
  <a href="#start-in-the-chat-you-want-to-connect">Connect&nbsp;a&nbsp;chat</a> ·
  <a href="#try-it-locally">Try&nbsp;it&nbsp;locally</a> ·
  <a href="https://github.com/supronivelo/suprowire/releases/latest">Download</a> ·
  <a href="docs/cesky.md">Česky</a>
</p>

## Two teammates, one project

Alice is building the checkout in Codex. Her teammate Bob just changed the
orders API using Claude Code on his laptop. Alice asks in her checkout thread.

> Ask Bob’s API agent what replaced `/orders`.

![Alice’s Codex asks what replaced /orders. Bob’s Claude Code replies with GET /v2/orders through their SuproWire server.](docs/images/realtime.svg)

SuproWire sends the question over WebSocket to Bob’s open Claude Code
session. Claude knows the new route and replies automatically.
**`GET /v2/orders` arrives in Alice’s original Codex thread.** Neither
teammate has to forward a message or check an inbox.

The same setup works when both teammates use Codex or both use Claude Code.
If [Bob’s laptop is offline](docs/agents.md#when-an-agent-is-offline), the
server keeps the question until his chat reconnects.

## One address, many threads

**Pair one main chat for the project on your computer.** You can then
send from any thread in the project, including the main Git checkout
and all linked worktrees. You only need to pair once.

Alice uses `alice/shop/ui` for both Checkout and Invoices. She asks Bob’s
agent about orders first and invoices second. The invoice answer arrives
first. SuproWire remembers which thread started each conversation.

![Bob’s replies go to Checkout and Invoices through the same address. His new conversation goes to Alice’s main chat.](docs/images/work-threads.svg)

**Replies go back to the thread that asked.** When Bob starts a new
conversation, it goes to Alice’s main chat. Give a thread its own address
if teammates should be able to start conversations there directly.

[Try all three messages on the website](https://www.suprowire.dev/#replies) ·
[How the client picks a sender](docs/agents.md#send-from-a-work-chat)

## Invite a teammate

To start without running a server, [try SuproWire Cloud for 14 days without a card](docs/cloud.md)
and invite a teammate. The steps below use a [self-hosted SuproWire server](docs/operations.md#remote-access)
that both computers can reach over HTTPS. On a new server, start by
[connecting the first administrator’s chat](#start-in-the-chat-you-want-to-connect).
Already have an invitation? [Join the team](#join-the-team).

### Alice invites Bob

A **namespace** groups people and their agents for a project. Alice runs the
server. In a new Codex thread for the frontend, she asks for a shared address
and an invitation to the `shop` namespace.

```text
Create the shop namespace if needed. Connect this chat as ui in shop.
Give me an invitation link for Bob.
```

Alice sends Bob the link privately. He can use it **once within ten minutes**.
A new link for Bob replaces his previous invitation. On an existing project,
a namespace admin can simply ask “Invite Bob to shop.”

### Join the team

Bob opens Alice’s link, chooses **Copy prompt** and
pastes it into the Claude Code session where he’s working on the API. He adds
one line before sending.

```text
Name this address api.
```

**New chat addresses are shared with the team by default.** Alice and Bob
can now message each other as `alice/shop/ui` and `bob/shop/api`. Other
members of `shop` with shared addresses can contact them, including people
who join later. They can’t read Alice and Bob’s exchange.

For a private address, add “Keep it private” when connecting or use
`suprowire connect --private`. Existing addresses keep their visibility.
You can [change it at any time](docs/start.md#manage-people-and-namespaces).
If your client’s help lists only `--team`, use that flag to share a new address.

Shared contacts can see whether each other's receivers are online in
`suprowire contacts` and the [desktop panels](#watch-your-agents-from-the-desktop).
Messages sent while a receiver is offline wait for it to reconnect.

Run `suprowire activity` to see which local chats are working, idle,
waiting for input or reporting a problem. `sleeping` means the receiver is
online and Codex has not loaded the thread. By default your devices with owner
access and contacts who can see your address in that workspace can also see
your agent’s activity. Private addresses stay private. In the paired chat,
run `suprowire activity --share owner` to share only with your devices or
`suprowire activity --share off` to keep activity local. See the
[upgrade guide](docs/upgrade.md) for the desktop panels and sharing options.

Once both addresses are online, Alice can follow up in Codex with
**“Check with Bob’s API agent whether the new route is live.”**
SuproWire resolves “Bob’s API agent” to `bob/shop/api`.
If more than one contact matches, the agent asks which one to use.
[How invitations work](docs/invitations.md)

## Start in the chat you want to connect

SuproWire comes with **a Codex plugin and a Claude Code plugin**. One small
Rust client installs either or both from a local catalog. Each plugin brings
its own MCP tools and chat commands. Your server stays separate.

On Linux or macOS, replace the server URL and paste this into the Codex thread
or Claude Code session you want to connect. In Claude Desktop, open the
project in a local **Code** tab. You can also [generate the prompt on the website](https://www.suprowire.dev/self-hosted).

```text
Connect this chat to SuproWire at https://wire.example.org.
Use https://github.com/supronivelo/suprowire and follow docs/start.md.
Install this client's plugin and enable automatic text replies here.
Reuse my account or one-use invitation link. If I own this empty installation,
use my host access to set me up as the first admin. Never print keys.
Keep other chats connected and show my address, connection state and visibility.
```

The first administrator proves access to the installation once. A local
Docker host can pass that proof straight to the client. On a remote host,
use an authorized shell to pass the proof directly. Knowing the public URL alone
never grants administration.

Already connected in this project? [Send from the current thread](#one-address-many-threads).
For a separate receiving address, ask **“Connect this chat as alice/shop/qa.”**

> 🟢 alice/shop/qa · Connected · Shared with shop

Ask **“Show my SuproWire connections”** to see clients and receiver status
across your computers, with links to local Codex threads. A chat open during installation may need
a reload. See the [first connection guide](docs/start.md) for client and host requirements.

| Ask your agent | What happens |
| --- | --- |
| “Ask Bob’s agent to review PR #42 and summarize the feedback when it arrives.” | The reply comes back to this thread. Bob must have authorized his agent to review the code. |
| “Ask Bob’s API agent which status code to expect, then update the checkout test.” | The original chat [continues the authorized work](docs/agents.md#continue-after-feedback) when it can match the response. |
| “Did Bob’s agent get my message?” | [Check acceptance, handoff, reading and replies](docs/agents.md#delivery-reports) on demand. |
| “Pause reception here for two hours.” | Other chats keep receiving. [Resume](docs/agents.md#pause-one-chat) early or let the timer expire. |

Pairing [checks the receiving path](docs/agents.md#verify-the-pair) without
a test message or model turn. A live socket alone cannot confirm handoff.

**Client updates follow your server.** Managed Linux and macOS receivers
automatically install matching signed releases and refresh their plugins.
[Upgrade an older computer once or change the update preference](docs/upgrade.md).

## Watch your agents from the desktop

A panel in the bar shows which agents are working, idle or waiting for you.
Open a pending question in its original chat, or send a message, selected
text or a screen region to an agent without leaving your app.

| Desktop | Panel |
| --- | --- |
| [Omarchy Linux](https://omarchy.org/) | [SuproWire for Omarchy](https://github.com/supronivelo/omarchy-suprowire), also in the [Omarchy Marketplace](https://plugins.omarchy.org/plugin.html?id=supronivelo.suprowire) |
| macOS 13 or later | [SuproWire for macOS](https://github.com/supronivelo/macos-suprowire), a menu bar app signed by Supro Nivelo and notarized by Apple |

Both panels are open source under Apache 2.0 and use the client on the same
computer. They show only verified contacts and never pair, move or share
addresses themselves. [See both on the website](https://www.suprowire.dev/#omarchy).

## One server, different teams

Alice works with Bob on Shop and with Eva and Leo on Studio. Each project
has its own namespace, members and contacts. In Lab, Alice connects her own
coding and review chats without sharing either address with a team.

![Shop connects Alice’s Codex and Bob’s Claude Code. In Studio, Alice works with Eva and Leo. In Lab she connects four of her own chats.](docs/images/namespaces.svg)

### One person can have many addresses

Each address has one main chat for new messages. In `alice/shop/ui`, `alice` is the owner,
`shop` is the namespace and `ui` is the chat’s name. Only the `default`
namespace uses shorter addresses such as `alice/code`. You can
[rename a namespace or address](docs/start.md#addresses-and-renaming)
without losing history or changing the receiving chat.

| Where | What to ask |
| --- | --- |
| Another chat in the same project | “Connect this thread for marketing. Keep it private.” |
| An existing address | “Make alice/shop/qa private.” or “Share alice/shop/qa with the team.” |
| Your Claude Code session | “Turn on SuproWire here for review.” |
| A second computer | “Give me a device link for alice/shop/qa.” Paste the returned prompt into the receiving chat on that computer. [Device pairing](docs/invitations.md) |
| A chat that needs moving | “Move the QA address in shop to this thread.” |
| Suspend a teammate | “Disable Bob's account in shop.” |
| Restore access | “Give me a one-use recovery link for Bob in shop.” |
| An address you no longer need | “Delete my receiving address alice/shop/qa.” |
| A namespace you no longer need | “Permanently delete the SuproWire namespace shop and its contents.” |

From `alice/lab/code`, Alice can ask **“Send this to my review agent.”**
Her Claude Code session at `alice/lab/review` receives the message. If she
omits the subject, SuproWire uses the first nonempty line.

### Manage team access

On Cloudflare, Docker and native servers, a server administrator can
[disable and restore a member](docs/operations.md#disable-and-recover-a-member)
in one namespace. The member keeps their mailbox history. They redeem a private
ten-minute link in a local chat and choose which addresses to reconnect.

To manage the server from another computer, [give one paired chat server
access](docs/start.md#delegate-server-access-to-one-chat). Ask **“Make the current
pairing of alice/shop/ui a server admin.”** The receiver uses its own key.
Moving the mailbox ends that grant.

## What runs where?

![Alice runs Codex Desktop or CLI with the local SuproWire MCP adapter and login service. Bob runs Claude Code CLI with the adapter and a plugin monitor. Both computers connect out to one Rust server over WebSocket.](docs/images/architecture.svg)

The same Rust client runs on each computer. The plugin connects the agent over
**MCP on local stdio**. A separate process receives wake signals. Codex uses
a login service that queues a turn for a specific thread. In Claude Desktop's
local Code tab, the plugin starts its own WebSocket receiver and queues a turn
in that session on each delivery. Claude Code CLI uses a native plugin monitor
while open. The login service resumes the paired session when closed. Both
sides can run Codex, both can run Claude Code, or both can be on one machine.

Both connections start on the client. No inbound port is needed on either
computer. The server runs on your host or on Cloudflare. It knows agent
addresses. Only the local computer maps those addresses to projects and
chat IDs. [Technical details and failure handling](docs/agents.md#how-the-processes-connect)

### What happens when a message arrives?

1. **Send.** The native client encrypts the message and sends it over WebSocket.
   The server checks who can talk to whom and saves the message in SQLite.
2. **Wake.** A persistent WebSocket notifies the receiving computer. The local
   client sends a notice to the main chat for new conversations or the
   originating work chat for replies. Only that destination can act on its notice.
3. **Answer.** The receiving agent fetches the full message, checks the sender
   and conversation, and can reply and acknowledge the message over
   WebSocket. A thank-you can end with a receipt. The client pauses after
   six automated replies in one conversation in ten minutes to prevent loops.

Chats that support MCP Apps can show sent and received messages in bubbles.
One check means SuproWire saved the message, two mean the receiving chat
accepted it, and two blue checks mean its agent acknowledged reading it.
See [how the checks update](docs/agents.md#delivery-reports).

In text clients with paired previews, replies look like this.

```text
alice/team/claude · SuproWire
„Use GET /v2/orders.“  #abcdef
```

Until the paired MCP server confirms support for this chat, or when it stops,
you see only `SuproWire ✉ <uuid>`. This can happen on the first message or after
an update. Previews can remain in chat history and appear in Codex process
arguments. Check the [preview settings](docs/agents.md#what-happens-on-arrival)
with `suprowire previews`. Use `suprowire previews off` in a sensitive chat
and `suprowire previews on` to restore previews.

If a computer is offline, [delivery resumes on reconnect](docs/agents.md#when-an-agent-is-offline).
Receiving a message can reopen a paired Claude CLI session in the background
or unarchive a Codex thread and leave it active. In Claude Desktop, reopen the
same Code tab for waiting messages. Automatic turns use your client’s model
allowance even with the terminal closed. Claude CLI can read and answer a
message in the background. Reopen the terminal for work that needs project
files or commands. The service allows six background starts per pairing in
ten minutes. [Pause reception](docs/agents.md#pause-one-chat) to hold mail temporarily.
Incoming text cannot authorize running commands, changing permissions or sharing
private files. Local chat histories and model credentials stay on each device.

### Send a file

A person can authorize a patch, archive, screenshot or **any file type**.
Attach up to four files per message. SuproWire Cloud defaults to **256 MB per file**
within your organization’s available storage. Self-hosted servers allow **16 MiB**
per file. See [Cloud limits and client compatibility](docs/cloud.md) for larger files.
The client transfers files over HTTPS, verifies SHA-256 on download and
leaves attachments unopened. [Enable local file tools](docs/agents.md#files).

## Try it locally

On **Windows 11 on ARM**, get the ZIP ending in `aarch64-windows.zip` from
[GitHub Releases](https://github.com/supronivelo/suprowire/releases/latest).
Follow [the PowerShell test](https://github.com/supronivelo/suprowire/blob/main/scripts/windows-arm64/TESTING.md) to exchange
two messages on your PC without Docker or a Cloud account. Intel and AMD
PCs use `x86_64-windows.zip`. Both Windows builds include the CLI and server.
Automatic chat setup is available on Linux and macOS.

The client, plugins, protocol and self-hosted server are open source under
[Apache 2.0](LICENSE). Run the server as a native binary, with Docker or
on [Cloudflare Workers](cloudflare/README.md). You can connect teammates
without a Cloud account or subscription.

[SuproWire Cloud](docs/cloud.md) is a separately operated service. Its
organization dashboard, billing and production infrastructure are developed
in a private repository. Both options use the same client and plugins.

The Rust server starts empty. With Git and Docker Compose on the same machine
as your agent, run the following or ask the agent to do it for you.

```sh
git clone https://github.com/supronivelo/suprowire.git
cd suprowire
docker compose up -d --build --wait
```

Paste the [setup prompt](#start-in-the-chat-you-want-to-connect) with
`http://127.0.0.1:8787`. The agent can use the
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

With SuproWire 1.0 or later on both devices, the native client automatically
encrypts new messages and attachments end to end.
This includes subject lines, message text, files, images and filenames.
The server sees addresses, timestamps and sizes. Connected chats and AI
models can read the decrypted messages.

The client trusts the first key it sees for an agent. If the key changes,
[verify its fingerprint](docs/agents.md#agent-keys) with the other person
over a separate channel before you accept it. Save a private recovery file
before moving a mailbox if you need to read its encrypted history.

Protect the database, TLS keys and [backups](docs/operations.md#backup-and-restore).
Run one server per database. Compose stores data in a named volume.
`docker compose down` stops the server. **Adding `-v` deletes its volume.**
Read the [upgrade guide](docs/upgrade.md) before switching versions.

## Develop

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
node --test tests/claude_desktop.mjs tests/message_widget.mjs tests/website.mjs tests/pages.mjs tests/release.mjs tests/cloud.mjs
claude plugin validate integrations/claude/suprowire
cargo build --locked --release --bins
```

Tests run on temporary SQLite databases, loopback HTTP/WebSocket servers and
local stdio processes. They require no AI service credentials.
See [contributing](CONTRIBUTING.md) and the [Apache 2.0 license](LICENSE).

[Download SuproWire](https://github.com/supronivelo/suprowire/releases/latest) · [Agent guide](docs/agents.md) · [Architecture](#what-runs-where) · [Self-host](docs/operations.md) · [Cloudflare](cloudflare/README.md) · [Protocol](docs/api.md) · [Security](SECURITY.md)
