// Run before publishing the website. Never accept a repository, version, URL or
// verification key from the workflow caller or from a running server.
import { spawnSync } from "node:child_process";
import { createHash, createPublicKey, verify } from "node:crypto";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const repo = "supronivelo/suprowire";
const platforms = [
  "aarch64-linux-musl.tar.gz",
  "x86_64-linux-musl.tar.gz",
  "aarch64-macos.tar.gz",
  "x86_64-macos.tar.gz",
  "x86_64-windows.zip",
];
const sha256 = bytes => createHash("sha256").update(bytes).digest("hex");

function github(directory, path, limit, binary) {
  const args = ["api", "--hostname", "github.com", "--method", "GET", "repos/" + repo + "/releases/" + path];
  if (binary) args.push("-H", "Accept: application/octet-stream");
  const result = spawnSync("gh", args, {
    cwd: directory,
    stdio: ["ignore", "pipe", "pipe"],
    maxBuffer: limit,
    timeout: 90000,
    env: { ...process.env, GH_PROMPT_DISABLED: "1", GH_NO_UPDATE_NOTIFIER: "1" },
  });
  if (result.error || result.status !== 0) {
    if (!binary && result.stderr?.toString("utf8").includes("HTTP 404")) {
      throw new Error("No published release found for " + repo + " " + path.slice("tags/".length) + ".");
    }
    throw new Error("Cannot read " + repo + " release " + path + " with gh. Check publication and contents read access.");
  }
  return result.stdout;
}

export function verifyRelease(version, pinned, read = github) {
  if (typeof version !== "string" || !/^(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)$/.test(version)) {
    throw new Error("Expected a stable client version without a tag prefix.");
  }
  const tag = "v" + version;
  const base = "https://github.com/" + repo + "/releases/";
  const archives = platforms.map(platform => "suprowire-" + version + "-" + platform);
  // Require the exact signed set for the selected version, including during a rollback.
  const [major, minor, patch] = version.split(".").map(Number);
  if (major > 2 || (major === 2 && (minor > 4 || (minor === 4 && patch >= 1)))) {
    archives.push("suprowire-" + version + "-aarch64-windows.zip");
  }
  const names = ["SHA256SUMS", "SHA256SUMS.sig", ...archives];
  // Isolate gh from the checkout. Only trusted, bounded identifiers become
  // command arguments. No downloaded archive is unpacked or executed.
  const dir = mkdtempSync(join(tmpdir(), "suprowire-release-"));
  try {
    const release = JSON.parse(read(dir, "tags/" + tag, 2 ** 20, false));
    if (
      release.tag_name !== tag || release.html_url !== base + "tag/" + tag ||
      release.draft !== false || release.prerelease !== false ||
      typeof release.published_at !== "string" || !Number.isFinite(Date.parse(release.published_at))
    ) throw new Error("Expected the published stable " + repo + " release " + tag + ".");

    if (!Array.isArray(release.assets) || release.assets.length !== names.length) {
      throw new Error("Expected " + archives.length + " client archives, SHA256SUMS and SHA256SUMS.sig.");
    }
    const assets = new Map();
    const ids = new Set();
    for (const asset of release.assets) {
      if (
        !names.includes(asset.name) || assets.has(asset.name) ||
        !Number.isSafeInteger(asset.id) || asset.id < 1 || ids.has(asset.id) ||
        asset.state !== "uploaded" || !Number.isSafeInteger(asset.size) || asset.size < 1 ||
        asset.browser_download_url !== base + "download/" + tag + "/" + asset.name
      ) throw new Error("Missing, unexpected or incomplete release assets for " + tag + ".");
      ids.add(asset.id);
      assets.set(asset.name, asset);
    }
    function download(name, limit) {
      const asset = assets.get(name);
      if (asset.size > limit) throw new Error("Oversized asset " + name);
      const data = read(dir, "assets/" + asset.id, limit, true);
      if (data.length !== asset.size || (asset.digest != null && asset.digest !== "sha256:" + sha256(data))) {
        throw new Error("Incorrect size or GitHub digest for " + name);
      }
      return data;
    }

    const sums = download("SHA256SUMS", 4096);
    const signature = download("SHA256SUMS.sig", 64);
    const key = createPublicKey({ format: "jwk", key: { kty: "OKP", crv: "Ed25519", x: pinned } });
    if (signature.length !== 64 || !verify(null, sums, key, signature)) {
      throw new Error("Invalid SuproWire release signature for " + tag + ".");
    }

    const missing = new Set(archives);
    for (const line of sums.toString("utf8").replace(/\n$/, "").split("\n")) {
      const entry = /^([a-f0-9]{64})  (\S+)$/.exec(line);
      if (!entry || !missing.delete(entry[2])) throw new Error("Invalid or duplicate signed archive name for " + tag + ".");
      const [, digest, name] = entry;
      // GitHub supplies SHA-256 for uploaded assets. Older assets may have no
      // digest, in which case hash the actual download against the signed list.
      const actual = assets.get(name).digest ?? "sha256:" + sha256(download(name, 128 * 2 ** 20));
      if (actual !== "sha256:" + digest) throw new Error("Signed checksum mismatch for " + name);
    }
    if (missing.size) throw new Error("Missing signed archive for " + tag + ".");
    return tag;
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}
