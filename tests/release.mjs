import test from "node:test";
import assert from "node:assert/strict";
import { createHash, generateKeyPairSync, sign } from "node:crypto";
import { existsSync, readFileSync, statSync } from "node:fs";
import { verifyRelease } from "../.github/scripts/verify-release.mjs";

const source = file => readFileSync(new URL("../" + file, import.meta.url), "utf8");
const version = JSON.parse(source("integrations/codex/suprowire/.codex-plugin/plugin.json")).version;
const base = "https://github.com/supronivelo/suprowire/releases/";
const archives = [
  `suprowire-${version}-aarch64-linux-musl.tar.gz`,
  `suprowire-${version}-aarch64-macos.tar.gz`,
  `suprowire-${version}-x86_64-linux-musl.tar.gz`,
  `suprowire-${version}-x86_64-macos.tar.gz`,
  `suprowire-${version}-x86_64-windows.zip`,
];
const hash = data => createHash("sha256").update(data).digest("hex");

test("every localized setup and upgrade guide pins the same installer", () => {
  const script = source("scripts/pair.sh");
  assert.ok(script.split("\n").includes("version=" + version));
  for (const dir of ["docs", "docs-site/translations/cs", "docs-site/translations/de"]) {
    for (const name of ["invitations", "upgrade"]) {
      const file = `${dir}/${name}.md`;
      const guide = source(file);
      assert.ok(guide.includes(`v${version}/scripts/pair.sh`), file);
      assert.ok(guide.includes("checksum=" + hash(script)), file);
    }
  }
});

function fixture(t) {
  const { publicKey, privateKey } = generateKeyPairSync("ed25519");
  const pinned = publicKey.export({ format: "jwk" }).x;
  const data = new Map(archives.map(name => [name, Buffer.from("sample bytes for " + name)]));
  const manifest = archives.map(name => hash(data.get(name)) + "  " + name);
  const release = {
    tag_name: "v" + version,
    html_url: base + "tag/v" + version,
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
      browser_download_url: base + "download/v" + version + "/" + name,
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
      assert.equal(path, "tags/v" + version);
      return Buffer.from(JSON.stringify(release));
    }
    const asset = release.assets.find(item => path === "assets/" + item.id);
    assert.ok(asset);
    readNames.push(asset.name);
    const bytes = data.get(asset.name);
    assert.ok(bytes.length <= limit);
    return bytes;
  };
  return { release, data, manifest, publish, readNames, verify: () => verifyRelease(version, pinned, read) };
}

test("a stable official release verifies the signature and all five GitHub digests", t => {
  const { verify, readNames } = fixture(t);
  assert.equal(verify(), "v" + version);
  assert.deepEqual(readNames, ["SHA256SUMS", "SHA256SUMS.sig"]);
});

test("a missing archive digest falls back to hashing the exact asset", t => {
  const { release, data, verify, readNames } = fixture(t);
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
