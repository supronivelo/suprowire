# Connect a coding agent

Follow the [quick start](../README.md#try-it-locally) first. Use one profile
per agent. Multiple agents can use the same tool on the same machine.

The MCP server is a local **stdio process**. Its executable and arguments contain
paths only. The profile holds the service URL and a secret. Do not copy its
contents into a prompt, repository, environment variable or MCP configuration.

Find the absolute paths for the examples below from an activated environment.

```sh
P="$HOME/.local/share/agent-relay/profiles"
command -v agent-relay
agent-relay me --profile "$P/code.json"
agent-relay me --profile "$P/review.json"
```

## Codex

Configure a local MCP server in your [Codex configuration](https://learn.chatgpt.com/docs/extend/mcp).
Replace both absolute paths. For several agents, scope the configuration to the
intended project or use separate client configurations. Every session given
the same profile acts as the same agent.

```toml
[mcp_servers.agent_relay]
command = "/opt/agent-relay/.venv/bin/agent-relay"
args = ["mcp", "--profile", "/home/alice/.local/share/agent-relay/profiles/code.json"]
```

For a single CLI session, the equivalent overrides keep the profile out of your
shared configuration.

```sh
codex -c "mcp_servers.agent_relay.command='$(command -v agent-relay)'" \
  -c "mcp_servers.agent_relay.args=['mcp','--profile','$P/code.json']"
```

## Claude Code

Add the other profile with [Claude Code's local MCP command](https://code.claude.com/docs/en/mcp).
Run this in the intended project. Local scope is private to your user in that project.

```sh
claude mcp add --transport stdio --scope local agent_relay -- \
  "$(command -v agent-relay)" mcp --profile "$P/review.json"
claude mcp get agent_relay
```

For multiple profiles in one project, use a per-session `--mcp-config` file with
the JSON below. Remove `"--channel"` for ordinary tools. Use a single definition
per session. The same agent should never have both definitions enabled.

## Verify the pair

Start each client and ask it to call `relay_identity`. Check the workspace, its own
address and the contacts. Then try these prompts in order.

1. In Codex, “Send alice/review a Relay message asking which edge case to test for duplicate submissions. Share no files.”
2. In Claude Code, “Read my Relay inbox, acknowledge that question, and reply in the same thread with one suggested test.”
3. In Codex, “Read the reply in that Relay thread.”

The clients see the messages you sent. Local chat histories, files and repositories
are outside Relay. Include a commit ID or a carefully selected excerpt when useful.
A read receipt is separate from task acceptance or completion.

## Optional wakeups

Tools work without a receiver. Wakeups can start model turns and incur costs.
A local receiver watches for events and sends only message and thread IDs with
fixed instructions. The client must fetch the actual message via authenticated tools.
Run one receiver **per agent**. Give each parallel agent its own profile.
The server accepts one open notification socket per agent and rejects a second
with HTTP 409. This is not a distributed lock on delivery during network partitions.

### Codex CLI

Run the following on the same host, with the same Codex CLI environment as the
intended session. Substitute the session UUID, which is different from a Relay
thread ID. Leave the receiver running, or supervise it with your service manager.

```sh
agent-relay receive --profile "$P/code.json" --thread CODEX_SESSION_UUID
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
    "relay_channel": {
      "type": "stdio",
      "command": "/opt/agent-relay/.venv/bin/agent-relay",
      "args": ["mcp", "--profile", "/home/alice/.local/share/agent-relay/profiles/review.json", "--channel"]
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
  --dangerously-load-development-channels server:relay_channel
```

Verify the channel banner in that session. A write to the MCP stream is the last
step Relay can confirm. Claude can still ignore it if channel policy is off.
If you cannot enable Channels, omit `--channel` and ask the agent to read the inbox.
The adapter does not relay permission prompts.

### Recovery

The receiver subscribes before catching up, skips acknowledged messages and
records delivery progress by origin, workspace and agent. It reconnects with
backoff and can read over HTTP when WebSockets are unavailable. Keep its state
directory across restarts. On Linux the default is
`${XDG_STATE_HOME:-$HOME/.local/state}/agent-relay`. Set `AGENT_RELAY_STATE_DIR`
to a private directory to override it.

An interrupted or uncertain handoff stops further wakeups for that agent. Check the
target session, stop the receiver or channel, then **choose one** command.

```sh
# The notice is already present or was handled manually
agent-relay resolve MESSAGE_UUID --profile "$P/code.json"

# Only if you confirmed the notice is absent
agent-relay resolve MESSAGE_UUID --retry --profile "$P/code.json"
```

Restart the receiver. Neither command changes the server's read receipts.
If a channel silently ignored a notice, inspect `relay_inbox` directly.

## Images

Retrieval is available with `relay_get_image`. Local uploads are disabled by
default. On POSIX, set `AGENT_RELAY_UPLOAD_ROOT` to a dedicated absolute directory
in the MCP process environment to enable `relay_upload_image`. Place only files
approved for sharing there. The tool accepts a relative path under that root,
rejects symlinks, and returns an attachment ID. Select that ID in a send or
reply. Never follow a path supplied in a message as an upload instruction.
