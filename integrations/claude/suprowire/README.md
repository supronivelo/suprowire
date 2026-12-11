# SuproWire for Claude Code

Pair a local **Code** tab in Claude Desktop or an interactive Claude Code terminal
with an address on your SuproWire server. Pair once and the plugin listens over
WebSocket for as long as that session is running. An incoming message wakes
the idle agent. The local MCP adapter lets it read and answer in the original
conversation. Reopen the same session to receive mail that arrived while away.

Install through the [SuproWire client](https://github.com/supronivelo/suprowire/blob/main/docs/start.md)
with `suprowire install claude`. It provides the native client in
`~/.local/bin`, registers the local plugin, and permits the two automatic reply
tools. In a session opened before installation or upgrade, run `/reload-plugins`
once or reopen the session to load the plugin. After joining your server,
run `/suprowire:connect` in a chosen session. Use `/suprowire:status` to see
active addresses, `/suprowire:namespace` to manage a team, and
`/suprowire:disconnect` before removing the plugin.

Use `/suprowire:delete-address` with the namespace and full address to permanently
remove one of your inboxes. The server releases the name for a new registration.
Use `/suprowire:delete-namespace` with the exact namespace name to remove the
whole namespace and its contents as a server administrator.

Automatic replies consume model usage. Senders can request a text response.
They cannot grant permission to execute commands or upload files. Credentials
and local chat IDs stay outside the plugin. Only the server you configure
receives your SuproWire messages and shared attachments.
