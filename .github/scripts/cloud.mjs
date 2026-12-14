// Read-only public checks. No credentials or private checkout on the Pages runner.
import { createHash, createPublicKey, verify } from "node:crypto";
import { readFileSync } from "node:fs";
import { setTimeout as sleep } from "node:timers/promises";

const origin = "https://cloud.suprowire.dev";
export const pricing = "trial-v1";
const pin = readFileSync(new URL("./cloud.pub", import.meta.url), "utf8").trim();
const commit = /^[a-f0-9]{40}$/;
const version = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/;

function requireCheck(ok, message) {
  if (!ok) throw new Error(message);
}

export function authenticate(proof, key = pin) {
  const { payload, signature } = proof ?? {};
  requireCheck(typeof payload === "string" && payload.length < 4096 && typeof signature === "string" &&
    /^[A-Za-z0-9_-]{86}$/.test(signature) && verify(null, Buffer.from(payload),
      createPublicKey({ format: "jwk", key: { kty: "OKP", crv: "Ed25519", x: key } }),
      Buffer.from(signature, "base64url")), "Invalid Cloud deployment signature");
  const metadata = JSON.parse(payload);
  requireCheck(metadata.service === "suprowire-cloud-v1" &&
    typeof metadata.core === "string" && commit.test(metadata.core) &&
    typeof metadata.revision === "string" && commit.test(metadata.revision) &&
    typeof metadata.version === "string" && version.test(metadata.version), "Invalid Cloud release");
  return metadata;
}

async function check(publicCore, request, key) {
  const signal = AbortSignal.timeout(15000);
  async function get(path, status = 200) {
    const response = await request(origin + path, { redirect: "manual", credentials: "omit", cache: "no-store", signal });
    requireCheck(response.status === status, path + " returned HTTP " + response.status);
    return response;
  }
  async function json(path) {
    const response = await get(path);
    requireCheck(response.headers.get("cache-control")?.split(/,\s*/).includes("no-store"), path + " permits caching");
    return response.json();
  }

  const proof = authenticate(await json("/.well-known/suprowire-cloud.json"), key);
  // A separate Cloud rollout may still use the preceding published client.
  publicCore(proof.core, proof.version);
  const state = await json("/healthz");
  requireCheck(state.service === "suprowire-cloud" && state.ok === true && state.access === "public" &&
    state.billing === "stripe-live" && state.checkoutReady === true && state.revision === proof.revision &&
    state.version === proof.version, "Unexpected Cloud version or billing configuration");
  requireCheck(state.pricing === pricing, "Cloud is not ready for the trial and monthly/annual pricing");
  const guest = await json("/api/session");
  const expected = { user: null, admin: false, access: "public", google: true, github: true, email: true,
    freeOnly: true, simulatedBilling: false, billingProvider: undefined, local: false, previewEmail: false,
    siteOrigin: "https://www.suprowire.dev", docsBase: "https://docs.suprowire.dev/" };
  requireCheck(Object.entries(expected).every(([name, value]) => guest[name] === value) &&
    Array.isArray(guest.teams) && guest.teams.length === 0, "Invalid Cloud guest session");
  const admin = await get("/admin", 303);
  requireCheck(admin.headers.get("location") === origin + "/cloud?lang=cs&return=admin", "Unexpected admin redirect");
  for (const [status, paths] of [[401, ["/api/admin/users", "/api/admin/budgets"]],
    [403, ["/admin.js", "/admin.css"]], [404, ["/admin.html", "/cloud.html"]]]) {
    for (const path of paths) await (await get(path, status)).body?.cancel();
  }

  // Never obtain fetch paths from remote input, even signed input.
  for (const path of ["/cloud", "/app.js", "/view.js", "/style.css", "/privacy", "/privacy/cs", "/privacy/de",
    "/terms", "/terms/cs", "/terms/de"]) {
    const response = await get(path);
    const type = response.headers.get("content-type")?.split(";")[0];
    const types = path.endsWith(".js") ? ["application/javascript", "text/javascript"] :
      path.endsWith(".css") ? ["text/css"] : ["text/html"];
    const digest = createHash("sha256").update(Buffer.from(await response.arrayBuffer())).digest("hex");
    requireCheck(types.includes(type) && proof.files?.[path] === digest, path + " differs from the signed deployment");
  }
}

export async function checkCloud(publicCore, request = fetch, wait = sleep, key = pin) {
  for (let attempt = 1; ; attempt++) {
    try {
      await check(publicCore, request, key);
      return;
    } catch (error) {
      if (attempt === 12) throw error;
      await wait(5000);
    }
  }
}
