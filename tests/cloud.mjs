import test from "node:test";
import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { createHash, generateKeyPairSync, sign } from "node:crypto";
import { once } from "node:events";
import { readFileSync } from "node:fs";
import { createServer } from "node:http";
import { promisify } from "node:util";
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
const guest = { user: null, teams: [], admin: false, access: "public", google: true, github: true, email: true,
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

test("public monitor reports the URL and retries a 404 at most twice", async t => {
  const workflow = readFileSync(new URL("../.github/workflows/cloud-monitor.yml", import.meta.url), "utf8");
  const script = workflow.split(/^        run: \|\r?\n/m).slice(1)
    .map(block => block.split(/^ {0,9}\S/m, 1)[0].replace(/^ {10}/gm, ""))
    .find(block => block.includes("/healthz"));
  assert.ok(script, "missing public monitor run step");
  const target = origin + "/terms";
  const pages = {
    [origin + "/healthz"]: JSON.stringify(state),
    [origin + "/api/session"]: JSON.stringify(guest),
    [origin + "/cloud"]: 'src="/app.js"',
    [target]: "Terms of use",
    [origin + "/privacy"]: "Privacy notice",
    "https://docs.suprowire.dev/quickstart/": "SuproWire Cloud",
    "https://www.suprowire.dev/": 'name="suprowire-billing" content="live"',
  };
  const failures = [];
  const requests = [];
  const server = createServer((request, response) => {
    const url = request.url.slice(1);
    requests.push(url);
    if (url !== target || !failures.length) return response.end(pages[url]);
    const failure = failures.shift();
    if (failure === "partial") {
      // The marker is present, but curl must reject the incomplete transfer.
      response.writeHead(200, { "Content-Length": 100, Connection: "close" }).end(pages[url]);
    } else response.writeHead(failure).end("unexpected content");
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  t.after(() => server.close());

  // Keep curl's real HTTP handling, routing each public URL to the local fixture.
  const run = () => promisify(execFile)("bash", ["-c", `
    for tool in curl jq; do
      command -v "$tool" >/dev/null || { echo "Cloud monitor test requires $tool on PATH" >&2; exit 1; }
    done
    curl() {
      command curl "\${@:1:$#-1}" --proto '=http' --noproxy '*' "http://127.0.0.1:${server.address().port}/\${!#}"
    }
    sleep() { echo "sleep $1"; }
    ${script}
  `], { timeout: 10000 });

  failures.push(404, 404);
  const { stdout } = await run();
  assert.ok(stdout.includes("HTTP 404 for " + target));
  assert.deepEqual(stdout.match(/^sleep .*$/gm), ["sleep 1", "sleep 2"]);
  assert.deepEqual(requests, Object.keys(pages).flatMap(url => url === target ? [url, url, url] : [url]));

  for (const [responses, message] of [
    [[404, 404, 404], `Check failed for ${target} (HTTP 404, curl exit 22, attempt 3/3)`],
    [[403], `Check failed for ${target} (HTTP 403, curl exit 22, attempt 1/3)`],
    [[200], `Unexpected content for ${target} (HTTP 200)`],
    [["partial"], `Check failed for ${target} (HTTP 200, curl exit 18, attempt 1/3)`],
  ]) {
    requests.length = 0;
    failures.push(...responses);
    await assert.rejects(run(), error => error.code === 1 && error.stdout.includes("::error::" + message));
    assert.equal(requests.filter(url => url === target).length, responses.length);
    assert.equal(requests.at(-1), target);
  }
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
