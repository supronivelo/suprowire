import assert from "node:assert/strict";
import { readdir } from "node:fs/promises";
import test from "node:test";
import edge from "./edge.mjs";

const site = "https://www.suprowire.dev";
const pages = "https://supronivelo.github.io/suprowire";

test("one permanent redirect keeps the path and query on the canonical host", async () => {
  for (const base of ["https://suprowire.dev", "http://suprowire.dev", "http://www.suprowire.dev"]) {
    for (const path of ["/", "/?lang=cs", "/assets/suprowire.svg?a=1&b=2", "//example.org/"]) {
      const response = await edge.fetch(new Request(base + path));
      assert.equal(response.status, 301);
      assert.equal(response.headers.get("location"), site + path);
    }
  }
});

test("only staged files are requested, without visitor headers or query parameters", async t => {
  const upstream = t.mock.method(globalThis, "fetch", async () => new Response("ok"));
  const assets = await readdir(new URL("./assets/", import.meta.url), { recursive: true });
  const files = assets.filter(name => name.includes(".")).map(name => "/assets/" + name);
  for (const path of ["/", "/site.js", "/site.css", ...files]) {
    const request = new Request(site + path + "?lang=cs", { headers: { Cookie: "local=1" } });
    const response = await edge.fetch(request);
    assert.equal(await response.text(), "ok");
    const [url, options] = upstream.mock.calls.at(-1).arguments;
    assert.equal(url, pages + path);
    assert.equal(options.headers, undefined);
    assert.equal(options.redirect, "manual");
  }
  upstream.mock.resetCalls();
  assert.equal((await edge.fetch(new Request(site + "/edge.mjs"))).status, 404);
  assert.equal((await edge.fetch(new Request(site, { method: "POST" }))).status, 405);
  assert.equal((await edge.fetch(new Request("https://sn.suprowire.dev/"))).status, 404);
  assert.equal(upstream.mock.callCount(), 0);
});

test("a misconfigured Pages redirect cannot loop back to the public site", async t => {
  t.mock.method(globalThis, "fetch", async () => Response.redirect(site, 301));
  const response = await edge.fetch(new Request(site));
  assert.equal(response.status, 503);
  assert.equal(response.headers.get("location"), null);
});
