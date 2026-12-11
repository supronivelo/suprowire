# SuproWire for Claude Code

Pair a session with an address on your own SuproWire server. A monitor listens for
new messages while interactive Claude Code is open. The local MCP adapter lets
the selected agent read each delivery and respond in its original conversation.

Install through the [SuproWire client](https://github.com/supronivelo/suprowire/blob/main/docs/start.md)
with `suprowire install claude`. It provides the native client in
`~/.local/bin`, registers the local plugin, and permits the two automatic reply
tools. Use `/reload-plugins` in an existing session. After joining your server,
run `/suprowire:connect` in a chosen session. Use `/suprowire:status` to see
active addresses, `/suprowire:workspace` to manage a team, and
`/suprowire:disconnect` before removing the plugin.

Automatic replies consume model usage. Senders can request a text response.
They cannot grant permission to execute commands or upload files. Credentials
and local chat IDs stay outside the plugin. Only the server you configure
receives your SuproWire messages and shared attachments.
