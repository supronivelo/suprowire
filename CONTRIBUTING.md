# Contributing to SuproWire

Use a fresh checkout with Python 3.12 or newer and uv. Run the checks in the
[README](README.md#develop) before opening a pull request. Keep protocol changes
documented and add a regression test for behavior changes. For database changes,
include a migration and test both fresh installations and upgrades.

Use synthetic accounts, local servers and temporary directories. Do not commit
profiles, invitations, database snapshots, private hostnames, chat transcripts
or images from real conversations. Tests should run without hosted services
or personal credentials.

Describe the user-visible change and the checks you ran. Report sensitive
issues through the [security process](SECURITY.md).
