import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readdirSync, readFileSync } from "node:fs";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { verify } from "../verify.mjs";

const dist = new URL("../dist/", import.meta.url);
const read = file => readFileSync(new URL(file, dist));
const version = read("upgrade/index.html").toString().match(/SuproWire (\d+\.\d+\.\d+) \| SuproWire Docs<\/title>/)[1];
const noWait = () => {};

test("the workflow can check a staged build without network access", () => {
  const script = fileURLToPath(new URL("../verify.mjs", import.meta.url));
  const result = spawnSync(process.execPath, ["--permission", "--allow-fs-read=*", script, version, "--staged"],
    { timeout: 5000, encoding: "utf8" });
  assert.equal(result.status, 0, result.stderr);
  assert.ok(result.stdout.includes("Verified staged documentation and search for " + version));
});

function fixture(override) {
  const seen = new Set();
  async function request(url, options) {
    const { origin, pathname, search } = new URL(url);
    assert.equal(origin, "https://docs.suprowire.dev");
    assert.equal(search, "");
    assert.equal(options.method ?? "GET", "GET");
    assert.equal(options.credentials, "omit");
    assert.equal(options.redirect, "manual");
    assert.equal(options.cache, "no-store");
    assert.equal(options.headers, undefined);
    assert.ok(options.signal instanceof AbortSignal);
    seen.add(pathname);
    const html = pathname.endsWith("/");
    const bytes = read(pathname.slice(1) + (html ? "index.html" : ""));
    const type = html ? "text/html; charset=utf-8" : pathname.endsWith(".js") ? "application/javascript" : "application/octet-stream";
    const headers = { "content-type": type };
    return override?.(pathname, bytes, headers) ?? new Response(bytes, { headers });
  }
  return { request, seen };
}

test("verification reads the production language pages and the staged Pagefind assets", async () => {
  const { request, seen } = fixture();
  await verify(version, request, noWait);
  for (const prefix of ["/", "/cs/", "/de/"]) {
    assert.ok(seen.has(prefix));
    assert.ok(seen.has(prefix + "upgrade/"));
    assert.ok(seen.has(prefix + "quickstart/"));
  }
  for (const file of ["pagefind.js", "pagefind-worker.js", "pagefind-entry.json"])
    assert.ok(seen.has("/pagefind/" + file));
  const { languages } = JSON.parse(read("pagefind/pagefind-entry.json"));
  for (const { hash, wasm } of Object.values(languages)) {
    assert.ok(seen.has("/pagefind/pagefind." + hash + ".pf_meta"));
    assert.ok(seen.has("/pagefind/wasm." + (wasm ?? "unknown") + ".pagefind"));
  }
  for (const file of readdirSync(new URL("pagefind/index/", dist)))
    assert.ok(seen.has("/pagefind/index/" + file));
});

test("a missing, malformed or different release fails before any network request", async () => {
  const { request, seen } = fixture();
  for (const bad of [undefined, "v" + version, version + "-rc.1", "1.02.3", "../index.html"])
    await assert.rejects(verify(bad, request, noWait), /Expected a release version/);
  const other = version.replace(/\d+$/, patch => String(Number(patch) + 1));
  await assert.rejects(verify(other, request, noWait), /Staged \/upgrade\/ must show/);
  assert.equal(seen.size, 0);
});

test("a stale locale, failed fetch and redirect are retried until one complete pass matches", async () => {
  let attempts = 0;
  const waits = [];
  const { request } = fixture((path, bytes, headers) => {
    if (path === "/") attempts++;
    if (attempts === 1 && path === "/de/upgrade/") return new Response(bytes.toString() + " ", { headers });
    if (attempts === 2) throw new Error("private diagnostic");
    if (attempts === 3) return Response.redirect("https://elsewhere.invalid/");
  });
  await verify(version, request, ms => waits.push(ms));
  assert.equal(attempts, 4);
  assert.deepEqual(waits, [5000, 5000, 5000]);
});

test("persistent mismatches fail after bounded retries without exposing returned data", async () => {
  for (const [prefix, failure, expected] of [
    ["/cs/upgrade/", () => new Response("sensitive body", { status: 503 }), /HTTP 503/],
    ["/upgrade/", bytes => new Response(bytes, { headers: { "content-type": "text/plain" } }), /differs/],
    ["/pagefind/index/cs_", bytes => new Response(bytes.subarray(1)), /differs/],
    ["/", () => { throw new Error("sensitive detail"); }, /request failed/],
  ]) {
    let attempts = 0;
    const { request } = fixture((path, bytes) => {
      if (path.startsWith(prefix)) {
        attempts++;
        return failure(bytes);
      }
    });
    await assert.rejects(verify(version, request, noWait), error => {
      assert.match(error.message, expected);
      assert.ok(error.message.includes(prefix));
      assert.doesNotMatch(error.message, /sensitive/);
      return true;
    });
    assert.equal(attempts, 12);
  }
});
