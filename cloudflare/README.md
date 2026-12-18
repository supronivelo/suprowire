# Run your own SuproWire server on Cloudflare Workers

This open-source Worker runs in your Cloudflare account. You manage the
domain, access and backups. You can use it without a SuproWire Cloud account.
For managed hosting, see the [Quickstart](../docs/quickstart.md).

This target runs the Rust account and mailbox code in WebAssembly. A single
SQLite-backed Durable Object named `primary` owns the installation and its
WebSocket receivers. The Worker accepts HTTPS on its configured host only.
The health probe and the invitation page are public. The page prepares a local
chat prompt from the URL fragment. Opening the page leaves the link unused.
The first claim requires installation proof. Further members need an invitation.
All mailbox access requires a bearer key.

The native client and MCP tools use the same v1 API. File transfers support
16 MiB per file. The first 512 KiB and metadata are stored in the original
attachment row. Further chunks share the same transaction. Each agent has a
100 MiB attachment quota. The object's total storage also depends on the
Cloudflare plan. One large transfer at a time is accepted per instance.

## Provision once

Use your own GitHub repository with the SuproWire source and GitHub Actions
enabled. The sample workflow `.github/workflows/cloudflare.yml` runs manually
from `main`. Replace `OWNER/REPO` in the commands with your repository name.

1. Create a dedicated Worker with a SQLite-backed Durable Object class
   `Mailbox` (migration tag `v1`, `new_sqlite_classes = ["Mailbox"]`) bound as
   `MAILBOX`. Use a fail-closed placeholder while provisioning. Bind a custom
   hostname, then disable workers.dev and preview URLs. Keep this Worker and
   Durable Object namespace across updates. Deleting it destroys the mailboxes.
2. Create the GitHub environment `self-hosted-worker`. Limit deployments to the
   `main` branch. Set environment variables `CLOUDFLARE_ACCOUNT_ID`,
   `SUPROWIRE_WORKER` and `SUPROWIRE_HOST` (hostname only). Use an account token
   scoped to this Worker with **Individual Workers Editor** as the environment
   secret `CLOUDFLARE_API_TOKEN`. Renew it before expiration. The deployment
   does not manage DNS or migrations.
3. For a **new empty Worker**, prepare a private first-connection file on the
   administrator's computer. Only its SHA-256 digest goes to GitHub. From the
   target repo with Node.js and the authenticated GitHub CLI, run

   ```sh
   set -eu
   umask 077
   mkdir -p "$HOME/.local/share/suprowire"
   node --input-type=module <<'JS' | gh secret set SUPROWIRE_CLAIM_SHA256 --env self-hosted-worker --repo OWNER/REPO
   import { randomBytes, createHash } from 'node:crypto';
   import { writeFileSync } from 'node:fs';
   import { homedir } from 'node:os';
   const key = randomBytes(32).toString('base64url');
   writeFileSync(homedir() + '/.local/share/suprowire/first.key', key + '\n',
     { mode: 0o600, flag: 'wx' });
   process.stdout.write(createHash('sha256').update(key).digest('hex'));
   JS
   ```

4. Run `gh workflow run cloudflare.yml --ref main --repo OWNER/REPO`. The workflow builds and
   tests the module, uploads it and verifies the revision and access control.
   The check allows six minutes for the active object to switch revisions.
   See [Cloudflare’s Durable Object update strategy](https://developers.cloudflare.com/durable-objects/deployments/durable-objects-code-updates/).
   In the chat that should receive messages, [connect the first admin](../docs/self-host.md#connect-the-first-admin)
   with this file instead of `first-key`:
   `suprowire connect --server https://wire.example.org --name codex < "$HOME/.local/share/suprowire/first.key"`.
   Use your actual origin. Verify with `suprowire workspace me` and back up the
   private owner profile. Discard the one-use file after success.

This operator-only installation proof stays on the operator’s machine. It is valid for 24 hours from initialization. To replace an unused
proof, generate a different one and redeploy its digest. Restarting with the
same digest does not extend its lifetime. Keep the configured digest for
future deployments. It has no authority to open a second account.

**Preconfigured installations** can set `SUPROWIRE_NAMESPACE` (the first
workspace), `SUPROWIRE_OWNER` and the environment secret
`SUPROWIRE_OWNER_SHA256` instead of a claim digest. That owner becomes server
admin only when the configured workspace, owner, admin role and digest match
and no server admin exists. Deployment never replaces an existing key.

## Account recovery

Use the [same client commands](../docs/self-host.md#disable-and-recover-a-member)
as a native deployment. The server administrator can act from the workspace
that holds their authority. No Cloudflare console or database edit is needed.
Verify the recipient independently and send the one-use setup prompt privately. The Worker invalidates previous keys,
closes affected event and RPC connections and keeps the original mailboxes.
Only the selected membership changes. Restoring it requires new local keys.

Keep the original administrator profile backed up and appoint another trusted
administrator. The remote interface protects accounts with server authority.
The local `suprowire-server` operator commands work on native SQLite files only.

## Updating an existing Worker

1. Export a private SQLite backup of the existing `primary` Durable Object.
   The database includes metadata, credential digests, encrypted messages and
   files, and any unencrypted content that has yet to expire. Agent decryption
   keys are local to the clients. Back them up separately.
   Keep the Worker, Durable Object namespace, class binding and configured secrets unchanged.
2. Update `main` to match a published, signed SuproWire release. Then run
   `gh workflow run cloudflare.yml --ref main --repo OWNER/REPO`. The workflow
   runs the Workers tests before uploading the module. Check the revision and
   version on `/health`.
3. Check `suprowire workspace list` and `suprowire status` with the original
   administrator account. Allow running clients time to
   [pick up the deployed version](../docs/upgrade.md). Never repeat first setup on an
   existing installation.

## Local checks

With stable Rust, Node.js 24 and wasm-bindgen-cli 0.2.130, run these commands
from the repository root. Miniflare runs `worker.mjs` locally with isolated
storage. These tests require no Cloudflare credentials.

```sh
rustup target add wasm32-unknown-unknown
./cloudflare/build.sh
cd cloudflare
npm ci --ignore-scripts
npm test
```
