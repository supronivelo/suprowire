import { readdirSync, readFileSync } from "node:fs";
import { setTimeout as sleep } from "node:timers/promises";

const origin = "https://docs.suprowire.dev";
const dist = new URL("./dist/", import.meta.url);

// Build the entire checklist from the staged site before making any requests.
function staged(version) {
  if (typeof version !== "string" || !/^(?:0|[1-9]\d*)(?:\.(?:0|[1-9]\d*)){2}$/.test(version))
    throw new Error("Expected a release version in MAJOR.MINOR.PATCH form");

  const files = new Map();
  function add(path) {
    const file = path.slice(1) + (path.endsWith("/") ? "index.html" : "");
    const bytes = readFileSync(new URL(file, dist));
    if (!bytes.length) throw new Error("Empty staged file " + path);
    files.set(path, bytes);
    return bytes;
  }

  const locales = { en: "/", cs: "/cs/", de: "/de/" };
  for (const prefix of Object.values(locales)) {
    add(prefix);
    // The Cloud quickstart is the one translated guide.
    add(prefix + "quickstart/");
    const path = prefix + "upgrade/";
    const heading = add(path).toString().match(/<h1\b[^>]*>([^<]*)<\/h1>/i)?.[1];
    if (!heading?.endsWith("SuproWire " + version))
      throw new Error("Staged " + path + " must show SuproWire " + version + " in the heading");
  }

  add("/pagefind/pagefind.js");
  add("/pagefind/pagefind-worker.js");
  const { languages } = JSON.parse(add("/pagefind/pagefind-entry.json").toString());
  const index = readdirSync(new URL("pagefind/index/", dist));
  for (const lang of Object.keys(locales)) {
    const { hash, wasm } = languages?.[lang] ?? {};
    const chunks = index.filter(name => name.startsWith(lang + "_") && /^[a-z]{2}_[a-f0-9]+\.pf_index$/.test(name));
    if (typeof hash !== "string" || !hash.startsWith(lang + "_") || !/^[a-z]{2}_[a-f0-9]+$/.test(hash) ||
        (wasm !== null && wasm !== lang) || !chunks.length)
      throw new Error("Invalid staged Pagefind index for " + lang);
    add("/pagefind/pagefind." + hash + ".pf_meta");
    add("/pagefind/wasm." + (wasm ?? "unknown") + ".pagefind");
    for (const chunk of chunks) add("/pagefind/index/" + chunk);
  }
  return files;
}

async function check(path, expected, request, signal) {
  let response, bytes;
  try {
    response = await request(origin + path, { redirect: "manual", credentials: "omit", cache: "no-store", signal });
    if (response.status === 200) bytes = Buffer.from(await response.arrayBuffer());
    else await response.body?.cancel();
  } catch {
    // Keep remote bodies, error details and redirect targets out of CI logs.
    throw new Error(path + " request failed");
  }
  if (response.status !== 200) throw new Error(path + " returned HTTP " + response.status);
  const type = response.headers.get("content-type")?.split(";")[0];
  if ((path.endsWith("/") && type !== "text/html") ||
      (path.endsWith(".js") && !["text/javascript", "application/javascript"].includes(type)) ||
      !expected.equals(bytes)) throw new Error(path + " differs from the staged documentation");
}

export async function verify(version, request = fetch, wait = sleep) {
  const files = staged(version);
  for (let attempt = 1; ; attempt++) {
    try {
      // Require a complete matching pass as the new Pages deployment propagates.
      const signal = AbortSignal.timeout(15000);
      for (const [path, expected] of files) await check(path, expected, request, signal);
      return;
    } catch (error) {
      if (attempt === 12) throw error;
      await wait(5000);
    }
  }
}

if (import.meta.main) {
  try {
    if (process.argv.length === 4 && process.argv[3] === "--staged") staged(process.argv[2]);
    else if (process.argv.length === 3) await verify(process.argv[2]);
    else throw new Error("Run node docs-site/verify.mjs VERSION [--staged]");
    console.log("Verified", process.argv[3] ? "staged" : "published", "documentation and search for", process.argv[2]);
  } catch (error) {
    console.error("Documentation verification failed.", error.message);
    process.exitCode = 1;
  }
}
