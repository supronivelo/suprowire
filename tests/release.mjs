import test from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash, generateKeyPairSync, sign, verify as verifySignature } from "node:crypto";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { verifyRelease } from "../.github/scripts/verify-release.mjs";

const source = file => readFileSync(new URL("../" + file, import.meta.url), "utf8");
const version = JSON.parse(source("integrations/codex/suprowire/.codex-plugin/plugin.json")).version;
const base = "https://github.com/supronivelo/suprowire/releases/";
const platforms = [
  "aarch64-linux-musl.tar.gz", "aarch64-macos.tar.gz",
  "x86_64-linux-musl.tar.gz", "x86_64-macos.tar.gz", "x86_64-windows.zip",
];
const hash = data => createHash("sha256").update(data).digest("hex");

test("the quickstart and upgrade guide pin the same installer", () => {
  const script = source("scripts/pair.sh");
  assert.ok(script.split("\n").includes("version=" + version));
  for (const file of ["docs/quickstart.md", "docs/upgrade.md"]) {
    const guide = source(file);
    assert.ok(guide.includes(`v${version}/scripts/pair.sh`), file);
    assert.ok(guide.includes("checksum=" + hash(script)), file);
  }
  // Translations link to the English agent steps instead of copying the pin.
  for (const lang of ["cs", "de"]) {
    assert.doesNotMatch(source(`docs-site/translations/${lang}/quickstart.md`), /pair\.sh|checksum=/);
  }
});

function fixture(t, { version: releaseVersion = version, arm64 = true } = {}) {
  const archives = platforms.map(suffix => "suprowire-" + releaseVersion + "-" + suffix);
  if (arm64) archives.push("suprowire-" + releaseVersion + "-aarch64-windows.zip");
  const { publicKey, privateKey } = generateKeyPairSync("ed25519");
  const pinned = publicKey.export({ format: "jwk" }).x;
  const data = new Map(archives.map(name => [name, Buffer.from("sample bytes for " + name)]));
  const manifest = archives.map(name => hash(data.get(name)) + "  " + name);
  const release = {
    tag_name: "v" + releaseVersion,
    html_url: base + "tag/v" + releaseVersion,
    draft: false,
    prerelease: false,
    published_at: "2026-01-02T03:04:05Z",
    assets: [],
  };
  const publish = lines => {
    const bytes = Buffer.from(lines.join("\n") + "\n");
    data.set("SHA256SUMS", bytes);
    data.set("SHA256SUMS.sig", sign(null, bytes, privateKey));
    release.assets = [...data].map(([name, bytes], index) => ({
      name, id: index + 10, state: "uploaded", size: bytes.length, digest: "sha256:" + hash(bytes),
      browser_download_url: base + "download/v" + releaseVersion + "/" + name,
    }));
  };
  publish(manifest);
  const readNames = [];
  const directories = new Set();
  t.after(() => {
    for (const dir of directories) assert.equal(existsSync(dir), false, "temporary directory was not removed");
  });
  const read = (dir, path, limit, binary) => {
    directories.add(dir);
    if (process.platform !== "win32") assert.equal(statSync(dir).mode & 0o077, 0);
    if (!binary) {
      assert.equal(path, "tags/v" + releaseVersion);
      return Buffer.from(JSON.stringify(release));
    }
    const asset = release.assets.find(item => path === "assets/" + item.id);
    assert.ok(asset);
    readNames.push(asset.name);
    const bytes = data.get(asset.name);
    assert.ok(bytes.length <= limit);
    return bytes;
  };
  return { archives, release, data, manifest, publish, readNames, privateKey, publicKey, pinned,
    verify: () => verifyRelease(releaseVersion, pinned, read) };
}

