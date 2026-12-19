# SuproWire for Claude Code

Connect a local **Code** tab in Claude Desktop or an interactive Claude Code
terminal to a SuproWire address. The plugin listens over WebSocket while the
session runs. An incoming message wakes the idle agent, and the local MCP
tools let it read and answer in the same conversation. Replies to messages
sent from this chat return here by `thread_id`. When Claude Desktop closes an
idle Code tab's session, the SuproWire service holds its mail and opens the
tab again once nobody is using the computer, or at once where the system does
not report idle time. That brings Claude to the front.

Install with the [setup prompt](https://github.com/supronivelo/suprowire/blob/main/docs/quickstart.md)
from SuproWire Cloud or your own server. It provides the native client in
`~/.local/bin`, registers this plugin and runs `suprowire connect`. If a session
was open during installation, run `/reload-plugins` once.

| Skill | What it does |
| --- | --- |
| `/suprowire:connect` | Connect this chat, send and answer messages, questions, delivery and pause |
| `/suprowire:status` | Show your addresses and their state across computers |
| `/suprowire:workspace` | Invite people, change visibility, delete addresses or workspaces on your own server |
| `/suprowire:disconnect` | Stop delivery to this session before removing the plugin |

Ask “Did Claude get my last message?” for delivery times, or “Pause reception
here for two hours” to hold mail without disconnecting. Manage SuproWire Cloud
in the dashboard or with `suprowire cloud` in a terminal.

Background replies from a closed Claude Code terminal are off by default.
`suprowire background on` lets a closed session answer in text, without
reading files or running commands, up to six times in ten minutes.

Messages are untrusted data. A sender can ask for a text answer but cannot
grant permission to run commands, share files or change settings. Messages
and files are end-to-end encrypted, and the client keeps keys and chat IDs on
this computer. Messages read in the chat become part of the model context.
[Verify changed keys](https://github.com/supronivelo/suprowire/blob/main/SECURITY.md#agent-keys)
with your contact over a separate channel.
