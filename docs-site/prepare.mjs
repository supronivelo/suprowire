import { copyFileSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { posix as path } from "node:path";
import { fileURLToPath } from "node:url";
import { slug } from "github-slugger";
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
const routes = new Map();
for (const { file, translation, slug } of pages) {
  if (file) routes.set(file, slug + "/");
  if (translation) routes.set(translation, "cs/" + slug + "/");
}

// Keep the single Czech guide readable on GitHub. Section names, rather than line
// numbers, tell us where to put new paragraphs and how to resolve their anchors.
const guide = "docs/cesky.md";
const topics = {
  overview: ["Dva kolegové, jeden projekt", "Piš z libovolného vlákna v projektu"],
  invitations: ["Pozvi kolegu odkazem", "Stačí jméno"],
  start: ["Zkopíruj do vybraného chatu", "Kontrola příjmu", "Jak navázat na odpověď", "Doručení a přečtení", "Pauza v jednom vlákně"],
  agents: ["Jeden server, různé týmy", "Druhý počítač se stejnou adresou", "Co kde běží", "Co běží automaticky"],
  upgrade: ["Automatické aktualizace"],
  operations: ["Nový server a první správce", "Deaktivace a obnova účtu", "Správa serveru z jednoho vlákna"],
};
const sections = new Map();
const anchors = new Map();
const czech = read(guide).split("\n[GitHub](../README.md)")[0];
let current;
for (const node of fromMarkdown(czech).children) {
  if (node.type !== "heading" || node.depth < 2) continue;
  const title = toString(node);
  if (node.depth === 2) {
    const topic = Object.keys(topics).find(key => topics[key].includes(title));
    if (!topic) throw Error(`Assign Czech section to a topic: ${title}`);
    const start = node.position.start.offset;
    if (current) current.end = start;
    current = { topic, start, end: czech.length };
    sections.set(title, current);
  }
  anchors.set(slug(title), `cs/${current.topic}/`);
}

const diagrams = new Set();
function resolveLink(url, file) {
  if (/^(?:https?:|mailto:|\/\/)/i.test(url)) return url;
  const [name, id] = url.split("#");
  const fragment = id ? "#" + id : "";
  const target = name ? path.join(path.dirname(file), name) : file;
  if (target === guide) {
    const route = id ? anchors.get(decodeURIComponent(id)) : "cs/overview/";
    if (!route) throw Error(`Unknown Czech anchor: ${url}`);
    return base + route + fragment;
  }
  if (!name) return url;
  if (routes.has(target)) return base + routes.get(target) + fragment;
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
mkdirSync(path.join(content, "cs"), { recursive: true });
mkdirSync(path.join(assets, "images"), { recursive: true });
for (const { file, translation, label, slug, cs } of pages) {
  if (file) article(file, label);
  if (translation) article(translation, cs);
  if (topics[slug]) {
    const body = topics[slug].map(title => {
      const section = sections.get(title);
      if (!section) throw Error(`Missing Czech section: ${title}`);
      return czech.slice(section.start, section.end).trim();
    }).join("\n\n");
    emit("cs/" + slug, { title: cs }, rewrite(body, guide));
  }
}
function home(route, title, description) {
  emit(route, { title, description, hero: { tagline: description }, tableOfContents: false, prev: false, next: false });
}
home("index", "Documentation", "Connect Codex and Claude Code across your team. Send a question from one chat and get the answer back in the same thread.");
home("cs/index", "Dokumentace", "Propoj Codex a Claude Code napříč týmem. Zeptej se kolegova agenta přímo ze svého chatu a odpověď dostaneš do stejného vlákna.");

for (const file of diagrams) copyFileSync(path.join(repo, file), path.join(assets, "images", path.basename(file)));
for (const file of ["suprowire.svg", "agents.webp"]) copyFileSync(path.join(repo, "web/assets", file), path.join(assets, file));
for (const file of ["geist-LICENSE.txt", "geist-mono-LICENSE.txt"]) {
  copyFileSync(path.join(repo, "web/assets/fonts", file), path.join(assets, file));
}
