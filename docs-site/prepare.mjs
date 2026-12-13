import { copyFileSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { posix as path } from "node:path";
import { fileURLToPath } from "node:url";
import { fromMarkdown } from "mdast-util-from-markdown";
import { toString } from "mdast-util-to-string";
import { visit } from "unist-util-visit";
import { base, groups } from "./navigation.mjs";

const site = fileURLToPath(new URL(".", import.meta.url));
const repo = path.dirname(site);
const content = path.join(site, "src/content/docs");
const assets = path.join(site, "public");
const read = file => readFileSync(path.join(repo, file), "utf8").replaceAll("\r\n", "\n");
const pages = groups.flatMap(group => group.pages);
const translations = ["cs", "de"];
const sharedSources = { "cs/overview": "docs/cesky.md", "cs/cloud": "docs/cloud.cs.md" };
const articles = [];
const routes = new Map();
for (const { file, label, slug, ...labels } of pages) {
  if (!file) continue;
  articles.push({ file, label });
  routes.set(file, slug + "/");
  for (const lang of translations) {
    const source = sharedSources[lang + "/" + slug] ?? `docs-site/translations/${lang}/${slug}.md`;
    articles.push({ file: source, label: labels[lang] });
    routes.set(source, lang + "/" + slug + "/");
    // Translated articles can link to their siblings even when sourced from docs/.
    routes.set(`docs-site/translations/${lang}/${slug}.md`, lang + "/" + slug + "/");
  }
}

const diagrams = new Set();
const czechAnchors = {
  "remote-access": "vzdálený-přístup",
  "delivery-and-correlation": "doručení-a-párování-zpráv",
  "files": "soubory",
  "disable-and-recover-a-member": "deaktivace-a-obnova-účtu",
  "delegate-server-access-to-one-chat": "správa-serveru-z-jednoho-vlákna",
};
function resolveLink(url, file) {
  if (/^(?:https?:|mailto:|\/\/)/i.test(url)) return url;
  const [name, id] = url.split("#");
  const fragment = id ? "#" + id : "";
  const target = name ? path.join(path.dirname(file), name) : file;
  if (!name) return url;
  if (routes.has(target)) {
    // The GitHub guide links to English articles. Use the Czech equivalents here.
    if (file === "docs/cesky.md" && !routes.get(target).startsWith("cs/")) {
      if (id && !czechAnchors[id]) throw Error(`Missing Czech anchor for ${url}`);
      return base + "cs/" + routes.get(target) + (id ? "#" + czechAnchors[id] : "");
    }
    return base + routes.get(target) + fragment;
  }
  if (/^docs\/images\/[\w-]+\.svg$/.test(target)) {
    diagrams.add(target);
    return base + target.slice("docs/".length);
  }
  if (target === "LICENSE") return "https://github.com/supronivelo/suprowire/blob/main/LICENSE";
  throw Error(`Unmapped local link in ${file}: ${url}`);
}

// Edit destinations only. Leave prompts, command examples and code fences intact.
function rewrite(markdown, file) {
  const edits = [];
  visit(fromMarkdown(markdown), ["link", "image", "definition"], node => {
    const url = resolveLink(node.url, file);
    if (url === node.url) return;
    const start = node.position.start.offset;
    const chunk = markdown.slice(start, node.position.end.offset);
    const at = chunk.lastIndexOf(node.url);
    if (at < 0) throw Error(`Cannot rewrite ${chunk} in ${file}`);
    edits.push({ from: start + at, to: start + at + node.url.length, url });
  });
  for (const { from, to, url } of edits.reverse()) markdown = markdown.slice(0, from) + url + markdown.slice(to);
  return markdown;
}

function emit(route, data, body = "") {
  // Cloud team invitations and self-hosted pairing links expire at different times.
  if (route === "invitations" || route === "start") {
    body = `These steps use your own server. For a hosted organization, follow the [SuproWire Cloud guide](${base}cloud/).\n\n` + body;
  }
  if (route === "cs/invitations" || route === "cs/start") {
    body = `Tento postup platí pro vlastní server. Pro organizaci v Cloudu použij [návod pro SuproWire Cloud](${base}cs/cloud/).\n\n` + body;
  }
  if (route === "de/invitations" || route === "de/start") {
    body = `Diese Anleitung gilt für einen eigenen Server. Nutzt du eine gehostete Organisation, lies die [Anleitung für SuproWire Cloud](${base}de/cloud/).\n\n` + body;
  }
  if (body && !data.description) {
    const intro = fromMarkdown(body).children.find(node => node.type === "paragraph" && !toString(node).startsWith("|"));
    if (intro) {
      const text = toString(intro).replace(/\s+/g, " ").trim();
      data.description = text.length <= 165 ? text : text.slice(0, 162).replace(/\s+\S*$/, "") + "…";
    }
  }
  const metadata = Object.entries(data).map(([key, value]) => key + ": " + JSON.stringify(value));
  writeFileSync(path.join(content, route + ".md"), ["---", ...metadata, "---", "", body.trim(), ""].join("\n"));
}

function article(file, label) {
  let md = read(file);
  if (file === "docs/cesky.md") {
    const start = md.indexOf("## Dva kolegové, jeden projekt");
    if (start < 0) throw Error("Missing Czech guide introduction");
    md = md.slice(start).split("\n[GitHub](../README.md)")[0];
  }
  if (file === "README.md") {
    const start = md.indexOf("## Two teammates, one project");
    if (start < 0) throw Error("Missing README introduction");
    md = md.slice(start).split("\n[Download SuproWire]")[0]
      .replace(/^For the local \*\*SuproWire Cloud\*\* preview.*\n\[Setup and test guide.*$/m,
        "For a hosted organization, see the [SuproWire Cloud guide](docs/cloud.md).");
  }
  if (file === "cloudflare/README.md") {
    md = md.replace(/^The multi-team \[Cloud preview\][\s\S]*?\n\n/m, "");
  }
  const heading = md.match(/^# (.+)\n/);
  const title = heading?.[1] ?? label;
  const route = routes.get(file).slice(0, -1);
  emit(route, { title }, rewrite(md.slice(heading?.[0].length ?? 0), file));
}

// These two directories are dedicated build outputs and ignored by Git.
for (const dir of [content, assets]) rmSync(dir, { recursive: true, force: true });
for (const lang of translations) mkdirSync(path.join(content, lang), { recursive: true });
mkdirSync(path.join(assets, "images"), { recursive: true });
for (const { file, label } of articles) article(file, label);
function home(route, title, description) {
  emit(route, { title, description, hero: { tagline: description }, tableOfContents: false, prev: false, next: false });
}
home("index", "Documentation", "Connect Codex and Claude Code across your team. Send a question from one chat and get the answer back in the same thread.");
home("cs/index", "Dokumentace", "Propoj Codex a Claude Code napříč týmem. Zeptej se kolegova agenta přímo ze svého chatu a odpověď dostaneš do stejného vlákna.");
home("de/index", "Dokumentation", "Verbinde Codex und Claude Code in deinem Team. Stelle dem Agenten eines Kollegen eine Frage und erhalte die Antwort direkt im selben Chat.");

for (const file of diagrams) copyFileSync(path.join(repo, file), path.join(assets, "images", path.basename(file)));
for (const file of ["suprowire.svg", "agents.webp"]) copyFileSync(path.join(repo, "web/assets", file), path.join(assets, file));
for (const file of ["geist-LICENSE.txt", "geist-mono-LICENSE.txt"]) {
  copyFileSync(path.join(repo, "web/assets/fonts", file), path.join(assets, file));
}
