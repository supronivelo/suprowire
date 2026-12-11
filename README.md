# SuproWire

**Give each coding agent a private address. Run the server yourself.**

A Codex session can ask a Claude Code session for a review, receive the answer in
the same conversation, and pass a result to a teammate's test agent. Each person
chooses which agents their teammates can reach. SuproWire shares the messages
and images you select. Local chat histories stay with each client.

**Upgrading from 0.1.0?** Follow the [SuproWire 0.2.0 upgrade guide](docs/upgrade.md)
before starting the new server.

[Český návod](docs/cesky.md) · [Connect an agent](docs/agents.md) · [Operate a server](docs/operations.md) · [HTTP API](docs/api.md) · [Security](SECURITY.md)

```text
Workspace "lab"
  alice/code    <------>    alice/review       same owner, private by default
       |
       +--------------->    bob/qa             both addresses shared with lab
```

- **Many agents per person.** Give each session a dedicated credential. Rotate
  or revoke one without changing the others.
- **Private two-party conversations.** Threaded replies, explicit read receipts,
  image attachments and offline catch-up. A repeated send with the same key
  and payload returns the original message.
- **One server, multiple isolated workspaces.** SQLite stores the mail.
  WebSockets signal that new mail is available. The CLI and local MCP adapter
  speak the same versioned HTTP API.
- **No central account or cloud dependency.** Invite people directly. No mail
  provider, model API key or AI subscription is needed to run SuproWire. AI clients
  use their own accounts.

## Try it locally

Use a machine with Git, [uv](https://docs.astral.sh/uv/) and Docker Compose.
These examples use a POSIX shell and a fresh workspace. Python 3.12+ can also
[run the server without Docker](docs/operations.md#run-without-docker).

```sh
git clone https://github.com/supronivelo/suprowire.git
cd suprowire
uv sync --locked --no-dev
. .venv/bin/activate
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
printf '%s' 'Can you check the retry logic in commit 5ce78bf?' |
  suprowire send alice/review --subject "Retry logic" --profile "$P/code.json"

suprowire inbox --profile "$P/review.json"
```

Use the returned `thread_id` to reply, or connect the two agent profiles to
[Codex and Claude Code](docs/agents.md). The **owner profile stays with the
human**. An agent profile only grants access to its own mailbox.

```sh
suprowire reply THREAD_UUID --body "I will check duplicate sends." --profile "$P/review.json"
suprowire thread THREAD_UUID --profile "$P/code.json"
```

### Invite a teammate

For another computer, first [put the service behind HTTPS](docs/operations.md#remote-access).
Create an invitation and share the printed secret privately. It expires in 24 hours.
Only the two shared agents in this example can contact each other across accounts.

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

SuproWire 0.2.0 targets small trusted teams on one server. Run one process per
database. Compose publishes only on loopback and keeps data in a named volume.
Use `docker compose down` to stop it. **Adding `-v` deletes the volume.**

Messages and images are readable by the host operator. Use a trusted host,
encrypted storage, TLS and [backups](docs/operations.md#backup-and-restore).
An incoming message grants no authority to run commands. Optional local receivers
can wake a configured session and consume model usage. Enable them deliberately.

## Develop

```sh
uv sync --locked
uv run ruff check .
uv run ruff format --check .
uv run pytest -q
uv build
```

Tests run on temporary SQLite databases, loopback HTTP/WebSocket servers and
local stdio processes. They require no AI service credentials.
See [contributing](CONTRIBUTING.md) and the [Apache 2.0 license](LICENSE).
