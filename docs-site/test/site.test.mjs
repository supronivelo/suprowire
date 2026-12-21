import assert from "node:assert/strict";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join, relative, sep } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { parse } from "parse5";
import { retired } from "../navigation.mjs";

const root = fileURLToPath(new URL("../", import.meta.url));
const origin = "https://docs.suprowire.dev";
const locales = { en: "", cs: "cs/", de: "de/" };
const sections = ["", "quickstart", "concepts", "self-host", "security", "protocol", "upgrade"];
const internal =
  /cloud-local(?:\.md|\.html|\.sh|\/|$)|hosted\/providers\b|SuproWire Cloud na jednom počítači|Local sign-in and subscription providers|CLOUD_ADMIN_USER_IDS|\.wrangler\/mobile-key/i;

function inspect(source, notFound) {
  const page = { ids: new Set(), links: [], languages: [], heading: false, indexed: false };
  function visit(node) {
    if (node.tagName) {
      const tag = node.tagName;
      const attrs = Object.fromEntries(node.attrs.map(a => [a.name, a.value]));
      if (attrs.id) page.ids.add(attrs.id);
      if (tag === "html") page.lang = attrs.lang;
      if (tag === "h1") page.heading = true;
      if ("data-pagefind-body" in attrs) page.indexed = true;
      // The generated error page has no corresponding translated document.
      const errorMetadata = notFound && tag === "link" && ["canonical", "alternate"].includes(attrs.rel);
      if (attrs.href && !errorMetadata) page.links.push(attrs.href);
      if (attrs.src) page.links.push(attrs.src);
      if (attrs.poster) page.links.push(attrs.poster);
      if (attrs.srcset && !attrs.srcset.includes("data:")) {
        for (const candidate of attrs.srcset.split(",")) page.links.push(candidate.trim().split(/\s+/)[0]);
      }
      if (!notFound && tag === "option" && attrs.value?.startsWith("/")) {
        page.links.push(attrs.value);
        page.languages.push(attrs.value);
      }
    }
    for (const child of node.childNodes ?? []) visit(child);
  }
  visit(parse(source));
  return page;
}

for (const [out, base] of [
  ["dist", "/"],
  ["preview", "/docs/"],
]) {
  const dir = join(root, out);
  if (out === "preview" && !existsSync(dir)) continue;
  test(`${out} serves all locales, working links, local assets and Pagefind under ${base}`, () => {
    assert.ok(existsSync(dir), "Run the docs build before the site test");
    const files = new Set();
    const pages = new Map();
    for (const entry of readdirSync(dir, { recursive: true, withFileTypes: true })) {
      if (!entry.isFile()) continue;
      const file = join(entry.parentPath, entry.name);
      const path = base + relative(dir, file).split(sep).join("/");
      assert.ok(
        !internal.test(path) && !/\/(?:\.dev\.vars|\.env|\.wrangler)\b/.test(path),
        `Private path in ${out}`
      );
      files.add(path);
      if (!path.endsWith(".html")) continue;
      const route = path.replace(/\/index\.html$/, "/");
      const source = readFileSync(file, "utf8");
      assert.ok(!internal.test(source), `Private preview content in ${route}`);
      pages.set(route, inspect(source, route.endsWith("/404.html")));
    }

    for (const [lang, prefix] of Object.entries(locales)) {
      const guide = readFileSync(join(dir, prefix, "quickstart/index.html"), "utf8");
      assert.match(guide, /2 USD.*18 USD/, `Cloud billing intervals in ${lang}`);
      assert.match(guide, /50[ ,.]000/, `Trial messages in ${lang}`);
      assert.match(guide, /5 GB/, `Trial storage in ${lang}`);
      assert.match(guide, /<td>256 MB<\/td>\s*<td>256 MB<\/td>/, `Trial and Team file limits in ${lang}`);
      assert.doesNotMatch(guide, /5 USD|25 MiB/, `Outdated Cloud limits in ${lang}`);
      assert.match(guide, /14/, `Read-only period in ${lang}`);
      assert.doesNotMatch(guide, /namespace/i, `Retired vocabulary in ${lang}`);
      for (const section of sections) {
        const route = base + prefix + (section && section + "/");
        const page = pages.get(route);
        assert.ok(page, `Missing ${route}`);
        assert.equal(page.lang, lang, route);
        const alternatives = Object.values(locales).map(locale => base + locale + (section && section + "/"));
        assert.deepEqual(new Set(page.languages), new Set(alternatives), `Language switch on ${route}`);
        assert.ok(page.heading && page.indexed, `Missing title or search content on ${route}`);
      }
    }

    const broken = new Set();
    for (const [route, page] of pages) {
      for (const ref of page.links) {
        const url = new URL(ref, origin + route);
        if (url.origin !== origin) continue;
        // The local preview shares its origin with the website linked in the footer.
        if (out === "preview" && ref === (page.lang === "en" ? "/" : "/" + page.lang)) continue;
        const path = decodeURIComponent(url.pathname).replace(/\/index\.html$/, "/");
        const target = pages.get(path) ?? pages.get(path + "/");
        if (!target && !files.has(path)) broken.add(`${route} → ${ref}`);
        if (target && url.hash && !target.ids.has(decodeURIComponent(url.hash.slice(1)))) {
          broken.add(`${route} → ${ref} (missing anchor)`);
        }
      }
    }
    assert.deepEqual([...broken], [], "Broken documentation links or assets");
    assert.ok(files.has(base + "pagefind/pagefind.js"), "Missing Pagefind search runtime");
    const index = JSON.parse(readFileSync(join(dir, "pagefind/pagefind-entry.json"), "utf8"));
    for (const lang of Object.keys(locales)) {
      assert.equal(index.languages[lang]?.page_count, sections.length, `Searchable ${lang} pages`);
    }
  });
}

test("retired pages redirect to published guides in every language", () => {
  const lines = readFileSync(join(root, "dist/_redirects"), "utf8").trim().split("\n");
  const rules = new Map(lines.map(line => {
    const [from, to, status] = line.split(" ");
    assert.equal(status, "301", line);
    return [from, to];
  }));
  assert.equal(rules.size, lines.length, "Duplicate redirect");
  assert.equal(rules.size, Object.keys(retired).length * Object.keys(locales).length * 2);
  assert.equal(rules.get("/cloud/"), "/quickstart/");
  assert.equal(rules.get("/cs/cloud"), "/cs/quickstart/");
  for (const [from, to] of rules) {
    assert.ok(!existsSync(join(root, "dist", from, "index.html")), `${from} is still published`);
    if (to.startsWith("/")) assert.ok(existsSync(join(root, "dist", to, "index.html")), `${from} → ${to}`);
  }
});

test("the public availability check reads only published documentation", () => {
  const workflow = readFileSync(join(root, "../.github/workflows/cloud-monitor.yml"), "utf8");
  const checks = [...workflow.matchAll(/check_url https:\/\/docs\.suprowire\.dev(\/\S*) grep -F '([^']+)'/g)];
  assert.ok(checks.length);
  for (const [, path, text] of checks)
    assert.ok(readFileSync(join(root, "dist", path, "index.html"), "utf8").includes(text), path);
});
