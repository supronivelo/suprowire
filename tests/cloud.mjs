import test from "node:test";
import assert from "node:assert/strict";
import { createHash, generateKeyPairSync, sign } from "node:crypto";
import { authenticate, checkCloud } from "../.github/scripts/cloud.mjs";

const { publicKey, privateKey } = generateKeyPairSync("ed25519");
const pin = publicKey.export({format: "jwk"}).x;
const revision = "a".repeat(40);
const core = "b".repeat(40);
const version = "1.2.3";
const origin = "https://cloud.suprowire.dev";
const resources = ["/cloud", "/app.js", "/view.js", "/style.css", "/privacy", "/privacy/cs", "/privacy/de",
  "/terms", "/terms/cs", "/terms/de"];
const files = Object.fromEntries(resources.map(path => [path, createHash("sha256").update(path).digest("hex")]));
const state = { ok: true, service: "suprowire-cloud", revision, version, access: "public", billing: "stripe-live", checkoutReady: true, pricing: "trial-v1" };
const guest = { user: null, teams: [], admin: false, access: "public", google: true, github: true, email: true, freeOnly: true,
  simulatedBilling: false, local: false, previewEmail: false, siteOrigin: "https://www.suprowire.dev", docsBase: "https://docs.suprowire.dev/" };
function proof(fields = {}) {
  const payload = JSON.stringify({ service: "suprowire-cloud-v1", core, revision, version, files, ...fields });
  return { payload, signature: sign(null, Buffer.from(payload), privateKey).toString("base64url") };
}
const json = value => Response.json(value, { headers: { "cache-control": "no-store" } });
const trusted = (sha, tag) => { assert.equal(sha, core); assert.equal(tag, version); };
function fixture(overrides = {}) {
  return async (url, options) => {
    const { origin: host, pathname } = new URL(url);
    assert.equal(host, origin);
    assert.equal(options.credentials, "omit");
    assert.equal(options.redirect, "manual");
    assert.equal(options.cache, "no-store");
    if (overrides[pathname]) return overrides[pathname]();
    if (pathname === "/.well-known/suprowire-cloud.json") return json(proof());
    if (pathname === "/healthz") return json(state);
    if (pathname === "/api/session") return json(guest);
    if (pathname === "/admin") return Response.redirect(origin + "/cloud?lang=cs&return=admin", 303);
    if (pathname.startsWith("/api/admin/")) return new Response(null, {status: 401});
    if (["/admin.js", "/admin.css"].includes(pathname)) return new Response(null, {status: 403});
    if (pathname.endsWith(".html")) return new Response(null, {status: 404});
    assert.ok(resources.includes(pathname));
    return new Response(pathname, {headers: {"content-type": pathname.endsWith(".js") ? "application/javascript" :
      pathname.endsWith(".css") ? "text/css" : "text/html; charset=utf-8"}});
  };
}

test("only the pinned key can certify a revision and a stable public commit", () => {
  assert.equal(authenticate(proof(), pin).core, core);
  assert.throws(() => authenticate(proof()), /signature/);
  assert.throws(() => authenticate({ ...proof(), payload: "{}" }, pin), /signature/);
  for (const patch of [{version:"1.2.3-rc"}, {core:"main"}, {revision:42}, {service:"other"}])
    assert.throws(() => authenticate(proof(patch), pin), /release/);
});

test("accept a signed deployment and retry during an update", async () => {
  let tries = 0;
  const delays = [];
  await checkCloud(trusted, fixture({"/healthz": () => json(++tries === 1 ? {...state, revision:core} : state)}),
    ms => delays.push(ms), pin);
  assert.deepEqual(delays, [5000]);
});

test("reject stale content, billing changes, authentication drift and exposed admin resources", async () => {
  for (const overrides of [
    {"/healthz": () => json({...state, version:"1.2.2"})},
    {"/healthz": () => json({...state, checkoutReady:false})},
    {"/healthz": () => json({...state, pricing:undefined})},
    {"/healthz": () => json({...state, pricing:"legacy"})},
    {"/api/session": () => json({...guest, google:false})},
    {"/api/session": () => json({...guest, teams:[{}]})},
    {"/api/admin/users": () => json({})},
    {"/admin.css": () => new Response("admin")},
    {"/.well-known/suprowire-cloud.json": () => json(proof({core:revision}))},
    ...resources.map(path => ({[path]: () => new Response("changed", {headers:{"content-type":"text/html"}})})),
  ]) {
    let count = 0;
    await assert.rejects(checkCloud(trusted, fixture(overrides), () => count++, pin));
    assert.equal(count, 11);
  }
});
