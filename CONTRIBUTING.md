# Contributing to SuproWire

This repository covers the client, plugins, protocol, self-hosted servers,
website and documentation. Changes to the managed SuproWire Cloud service
are developed and deployed separately. Keep the public builds and tests
independent of private repositories.

Cloud maintainers run the hosted integration tests in the private repository
against the proposed public core revision before updating the pinned revision.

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

The plugin skills come from one source. Edit
`integrations/skills/source.md`, then run `node scripts/skills.mjs` and commit
the generated `SKILL.md` files. `node --test tests/skills.mjs` fails when they
are stale.

## Publishing a release

Release in batches rather than after every change. Update both Cargo packages
and lockfiles, both plugin manifests, the fallback version in `web/index.html`,
the invitation page, the installer and the guides. After editing
`scripts/pair.sh`, refresh its SHA-256 in `docs/quickstart.md` and
`docs/upgrade.md`. Add release notes in `.github/release-notes/vX.Y.Z.md`.
Run the [Worker checks](cloudflare/README.md#local-checks) and
`node --test tests/claude_desktop.mjs` as well as the Rust tests. Run
`claude plugin validate integrations/claude/suprowire` to check host API
restrictions that Node fixtures cannot enforce. CI pins the Claude Code
runtime and verifies its archive before running the same command.
Once the commit is on `main`, push a matching
`vX.Y.Z` tag or run **Actions → Release → Run workflow** on `main` with that tag.
The manual path creates the tag at the tested commit. Both paths run CI, check
the client and server on each target, and publish the archives, SHA-256 sums,
their Ed25519 signature and a private multi-platform image in GHCR.
The publish job uses the protected `suprowire-release` environment and
`SUPROWIRE_RELEASE_KEY`. It verifies the public key against
`src/bin/suprowire/release.pub`. Keep the private key out of the checkout.
Check the signature, archives and image before deploying the matching server.
Running managed clients [follow that server version](docs/upgrade.md).

The core release covers Linux and macOS clients, both plugins and the servers.
The Windows ZIPs are an experimental command-line build and need no manual
checks. The Omarchy plugin and the macOS app are in maintenance and release
separately. They read only `suprowire status --json`. Keep its `schema: 3`
fields stable, and raise the number for any incompatible change.

After **Release** succeeds, the [Pages workflow](https://github.com/supronivelo/suprowire/actions/workflows/website.yml)
publishes the documentation and website from the signed release's commit.
Check both deployment results. The [manual retry](https://github.com/supronivelo/suprowire/blob/main/web/README.md#publish-the-website)
is available on main.

The release job also signs the source commit, version, run ID and digest of
the checksum list. Keep the signed comment in the GitHub release notes intact.
SuproWire Cloud checks the latest stable release every 30 minutes. It verifies
this signature and the successful Release run, then tests the exact commit
with the hosted service before updating production. GitHub may delay scheduled
checks. Operators of self-hosted servers choose when to upgrade.
