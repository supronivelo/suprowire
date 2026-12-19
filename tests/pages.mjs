import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import test from "node:test";
import { select, stagePage } from "../.github/scripts/pages.mjs";

const release = "a".repeat(40);
const head = "b".repeat(40);
const info = { tag: "v1.2.3", release, head, event: "workflow_run", trigger: release };

test("automatic builds use the release commit even if main has advanced", () => {
  assert.equal(select(info), release);
  assert.equal(select({ ...info, event: "workflow_dispatch", trigger: "" }), head);
  assert.equal(select({ ...info, trigger: "c".repeat(40) }), null);
});

test("reject malformed refs, non-stable versions and unrelated event types", () => {
  for (const item of [
    { trigger: "" }, { release: "HEAD" }, { head: "main" }, { event: "push" },
    { tag: "v1.2.3-beta" }, { tag: "v01.2.3" }, { tag: "v1.2.3\nextra" },
  ]) assert.throws(() => select({ ...info, ...item }));
});

const billing = '<meta name="suprowire-billing" content="live">';
const live = billing + '<meta name="suprowire-pricing" content="trial-v1">';
const badge = '<a class="release" href="https://github.com/supronivelo/suprowire/releases/tag/v1.0.0">\n' +
  '  Open source <span>·</span> v1.0.0 <svg></svg></a>';
test("only the production badge and its destination follow the verified version", () => {
  assert.equal(stagePage(live + badge + " v1.0.0", "1.2.3"), live + badge.replaceAll("1.0.0", "1.2.3") + " v1.0.0");
  for (const html of [live, badge, live + badge + badge, live + badge.replace("github.com", "example.org")])
    assert.throws(() => stagePage(html, "1.2.3"));
  assert.throws(() => stagePage(live + badge, "1.2.3-rc"));
  assert.throws(() => stagePage(billing + badge, "1.2.3"), /pricing/);
  assert.throws(() => stagePage(live.replace("trial-v1", "legacy") + badge, "1.2.3"), /pricing/);
});

test("only the trusted successful Release or a confirmed manual dispatch can publish both Pages projects", () => {
  const workflow = readFileSync(new URL("../.github/workflows/website.yml", import.meta.url), "utf8");
  for (const guard of [
    "workflows: [Release]", "types: [completed]", "github.ref == 'refs/heads/main'",
    "github.run_attempt == '1'", "group: suprowire-website", "queue: max",
    "inputs.approve_publication == true", "workflow_run.conclusion == 'success'",
    "workflow_run.head_repository.full_name == github.repository", "workflow_run.path == '.github/workflows/release.yml'",
    "persist-credentials: false", "fetch-depth: 0",
  ]) assert.ok(workflow.includes(guard), guard);
  assert.doesNotMatch(workflow, /deploy-public-live|cloud-production\.yml|actions: write|cancel-in-progress: true/);
  const order = ["pages.mjs prepare", "npm test", "--staged", "pages.mjs check", "--project-name=suprowire-docs ",
    'node docs-site/verify.mjs "$VERSION"\n', "--project-name=suprowire ", "web/verify.sh", "pages.mjs check"];
  let position = -1;
  for (const item of order) {
    position = workflow.indexOf(item, position + 1);
    assert.ok(position >= 0, item);
  }
});

// Cloudflare hides email addresses in served HTML, so a page with one never
// matches the staged bytes and publication stops at verification.
test("published pages contain no email addresses", () => {
  const files = ["web/index.html", "web/setup.html", "web/404.html", "web/footer.html"];
  const add = (dir, pattern) => {
    for (const entry of readdirSync(dir, { recursive: true }))
      if (pattern.test(entry)) files.push(dir + "/" + entry);
  };
  add("docs", /^[a-z][a-z.-]*\.md$/);
  add("docs-site/translations", /\.md$/);
  add("web/locales", /\.json$/);
  for (const file of files) {
    const text = readFileSync(new URL("../" + file, import.meta.url), "utf8");
    assert.doesNotMatch(text, /[\w.+-]+@[\w-]+(\.[\w-]+)+/, file);
  }
});
