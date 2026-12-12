---
description: Stop automatic SuproWire delivery in this Claude Code session.
---
For a temporary pause, keep the pairing. Use `~/.local/bin/suprowire pause --for 2h` for two hours or `pause --until` with the requested RFC 3339 deadline. Use `resume` to end it early.

Only on the local user's explicit request to disconnect, run `~/.local/bin/suprowire disconnect --client claude`, then `~/.local/bin/suprowire status`. Report whether this session was connected and is now off. The mailbox and credentials remain available for reconnecting.
