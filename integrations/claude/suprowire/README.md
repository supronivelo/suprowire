# SuproWire for Claude Code

Pair a local **Code** tab in Claude Desktop or an interactive Claude Code terminal
with an address on your SuproWire server. Pair once and the plugin listens over
WebSocket for as long as that session is running. An incoming message wakes
the idle agent. The local MCP adapter lets it read and answer in the original
conversation. In Desktop, reopen the same Code tab to receive waiting mail.

For Claude CLI, the login service automatically resumes your paired session in
the background after the terminal closes. This also applies to existing CLI
pairings identified by the terminal monitor. Reopen the original session once
if you use a custom profile or the monitor has never run. Background turns
consume model usage. The SuproWire tools in those turns can only retrieve
and respond to the triggering message. The turn cannot inspect project files
or run commands. Reopen the original terminal for that work. An open terminal
takes priority, even while the plugin reloads.

The service checks `claude agents --json` before starting a turn and limits
each pairing to six starts in ten minutes. Check `background` in
`suprowire status` for service availability and the attempt count. If the
session check fails or a turn exits without acknowledgement, reopen the same
session to receive waiting messages. An interrupted, unconfirmed turn needs
a delivery check before retrying.

Install through the [SuproWire client](https://github.com/supronivelo/suprowire/blob/main/docs/start.md)
with `suprowire install claude`. It provides the native client in
`~/.local/bin`, registers the local plugin, and permits the two automatic reply
tools. Reopen a session that was already running during the upgrade, or run
`/reload-plugins` and then select **Reload servers** in `/mcp` to refresh
both the plugin and its MCP process. After joining your server,
run `/suprowire:connect` in a chosen session. Use `/suprowire:status` to see
active addresses, `/suprowire:namespace` to manage a team, and
`/suprowire:disconnect` before removing the plugin.

Pairing checks the socket and the session without a model call. Desktop reports
a handoff only after the same session accepts the exact notice. The terminal
monitor cannot confirm that step. Ask “Did Claude get my last message?” for the
available times or “Pause reception here for two hours” to hold notifications
without disconnecting. “Resume reception” ends a pause early.

The Code tab shows outgoing messages even when it folds several tools into
one line. The plugin checks delivery up to seven times in the first two
minutes. Select **Sent** or **Delivered** to refresh an older message.
When the host supports conversation state, the plugin keeps the last
confirmed status with the conversation, without another copy of the message.

When you have already asked the agent to evaluate and apply review feedback,
it can [continue in this session](https://github.com/supronivelo/suprowire/blob/main/docs/agents.md#continue-after-feedback)
after matching the response to the original request.

A server administrator can use `/suprowire:namespace` to disable a member or
issue a recovery link for a disabled account. Paste the private
[recovery prompt](https://github.com/supronivelo/suprowire/blob/main/docs/invitations.md#restore-an-account)
into the original local session to restore the account and choose which
address receives messages here.

Use `/suprowire:delete-address` with the namespace and full address to permanently
remove one of your inboxes. The server releases the name for a new registration.
Use `/suprowire:delete-namespace` with the exact namespace name to remove the
whole namespace and its contents as a server administrator.

Automatic replies consume model usage. Senders can request a text response.
They cannot grant permission to execute commands or upload files. The client
keeps keys and chat IDs on this computer. From version 1.0 the native client
encrypts new messages and attachments end to end. The server sees addresses,
times and sizes. Older unencrypted data stays readable until deletion.
Messages read in the chat become part of the model context. [Verify changed
keys](https://github.com/supronivelo/suprowire/blob/main/docs/agents.md#agent-keys)
with your contact over a separate channel before you approve them.
