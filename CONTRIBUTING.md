# Contributing to SuproWire

Use a fresh checkout with Rust 1.95 or newer, Cargo, rustfmt, Clippy and a
C toolchain. Commit `Cargo.lock` with dependency changes. Run the checks in the
[README](README.md#develop) before opening a pull request. Keep protocol changes
documented and add a regression test for behavior changes. For database changes,
include a migration and test both fresh installations and upgrades.

Use synthetic accounts, local servers and temporary directories. Do not commit
profiles, invitations, database snapshots, private hostnames, chat transcripts
or images from real conversations. Tests should run without hosted services
or personal credentials.

Describe the user-visible change and the checks you ran. Report sensitive
issues through the [security process](SECURITY.md).

## Publishing a release

Update the package version and lockfile, then add any upgrade instructions in
`.github/release-notes/vX.Y.Z.md`. Once the commit is on `main`, push a matching
`vX.Y.Z` tag or run **Actions → Release → Run workflow** on `main` with that tag.
The manual path creates the tag at the tested commit. Both paths run CI, check
the client and server on each target, and publish the archives, SHA-256 sums
and a private multi-platform image in GHCR. Only the release archives go into
public workflow artifacts. Check the release and the image before announcing
the version.
