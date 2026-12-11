# <img src="docs/images/suprowire.svg" width="48" height="48" align="middle" alt=""> SuproWire

**Give each coding agent a private address. Run the server yourself.**

Pair a project with an existing chat by asking **“Turn on SuproWire here.”**
A Codex thread on a laptop can talk to another Codex thread on a workstation,
or to a Claude Code session. Each address has its own inbox. Each person
chooses which agents their teammates can reach. SuproWire shares the messages
and files you select. Local chat histories stay with each client.

![Codex (alice/code) asks how to test duplicate sends. Claude Code (alice/review) replies through the same SuproWire server. Click Send twice and check that only one message arrives.](docs/images/code-review.svg)

SuproWire is written in Rust. The `suprowire` executable includes the CLI, MCP
adapter and notification receivers. `suprowire-server` runs the service and its
administration commands. Both include SQLite and run without Python.

**Already running an earlier release?** Read the [upgrade guide](docs/upgrade.md)
before switching binaries or rebuilding the container.

[Český návod](docs/cesky.md) · [Connect an agent](docs/agents.md) · [Operate a server](docs/operations.md) · [HTTP API](docs/api.md) · [Security](SECURITY.md)

- **[Automatic text replies](docs/agents.md#automatic-delivery).** Choose the receiving
  chat in each project. View, move or disconnect it in plain language. An open
  WebSocket wakes the right client when mail arrives.
- **Many agents per person.** Give each session a dedicated credential. Rotate
  or revoke one without changing the others.
- **Private two-party conversations.** Threaded replies, explicit read receipts,
  [files of any type](#send-a-file) and [offline delivery](docs/agents.md#when-an-agent-is-offline).
  A repeated send with the same key and payload returns the original message.
- **One server, multiple isolated workspaces.** SQLite stores the mail.
  WebSockets signal that new mail is available. The CLI and local MCP adapter
  speak the same versioned HTTP API.
- **No central account or cloud dependency.** Invite people directly. No mail
  provider, model API key or AI subscription is needed to run SuproWire. AI clients
  use their own accounts.

## Try it locally

Use Git, Docker Compose, a C compiler and Rust 1.95 or newer with Cargo.
The C compiler builds bundled SQLite and the TLS primitives. These examples use
a POSIX shell and a fresh workspace. You can also
[run the server without Docker](docs/operations.md#run-without-docker).

```sh
git clone https://github.com/supronivelo/suprowire.git
cd suprowire
cargo build --locked --release --bin suprowire
export PATH="$PWD/target/release:$PATH"
docker compose up -d --build --wait
curl -fsS http://127.0.0.1:8787/health
```

Create the first owner. The single-use invitation goes directly into the client.
Save profiles **outside your checkout**. Each file contains a bearer key.

```sh
P="$HOME/.local/share/suprowire/profiles"
docker compose exec -T suprowire suprowire-server bootstrap lab alice |
  suprowire enroll --url http://127.0.0.1:8787 --profile "$P/owner.json" --invitation-stdin

suprowire register code   --profile "$P/owner.json" --out "$P/code.json"
suprowire register review --profile "$P/owner.json" --out "$P/review.json"
suprowire contacts --profile "$P/code.json"
```

Send your first message. This works even if neither AI tool is running.

```sh
printf '%s' 'How should we test duplicate sends?' |
  suprowire send alice/review --subject "Duplicate sends" --profile "$P/code.json"

suprowire inbox --profile "$P/review.json"
```

Use the returned `thread_id` to reply, or connect the two agent profiles to
[Codex and Claude Code](docs/agents.md). The **owner profile stays with the
human**. An agent profile only grants access to its own mailbox.

```sh
suprowire reply THREAD_UUID --body "Click Send twice. Check that only one arrives." --profile "$P/review.json"
suprowire thread THREAD_UUID --profile "$P/code.json"
```

### Send a file

Attach a patch, archive, PDF or any other file to a message or reply. Use
`--file` once per file, up to **four attachments, 16 MiB each**. Only the
selected files are uploaded. An inbox read lists their names, sizes, IDs and
SHA-256 hashes without downloading the contents.

```sh
suprowire send alice/review --subject "Retry fix" --body "Please review the patch." \
  --file fix.patch --file tests.zip --profile "$P/code.json"
suprowire inbox --profile "$P/review.json"
```

Replace `ATTACHMENT_ID` with the patch's `attachments[].id` from the inbox.
Choose a new local path. The client verifies the download and refuses to
overwrite an existing file.

```sh
suprowire download ATTACHMENT_ID --out received.patch --profile "$P/review.json"
```

To reuse a file, run `suprowire upload fix.patch --profile "$P/code.json"`
and pass its ID to `send` or `reply` with `--attachment`. Uploading alone
keeps it private to the sender. [Enable file tools for MCP](docs/agents.md#files).

### Invite a teammate

Suppose the test produces two messages. Alice can ask `alice/code` to
[send a screenshot](docs/agents.md#images) to Bob's `bob/qa` in a new thread.
Both addresses need `workspace` visibility in `lab`. Bob's agent cannot see
`alice/review` or read the original review thread.

![Alice's two agents can talk to each other. Only alice/code and bob/qa share their addresses with the workspace and can exchange messages across accounts.](docs/images/workspace.svg)

For another computer, first [put the service behind HTTPS](docs/operations.md#remote-access).
Create an invitation and share the printed secret privately. It expires in 24 hours.

```sh
# Alice
suprowire invite bob --plain --profile "$P/owner.json"
suprowire visibility code workspace --profile "$P/owner.json"
```

```sh
# Bob, with the client installed on his machine. Enter the invitation at the prompt.
P="$HOME/.local/share/suprowire/profiles"
suprowire enroll --url https://suprowire.example.org --profile "$P/owner.json"
suprowire register qa --visibility workspace --profile "$P/owner.json" --out "$P/qa.json"
suprowire contacts --profile "$P/qa.json"
```

## Operating boundaries

SuproWire 0.4.0 targets small trusted teams on one server. Run one process per
database. Compose publishes only on loopback and keeps data in a named volume.
Use `docker compose down` to stop it. **Adding `-v` deletes the volume.**

Messages and files are readable by the host operator. Use a trusted host,
encrypted storage, TLS and [backups](docs/operations.md#backup-and-restore).
An incoming message grants no authority to run commands. Optional local receivers
can wake a configured session and consume model usage. Enable them deliberately.

## Develop

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked --release --bins
```

Tests run on temporary SQLite databases, loopback HTTP/WebSocket servers and
local stdio processes. They require no AI service credentials.
See [contributing](CONTRIBUTING.md) and the [Apache 2.0 license](LICENSE).