// Exercise the real signing entry point in a throwaway checkout with no inherited secrets.
function signingFixture(t) {
  const f = fixture(t);
  const root = mkdtempSync(join(tmpdir(), "suprowire-sign-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  for (const dir of ["src/bin/suprowire", "dist/archives", ".github/release-notes"]) {
    mkdirSync(join(root, dir), { recursive: true });
  }
  writeFileSync(join(root, "src/bin/suprowire/release.pub"), f.pinned + "\n");
  const assets = join(root, "dist/archives");
  for (const [file, bytes] of f.data) {
    if (file !== "SHA256SUMS.sig") writeFileSync(join(assets, file), bytes);
  }
  const env = {
    GITHUB_REPOSITORY: "supronivelo/suprowire", VERSION: version,
    GITHUB_SHA: "abcd1234".repeat(5), GITHUB_RUN_ID: "9007199254740991",
    SUPROWIRE_RELEASE_KEY: f.privateKey.export({ type: "pkcs8", format: "pem" }),
  };
  const script = fileURLToPath(new URL("../.github/scripts/sign-release.mjs", import.meta.url));
  const run = (overrides = {}) => spawnSync(process.execPath, [script], {
    cwd: root, env: { ...env, ...overrides }, encoding: "utf8", timeout: 10000,
  });
  return { ...f, env, run, assets, notes: join(root, ".github/release-notes/v" + version + ".md"),
    output: join(root, "dist/release.md") };
}

test("release notes authenticate the exact source, run and signed checksum bytes without adding an asset", t => {
  const f = signingFixture(t);
  writeFileSync(f.notes, "Reviewed release notes.\n");
  const result = f.run();
  assert.equal(result.status, 0, result.stderr);
  const body = readFileSync(f.output, "utf8");
  assert.ok(body.startsWith("Reviewed release notes.\n"));
  const matches = [...body.matchAll(/^<!-- suprowire-source-v1:([1-9]\d*):([A-Za-z0-9_-]{86}) -->$/gm)];
  assert.equal(matches.length, 1);
  const [[marker, run, encoded]] = matches;
  assert.equal(run, f.env.GITHUB_RUN_ID);
  assert.ok(body.includes(`Source build [${run}](https://github.com/supronivelo/suprowire/actions/runs/${run})\n${marker}`));
  const signature = Buffer.from(encoded, "base64url");
  assert.equal(signature.length, 64);
  assert.equal(signature.toString("base64url"), encoded);
  const statement = {
    service: "suprowire-source-v1", repository: "supronivelo/suprowire", version,
    commit: f.env.GITHUB_SHA, run, checksums: hash(f.data.get("SHA256SUMS")),
  };
  const valid = text => verifySignature(null, Buffer.from(text, "utf8"), f.publicKey, signature);
  assert.ok(valid(JSON.stringify(statement)));
  assert.ok(!valid(JSON.stringify(statement) + "\n"));
  for (const patch of [
    { service: "other" }, { repository: "other/suprowire" }, { version: version + "0" },
    { commit: "a".repeat(40) }, { run: Number(run) }, { run: "1" }, { checksums: "b".repeat(64) },
  ]) assert.ok(!valid(JSON.stringify({ ...statement, ...patch })));

  assert.deepEqual(readdirSync(f.assets).sort(), [...f.data.keys()].sort());
  f.release.body = body;
  f.data.set("SHA256SUMS.sig", readFileSync(join(f.assets, "SHA256SUMS.sig")));
  assert.equal(f.verify(), "v" + version);
  assert.match(source(".github/workflows/release.yml"), /--notes-file dist\/release\.md dist\/archives\/\*/);
});

test("release signing rejects invalid provenance, untrusted keys and injected source markers", t => {
  const f = signingFixture(t);
  function reject(overrides, error) {
    const result = f.run(overrides);
    assert.notEqual(result.status, 0);
    assert.match(result.stderr, error);
    assert.ok(!existsSync(f.output));
    assert.ok(!existsSync(join(f.assets, "SHA256SUMS.sig")));
  }
  for (const overrides of [
    { GITHUB_REPOSITORY: "fork/suprowire" }, { VERSION: "v1.7.2" }, { VERSION: "01.7.2" },
    { VERSION: "1.7.2-beta" }, { VERSION: "../x" }, { GITHUB_SHA: f.env.GITHUB_SHA.toUpperCase() },
    { GITHUB_SHA: "0".repeat(40) }, { GITHUB_SHA: "a".repeat(39) }, { GITHUB_SHA: "z".repeat(40) },
    ...["", "0", "012", "-1", "12\n", "1.5", "1e2", "9007199254740992"].map(GITHUB_RUN_ID => ({ GITHUB_RUN_ID })),
  ]) reject(overrides, /Invalid release/);
  const other = generateKeyPairSync("ed25519").privateKey;
  reject({ SUPROWIRE_RELEASE_KEY: other.export({ type: "pkcs8", format: "pem" }) }, /trust anchor/);
  const fake = `<!-- suprowire-source-v1:123:${"A".repeat(86)} -->`;
  for (const note of [fake, fake + "\n" + fake, "<!--SUPROWIRE-SOURCE-V1:bad -->", "suprowire-source-v1:bad"]) {
    writeFileSync(f.notes, note);
    reject({}, /reserved source marker/);
  }
});

test("a stable official release verifies the signature and all six GitHub digests", t => {
  const { verify, readNames } = fixture(t);
  assert.equal(verify(), "v" + version);
  assert.deepEqual(readNames, ["SHA256SUMS", "SHA256SUMS.sig"]);
});

test("Windows ARM64 joins the signed release set at 2.4.1", t => {
  for (const [v, arm64] of [
    ["1.9.9", false], ["2.3.12", false], ["2.4.0", false],
    ["2.4.1", true], ["2.10.0", true], ["3.0.0", true],
  ]) {
    assert.equal(fixture(t, { version: v, arm64 }).verify(), "v" + v);
    assert.throws(fixture(t, { version: v, arm64: !arm64 }).verify, /client archives/);
  }
  const f = fixture(t);
  f.publish(f.manifest.filter(line => !line.endsWith("-aarch64-windows.zip")));
  assert.throws(f.verify, /Missing signed archive/);
});

test("a missing archive digest falls back to hashing the exact asset", t => {
  const { archives, release, data, verify, readNames } = fixture(t);
  release.assets[0].digest = null;
  assert.equal(verify(), "v" + version);
  assert.equal(readNames.at(-1), archives[0]);
  data.get(archives[0])[0] ^= 1;
  assert.throws(verify, /Signed checksum mismatch/);
});

test("reject draft, prerelease, wrong tag, unpublished and unrelated releases before reading assets", t => {
  for (const edit of [
    { draft: true }, { prerelease: true }, { tag_name: "v0.15.0" },
    { published_at: null }, { html_url: "https://github.com/other/suprowire/releases/tag/v" + version },
  ]) {
    const { release, verify, readNames } = fixture(t);
    Object.assign(release, edit);
    assert.throws(verify, /published stable/);
    assert.deepEqual(readNames, []);
  }
  for (const bad of [null, "v" + version, version + "-beta", version + "+build", "01.0.0", "../" + version]) {
    assert.throws(() => verifyRelease(bad, "", () => assert.fail("unexpected fetch")), /stable client version/);
  }
});

test("reject missing, duplicate, incomplete or substituted assets and incorrect GitHub digests", t => {
  for (const edit of [
    a => a.pop(),
    a => { a[0] = a[1]; },
    a => { a[0].state = "starter"; },
    a => { a[0].name = "unexpected.zip"; },
    a => { a[0].browser_download_url = "https://example.test/other"; },
    a => { a[0].digest = "sha256:" + "0".repeat(64); },
    a => { a.at(-1).digest = "sha256:" + "0".repeat(64); },
    a => { a.at(-1).size = 65; },
  ]) {
    const { release, verify } = fixture(t);
    edit(release.assets);
    assert.throws(verify, /assets|archives|digest|checksum|Oversized/);
  }
});

test("even with consistent metadata the pinned key must authenticate the exact bytes", t => {
  const { release, data, verify } = fixture(t);
  const sums = data.get("SHA256SUMS");
  sums[0] ^= 1;
  release.assets.find(a => a.name === "SHA256SUMS").digest = "sha256:" + hash(sums);
  assert.throws(verify, /Invalid SuproWire release signature/);
});

test("a valid signature alone cannot bless a malformed or incomplete manifest", t => {
  const { publish, manifest, verify } = fixture(t);
  for (const lines of [
    manifest.slice(1), [...manifest, manifest[0]],
    [manifest[0].replace(version, "0.15.0"), ...manifest.slice(1)],
    ["not a checksum", ...manifest.slice(1)],
  ]) {
    publish(lines);
    assert.throws(verify, /signed archive/);
  }
});
