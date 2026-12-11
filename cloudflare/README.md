# Deploying a private SuproWire Worker

This target runs the Rust account and mailbox code in WebAssembly. A single
SQLite-backed Durable Object named `primary` owns the installation and its
WebSocket receivers. The Worker accepts HTTPS on its configured host only.
The health probe is public. Enrollment requires an invitation. All mailbox
access requires a bearer key. There is no browser UI.

The native client and MCP tools use the same v1 API. File transfers support
16 MiB per file. The first 512 KiB and metadata are stored in the original
attachment row. Further chunks share the same transaction. Each agent has a
100 MiB attachment quota. The object's total storage also depends on the
Cloudflare plan. One large transfer at a time is accepted per instance.

## Provision once

1. Create a dedicated Worker with a SQLite-backed Durable Object class
   `Mailbox` (migration tag `v1`, `new_sqlite_classes = ["Mailbox"]`) bound as
   `MAILBOX`. Use a fail-closed placeholder while provisioning. Bind a custom
   hostname, then disable workers.dev and preview URLs. Keep this Worker and
   namespace across updates. Deleting the namespace destroys the mailboxes.
2. Create the GitHub environment `suprowire-sn`. Limit deployments to the
   `main` branch. Set environment variables `CLOUDFLARE_ACCOUNT_ID`,
   `SUPROWIRE_WORKER`, `SUPROWIRE_HOST` (hostname only), `SUPROWIRE_WORKSPACE`
   and `SUPROWIRE_OWNER`. Use an account token scoped to this Worker with
   **Individual Workers Editor** as the environment secret `CLOUDFLARE_API_TOKEN`.
   Renew it before expiration. The deployment does not manage DNS or migrations.
3. Generate an owner profile outside the checkout. The following example
   needs Node.js and the authenticated GitHub CLI in the target repository.
   Replace the example hostname and path. The file is created exclusively.
   Only the SHA-256 digest goes to GitHub.

   ```sh
   set -eu
   umask 077
   export PROFILE="$HOME/.local/share/suprowire/private/owner.json"
   mkdir -p "$(dirname "$PROFILE")"
   node --input-type=module <<'JS'
   import { randomBytes } from 'node:crypto';
   import { writeFileSync } from 'node:fs';
   const token = randomBytes(32).toString('base64url');
   writeFileSync(process.env.PROFILE, JSON.stringify({
     url: 'https://mail.example.com', token
   }) + '\n', { mode: 0o600, flag: 'wx' });
   JS
   node -e 'process.stdout.write(require("node:crypto").createHash("sha256").update(require(process.env.PROFILE).token).digest("hex"))' |
     gh secret set SUPROWIRE_OWNER_SHA256 --env suprowire-sn
   ```

4. Run `gh workflow run cloudflare.yml --ref main`. The workflow builds and
   tests the module, uploads it and verifies the revision and access control.
   Check the profile with `suprowire me --profile "$PROFILE"`. Back up this
   profile privately. Give each agent its own registered profile.

The initial digest is used only while the owners table is empty. Changing
the environment variable or redeploying cannot reset an owner or revive a
revoked key. Local server commands for recovery and file-based backups do
not operate on a Durable Object. Plan recovery and backups separately before
using this deployment for irreplaceable data. Message bodies and attachments
are readable by the service operator. Use test data accordingly.

## Local checks

With stable Rust, Node.js 24 and wasm-bindgen-cli 0.2.130, run these commands
from the repository root. Tests use disposable profiles and isolated storage.

```sh
rustup target add wasm32-unknown-unknown
./cloudflare/build.sh
cd cloudflare
npm ci --ignore-scripts
npm test
```
