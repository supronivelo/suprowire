Pairing a Claude CLI session now enables background delivery by default.
Updating a device with an existing terminal pairing can set up the login
service automatically. Messages can use your model allowance with the terminal
closed. Check `background` in `suprowire status` or pause reception before
you leave.

- The service checks that the original session is closed before resuming it.
  Each pairing allows six background starts per ten minutes. Background turns
  can answer messages. Reopen the terminal for file access or commands.
- For an older session with a custom profile or no recorded monitor, open
  the original session once with the correct profile. If `needs_monitor`
  appears, reload the plugin there to collect waiting messages. Claude Desktop
  still receives messages through its open Code tab.
- When Codex explicitly rejects a notice because the destination is archived,
  SuproWire unarchives that thread, retries once and leaves the thread active.

Omarchy compatibility was checked with widget 0.6.1. Update SuproWire first,
then run `omarchy plugin update supronivelo.suprowire`.
