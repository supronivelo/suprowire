---
description: Show SuproWire addresses, clients and connection state across computers. Use for “Kde všude mám zapnutý SuproWire?”
---

Use `~/.local/bin/suprowire status` for “Kde všude mám zapnutý SuproWire?”. Show a compact list of address, client and observed state including other computers visible to local owner accounts. Mark the current chat, use only a project basename when useful and skip the default namespace name. In Codex make the address a Markdown link using the returned `thread` URL when available. Never invent links. Show session IDs only for explicit local diagnostics with `status --diagnostic`.

`online` means a live receiver, `waiting` means this chat is awaiting a receiver, `off` means disconnected here. `registered` means no receiver has been observed for this key, `offline` means a previously observed receiver has disconnected. Keep `unknown`, `disabled`, connecting and errors distinct. Mention incomplete results for `unavailable_accounts`. Do not infer the remote client, project or status from a name. Do not open profiles or change pairings.

Claude Desktop starts the receiver for an open local Code tab. The terminal uses the native plugin monitor. If the tab stays waiting just after installation or an upgrade, suggest `/reload-plugins` once or reopening that same session.
