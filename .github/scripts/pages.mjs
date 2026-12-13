// The trusted workflow runs on main. Only a signed release reachable from
// that checkout may supply source files for an automatic Pages deployment.
import { execFileSync } from "node:child_process";
import { appendFileSync, copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { verifyRelease } from "../../cloudflare/production/release.mjs";

const repo = "supronivelo/suprowire";
const stable = /^v(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/;
const commit = /^[0-9a-f]{40}$/;
const git = (...args) => execFileSync("git", args, { encoding: "utf8" }).trim();
const read = path => readFileSync(path, "utf8");
const github = (path, field) => execFileSync("gh", ["api", "repos/" + repo + "/" + path, "--jq", field],
  { encoding: "utf8", timeout: 30000 }).trim();

function onMain(sha) {
  if (!commit.test(sha)) throw new Error("Expected a complete commit ID");
  git("merge-base", "--is-ancestor", sha, "HEAD");
  return sha;
}

export function select({ tag, release, head, event, trigger }) {
  if (!stable.test(tag) || !commit.test(release) || !commit.test(head)) throw new Error("Invalid release metadata");
  if (event === "workflow_dispatch") return head;
  if (event !== "workflow_run" || !commit.test(trigger)) throw new Error("Invalid release trigger");
  // A re-run of an older Release must never roll either site back.
  return trigger === release ? release : null;
}

function latest() {
  const tag = github("releases/latest", ".tag_name");
  if (!stable.test(tag)) throw new Error("Expected a stable version tag");
  const release = onMain(git("rev-parse", "--verify", "refs/tags/" + tag + "^{commit}"));
  if (github("commits/" + tag, ".sha") !== release) throw new Error("Release tag moved");
  return { tag, release };
}

function prepare() {
  const info = latest();
  const head = git("rev-parse", "HEAD");
  if (head !== process.env.GITHUB_SHA) throw new Error("Unexpected checkout");
  const source = select({ ...info, head, event: process.env.GITHUB_EVENT_NAME, trigger: process.env.RELEASE_SHA });
  if (!source) {
    console.log("The completed run is no longer the latest release. Skipping publication.");
    return;
  }
  const version = info.tag.slice(1);
  const required = JSON.parse(git("show", source + ":cloudflare/production/wrangler.json")).vars.CLOUD_CLIENT_VERSION;
  if (required !== version) throw new Error("The site source and latest published client must have the same version");
  verifyRelease(version, read("src/bin/suprowire/release.pub").trim());
  appendFileSync(process.env.GITHUB_OUTPUT, `source=${source}\nversion=${version}\nrelease=${info.release}\n`);
  console.log("Verified signed client", info.tag, "for Pages source", source);
}

export function stagePage(html, version) {
  if (!stable.test("v" + version) || !html.includes('<meta name="suprowire-billing" content="live">'))
    throw new Error("Expected live billing and a stable version");
  const badges = [...html.matchAll(/<a class="release" [^>]+>[\s\S]*?<\/a>/g)];
  if (badges.length !== 1) throw new Error("Expected one release badge");
  const badge = badges[0][0].replaceAll(/v\d+\.\d+\.\d+/g, "v" + version);
  const link = `https://github.com/${repo}/releases/tag/v${version}`;
  if (!badge.startsWith(`<a class="release" href="${link}">`) || !badge.includes(` v${version} `))
    throw new Error("Invalid release link or version");
  return html.replace(badges[0][0], () => badge);
}

async function checkCloud() {
  const response = await fetch("https://cloud.suprowire.dev/healthz", {
    redirect: "error", cache: "no-store", credentials: "omit", signal: AbortSignal.timeout(10000),
  });
  if (response.status !== 200) throw new Error("Cannot identify the deployed Cloud revision");
  const revision = onMain((await response.json()).revision);
  // A new release precedes the separate Cloud rollout. Use today's verifier
  // with the exact config, notices and UI of the deployed main revision.
  const dir = mkdtempSync(join(tmpdir(), "pages-smoke-"));
  try {
    for (const file of ["production/wrangler.json", "hosted/privacy.mjs", "hosted/terms.mjs", "hosted/policy-page.mjs",
      "hosted/public/app.js", "hosted/public/view.js", "hosted/public/style.css"]) {
      const path = join(dir, file);
      mkdirSync(dirname(path), { recursive: true });
      writeFileSync(path, execFileSync("git", ["show", revision + ":cloudflare/" + file]));
    }
    const script = join(dir, "production/smoke.mjs");
    copyFileSync("cloudflare/production/smoke.mjs", script);
    execFileSync(process.execPath, [script], { stdio: "inherit", timeout: 220000,
      env: { GITHUB_SHA: revision, CLOUD_ACCESS: "public", CLOUD_BILLING: "stripe-live" } });
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

if (import.meta.main) {
  const [action, version, expected] = process.argv.slice(2);
  if (action === "prepare") prepare();
  else if (action === "check") {
    await checkCloud();
    const { tag, release } = latest();
    if (tag !== "v" + version || release !== expected) throw new Error("A newer release superseded this build");
    if (process.env.GITHUB_EVENT_NAME === "workflow_dispatch" &&
        github("commits/main", ".sha") !== process.env.GITHUB_SHA) throw new Error("The manual checkout is stale");
  } else if (action === "stage") {
    for (const name of ["index", "cs", "de"]) {
      const file = "_site/" + name + ".html";
      writeFileSync(file, stagePage(read(file), version));
    }
  } else throw new Error("Unknown Pages action");
}
