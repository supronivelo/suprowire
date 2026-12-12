// Update a pre-provisioned Worker. No zone, domain or account-wide API access.
import { readFile } from "node:fs/promises";
import { setTimeout as sleep } from "node:timers/promises";

function setting(name, pattern) {
  const value = process.env[name];
  if (!value || !pattern.test(value)) throw new Error("Missing or invalid " + name);
  return value;
}

const account = setting("CLOUDFLARE_ACCOUNT_ID", /^[0-9a-f]{32}$/);
const token = setting("CLOUDFLARE_API_TOKEN", /^[\w.-]+$/);
const worker = setting("SUPROWIRE_WORKER", /^[a-z0-9-]+$/);
const host = setting("SUPROWIRE_HOST", /^[a-z0-9-]+(?:\.[a-z0-9-]+)+$/);
const name = /^[a-z][a-z0-9_-]{0,31}$/;
const version = setting("GITHUB_SHA", /^[0-9a-f]{40}$/);
const metadata = {
  main_module: "worker.mjs",
  compatibility_date: "2026-09-01",
  observability: { enabled: false },
  bindings: [
    { type: "durable_object_namespace", name: "MAILBOX", class_name: "Mailbox" },
    { type: "plain_text", name: "HOST", text: host },
    { type: "plain_text", name: "REVISION", text: version },
    ...(process.env.SUPROWIRE_CLAIM_SHA256 ? [
      { type: "secret_text", name: "CLAIM_SHA256", text: setting("SUPROWIRE_CLAIM_SHA256", /^[0-9a-f]{64}$/) },
    ] : [
      { type: "plain_text", name: "NAMESPACE", text: setting("SUPROWIRE_NAMESPACE", name) },
      { type: "plain_text", name: "OWNER", text: setting("SUPROWIRE_OWNER", name) },
      { type: "secret_text", name: "OWNER_SHA256", text: setting("SUPROWIRE_OWNER_SHA256", /^[0-9a-f]{64}$/) },
    ]),
  ],
};

const form = new FormData();
form.set("metadata", new Blob([JSON.stringify(metadata)], { type: "application/json" }));
for (const path of ["worker.mjs", "http.mjs", "pkg/core.js", "pkg/core_bg.wasm"]) {
  const type = path.endsWith(".wasm") ? "application/wasm" : "application/javascript+module";
  form.set(path, new Blob([await readFile(new URL(path, import.meta.url))], { type }), path);
}

const api = "https://api.cloudflare.com/client/v4/accounts/" + account + "/workers/scripts/" + worker;
const response = await fetch(api, {
  method: "PUT", headers: { authorization: "Bearer " + token }, body: form, redirect: "error",
  signal: AbortSignal.timeout(60000),
});
const result = await response.json();
if (!response.ok || !result.success) {
  // Avoid echoing provider response bodies, bindings or request headers in public logs.
  const codes = result.errors?.map(e => Number(e.code)).join(", ");
  throw new Error("Worker upload failed (HTTP " + response.status + ", Cloudflare " + codes + ")");
}
console.log("Worker uploaded. Waiting for the new revision on the configured host.");
const origin = "https://" + host;
// An active Durable Object may keep the previous version for five minutes.
// Space probes out so they do not keep an otherwise idle object awake.
const deadline = Date.now() + 6 * 60_000;
while (Date.now() < deadline) {
  try {
    const health = await fetch(origin + "/health", { redirect: "error", signal: AbortSignal.timeout(6000) });
    const data = await health.json();
    if (health.ok && data.service === "suprowire" && data.status === "ok" && data.revision === version) {
      const probe = await fetch(origin + "/v1/me", {
        method: "POST", headers: { "content-type": "application/json" }, body: "{}",
        redirect: "error", signal: AbortSignal.timeout(6000),
      });
      const rpc = await fetch(origin + "/v1/rpc", {
        redirect: "error", signal: AbortSignal.timeout(6000),
      });
      if (probe.status === 401 && (await probe.json()).error?.code === "unauthorized" &&
          rpc.status === 401 && (await rpc.json()).error?.code === "unauthorized") {
        console.log("Verified revision " + version + " and anonymous access rejection.");
        process.exit(0);
      }
    }
  } catch { /* Wait for propagation. */ }
  await sleep(15_000);
}
throw new Error("The new revision did not pass its HTTPS checks.");
