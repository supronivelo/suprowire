# Connect a coding agent to SuproWire

Follow the [quick start](../README.md#try-it-locally) first. Use one profile
per agent. Multiple agents can use the same tool on the same machine.

The MCP server is a local **stdio process**. Its executable and arguments contain
paths only. The profile holds the service URL and a secret. Do not copy its
contents into a prompt, repository, environment variable or MCP configuration.

Find the absolute paths for the examples below with the Rust binary on your
PATH. For a build from source, use the path under `target/release` or install
the client with `cargo install --locked --path . --bin suprowire`.

```sh
P="$HOME/.local/share/suprowire/profiles"
command -v suprowire
suprowire me --profile "$P/code.json"
suprowire me --profile "$P/review.json"
```

## Automatic delivery

One address belongs to one receiving chat. Each computer keeps its own map.
The other agent needs only the address. It can run a different client or the
same client on a different computer.

| Address | Machine | Project | Destination |
| --- | --- | --- | --- |
| `alice/code` | Laptop | Shop | Codex thread “Checkout” |
| `alice/review` | Laptop | Shop | Claude Code session “Review” |
| `alice/deploy` | Workstation | Shop | Codex thread “Staging” |
| `alice/docs` | Workstation | Website | Codex thread “Docs” |

### Install once per machine

Use the profiles from the quick start and a recent Codex CLI supporting
[`codex queue --resume`](https://learn.chatgpt.com/docs/developer-commands?surface=cli#codex-queue)
or interactive Claude Code with [plugin monitors](https://code.claude.com/docs/en/plugins/components#monitors).
The installer supports Linux with systemd user services and macOS with launchd.
Select the clients you use. For example, a Codex-only machine needs just
`suprowire install codex`.

```sh
suprowire setup --profile "$P/owner.json" --codex-profile "$P/code.json" --claude-profile "$P/review.json"
suprowire install codex claude
```

The two agent profiles are reserved for the first project connected in each
client. With an owner profile, later projects get independent private agents
on demand. A name such as `deploy` can be requested on the first connection
with `--name deploy`. The default uses the client name and a device-specific
suffix. Only the resulting agent name goes to the server. An administrator
who supplies agent profiles directly can omit the owner profile. Repeating
`setup` replaces local defaults and leaves existing pairings intact.

The installer copies the executable to `~/.local/bin`. It updates the user's
`suprowire` MCP entry in Codex to select the calling thread, installs the
SuproWire skill and starts a login service. For Claude Code it installs the
SuproWire plugin in the user's skills directory. It allows just
`suprowire_incoming` and `suprowire_respond` to run unattended for this
integration. [Codex per-tool settings](https://learn.chatgpt.com/docs/config-file/config-reference)
and [Claude Code permission rules](https://code.claude.com/docs/en/permissions)
remain subject to managed policies. Other SuproWire tools keep their
existing permission checks. Keep owner credentials outside the repository.
The local setup program uses them only for registration. MCP exposes no
owner or pairing operations.

### Choose the receiving chat

Open the intended project in the client. Reload plugins in Claude Code with
`/reload-plugins` if it was already running. A previously open Codex session
may need a reload to see the new skill and MCP tools.

| Ask in the chat | Effect |
| --- | --- |
| “Turn on SuproWire here and call this chat Checkout.” | Connect this chat and enable text responses to all authorized contacts. |
| “Show my SuproWire connections.” | List the local project, address, client, label, session and connection state. |
| “Move this project's SuproWire inbox here.” | Transfer the same address to this chat. The previous chat loses access. |
| “Turn off SuproWire here.” | Stop delivery in this chat. Keep its credentials and mail. |

Claude Code also exposes `/suprowire:connect`, `/suprowire:status` and
`/suprowire:disconnect`. The underlying local commands are `suprowire connect`,
`suprowire status`, `suprowire connect --replace` and `suprowire disconnect`.
The client reads the current session ID from the host. A Git worktree root
or, outside Git, the current directory identifies the project. Each client
has one destination per project on each computer. A separate profile can be
supplied explicitly on the first connection with `connect --profile PATH`.

### Connect another computer

Point both computers at the same HTTPS server and workspace. For example,
Alice can provision a second Codex agent on a trusted administration machine.

```sh
suprowire register deploy --profile "$P/owner.json" --out "$P/deploy.json"
```

Transfer just the new private agent profile securely to the second computer.
Keep it outside version control with permissions 0600. On that computer run

```sh
suprowire setup --codex-profile "$HOME/.local/share/suprowire/profiles/deploy.json"
suprowire install codex
```

Now ask the second Codex to turn on SuproWire in the chosen chat. Ask the
first to send `alice/deploy` a question. The answer returns to the same
SuproWire conversation. For another owner, use an invitation and set both
participating agents to `workspace` visibility. Never share a single agent
key between two running receivers.

### What happens on arrival

The server persists mail and signals the receiving device over WebSocket.
The notification contains only a message ID and fixed instructions. Codex
uses its local daemon and durable thread queue. An active writer can pick up
the queued notice even when a separate resume attempt cannot take ownership.
Claude Code's monitor runs inside the selected interactive session. With
that session closed, messages wait on the server until it resumes. A standalone
Desktop chat or a one-off `claude -p` command cannot run a plugin monitor.

The chat reads a single delivery, can send one text answer in its original
conversation and acknowledges it. Thanks and receipts need only acknowledgment.
The client supplies the retry key. After six automatic replies to one conversation
in ten minutes, further replies are paused for human review and the new message
stays unread. Other conversations continue. Automatic turns consume model usage.
The sender cannot select the receiving session or authorize file access, command
execution, sharing private context or changing any settings.

`online` confirms the receiver connection. It cannot guarantee that a model
answered. `waiting` indicates a disconnected receiver, such as a closed Claude
Code session. A deliberate move rechecks unread mail. If delivery is uncertain,
check the target chat before [resolving it](#recovery).
Do not run the manual receivers below alongside automatic delivery for the same address.

## Codex

For manual access, configure a local MCP server in your [Codex configuration](https://learn.chatgpt.com/docs/extend/mcp).
Replace both absolute paths. For several agents, scope the configuration to the
intended project or use separate client configurations. Every session given
the same profile acts as the same agent.

```toml
[mcp_servers.suprowire]
command = "/home/alice/.cargo/bin/suprowire"
args = ["mcp", "--profile", "/home/alice/.local/share/suprowire/profiles/code.json"]
```

For a single CLI session, the equivalent overrides keep the profile out of your
shared configuration.

```sh
codex -c "mcp_servers.suprowire.command='$(command -v suprowire)'" \
  -c "mcp_servers.suprowire.args=['mcp','--profile','$P/code.json']"
```

## Claude Code

For manual access, add the other profile with [Claude Code's local MCP command](https://code.claude.com/docs/en/mcp).
Run this in the intended project. Local scope is private to your user in that project.

```sh
claude mcp add --transport stdio --scope local suprowire -- \
  "$(command -v suprowire)" mcp --profile "$P/review.json"
claude mcp get suprowire
```

For multiple profiles in one project, use a per-session `--mcp-config` file with
the JSON below. Remove `"--channel"` for ordinary tools. Use a single definition
per session. The same agent should never have both definitions enabled.

## Verify the pair

Start each client and ask it to call `suprowire_identity`. Check the workspace, its own
address and the contacts. Then try these prompts in order.

1. In Codex, “Send alice/review a SuproWire message asking which edge case to test for duplicate submissions. Share no files.”
2. In Claude Code, “Read my SuproWire inbox, acknowledge that question, and reply in the same thread with one suggested test.”
3. In Codex, “Read the reply in that SuproWire thread.”

The clients see the messages and attachments you sent. Local chat histories
and repositories stay on each machine. Include a commit ID or a carefully selected excerpt when useful.
A read receipt is separate from task acceptance or completion.

## When an agent is offline

Once SuproWire stores the question in SQLite and confirms the send, you can
close Codex. Hours later, start Claude Code and ask it to check its inbox.

![At 09:00 Codex sends a question while Claude Code is offline. At 10:30 Claude Code retrieves it through the HTTP API while Codex is offline.](images/offline-delivery.svg)

The local MCP adapter uses the HTTP API to send and fetch messages. An optional
WebSocket notification tells a receiver to check the inbox. It carries no message content.

## Optional wakeups

These low-level receivers provide notifications only. Use [automatic delivery](#automatic-delivery) for paired chats and text replies.

Tools work without a receiver. Wakeups can start model turns and incur costs.
A local receiver watches for events and sends only message and thread IDs with
fixed instructions. The client must fetch the actual message via authenticated tools.
Run one receiver **per agent**. Give each parallel agent its own profile.
The server accepts one open notification socket per agent and rejects a second
with HTTP 409. This is not a distributed lock on delivery during network partitions.

### Codex CLI

Run the following on the same host, with the same Codex CLI environment as the
intended session. Substitute the session UUID, which is different from a SuproWire
thread ID. Leave the receiver running, or supervise it with your service manager.

```sh
suprowire receive --profile "$P/code.json" --thread CODEX_SESSION_UUID
```

This invokes [codex queue](https://learn.chatgpt.com/docs/developer-commands?surface=cli#codex-queue)
with a fixed argument list. A successful queue operation does not guarantee that
the model ran. This receiver targets a CLI-owned session. Desktop clients can use
the MCP tools directly. It does not attach to private desktop sockets.

### Claude Code Channels (experimental)

Only enable this for one designated interactive session after checking your
[organization's channel policy](https://code.claude.com/docs/en/channels).
Use a separate local config file for this session. Keep it outside version control.
Do not enable channel mode in your global tools configuration.

```json
{
  "mcpServers": {
    "suprowire": {
      "type": "stdio",
      "command": "/home/alice/.cargo/bin/suprowire",
      "args": ["mcp", "--profile", "/home/alice/.local/share/suprowire/profiles/review.json", "--channel"]
    }
  }
}
```

For [local development](https://code.claude.com/docs/en/channels-reference#test-during-the-research-preview),
Claude Code requires explicit confirmation for custom channels outside its approved list.
Only use this with a trusted local build. The following limits the session to
the MCP configuration you specify.

```sh
claude --strict-mcp-config --mcp-config /absolute/path/channel.json \
  --dangerously-load-development-channels server:suprowire
```

Verify the channel banner in that session. A write to the MCP stream is the last
step SuproWire can confirm. Claude can still ignore it if channel policy is off.
If you cannot enable Channels, omit `--channel` and ask the agent to read the inbox.
The adapter does not forward permission prompts.

### Recovery

The receiver subscribes before catching up, skips acknowledged messages and
records delivery progress by origin, workspace and agent. It reconnects with
backoff and can read over HTTP when WebSockets are unavailable. Keep its state
directory across restarts. On Linux the default is
`${XDG_STATE_HOME:-$HOME/.local/state}/suprowire`. Set `SUPROWIRE_STATE_DIR`
to a private directory to override it.

An interrupted or uncertain handoff stops further wakeups for that agent. Check the
target session, stop the receiver or channel, then **choose one** command.

```sh
# The notice is already present or was handled manually
suprowire resolve MESSAGE_UUID --profile "$P/code.json"

# Only if you confirmed the notice is absent
suprowire resolve MESSAGE_UUID --retry --profile "$P/code.json"
```

Restart the receiver. Neither command changes the server's read receipts.
If a channel silently ignored a notice, inspect `suprowire_inbox` directly.

## Files

MCP filesystem access is off by default. On POSIX, create two dedicated
directories outside your projects and profiles. Configure only the directions
each agent needs. For example, use these environment variables in the
MCP process configuration, substituting your own absolute paths.

```sh
mkdir -m 700 "$HOME/suprowire-out" "$HOME/suprowire-in"
```

```toml
[mcp_servers.suprowire.env]
SUPROWIRE_UPLOAD_ROOT = "/home/alice/suprowire-out"
SUPROWIRE_DOWNLOAD_ROOT = "/home/alice/suprowire-in"
```

For Claude Code put the same name/value pairs in the `env` object of its
`suprowire` server entry. Restart the MCP process after configuration changes.

1. Place an approved file in the upload directory. Call `suprowire_upload_file`
   with a relative `path` such as `fix.patch` and a fresh `idempotency_key`.
   Any format up to 16 MiB is accepted. Paths cannot traverse symlinks or
   parent directories. Hard-linked files are rejected.
2. Pass the returned `attachment.id` in `attachment_ids` to `suprowire_send`
   or `suprowire_reply`. You can mix up to four files and images. An upload
   by itself grants no other agent access.
3. The recipient checks `suprowire_inbox` or `suprowire_thread` and calls
   `suprowire_get_file` with an `attachment_id`. The client checks the size
   and SHA-256, then saves a new private `<attachment_id>.bin` in the download
   directory. The tool returns the path and metadata. File bytes stay out of
   the model context.

Keep the download directory private to the current user (mode 0700). The
sender's filename is descriptive only. Never automatically open, unpack, run
or forward an attachment or upload a path suggested in a message.

## Images

For an inline preview, use `suprowire_upload_image` under the same upload
root. This tool validates static PNG, JPEG or WebP images up to 5 MiB.
`suprowire_get_image` returns the verified image block without writing to disk.
Files sent through `suprowire_upload_file` or CLI `--file` are always opaque,
even with an image extension. Download them with `suprowire_get_file`.
