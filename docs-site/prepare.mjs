import { copyFileSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { posix as path } from "node:path";
import { fileURLToPath } from "node:url";
import { fromMarkdown } from "mdast-util-from-markdown";
import { toString } from "mdast-util-to-string";
import { visit } from "unist-util-visit";
import { base, groups, retired } from "./navigation.mjs";

const site = fileURLToPath(new URL(".", import.meta.url));
const repo = path.dirname(site);
const content = path.join(site, "src/content/docs");
const assets = path.join(site, "public");
const read = file => readFileSync(path.join(repo, file), "utf8").replaceAll("\r\n", "\n");
const pages = groups.flatMap(group => group.pages);
const translations = ["cs", "de"];
const articles = [];
const routes = new Map();
const untranslated = new Set();
for (const { file, label, slug, translated, ...labels } of pages) {
  if (!file) continue;
  articles.push({ file, label });
  routes.set(file, slug + "/");
  if (!translated) {
    untranslated.add(file);
    continue;
  }
  for (const lang of translations) {
    const source = `docs-site/translations/${lang}/${slug}.md`;
    articles.push({ file: source, label: labels[lang] });
    routes.set(source, lang + "/" + slug + "/");
  }
}

const diagrams = new Set();
function resolveLink(url, file) {
  if (/^(?:https?:|mailto:|\/\/)/i.test(url)) return url;
  const [name, id] = url.split("#");
  const fragment = id ? "#" + id : "";
  const target = name ? path.join(path.dirname(file), name) : file;
  if (!name) return url;
  if (routes.has(target)) {
    // A translation links to the localized fallback of an English-only page.
    const lang = file.match(/^docs-site\/translations\/(\w+)\//)?.[1];
    const prefix = lang && untranslated.has(target) ? lang + "/" : "";
    return base + prefix + routes.get(target) + fragment;
  }
  if (/^docs\/images\/[\w-]+\.svg$/.test(target)) {
    diagrams.add(target);
    return base + target.slice("docs/".length);
  }
  // Repository files outside the published guides stay on GitHub.
  if (!target.startsWith("../") && existsSync(path.join(repo, target))) {
    return "https://github.com/supronivelo/suprowire/blob/main/" + target + fragment;
  }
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
  const md = read(file);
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

// Cloudflare Pages matches each path exactly, with or without a trailing slash.
const redirects = ["", ...translations.map(lang => lang + "/")].flatMap(prefix =>
  Object.entries(retired).flatMap(([slug, target]) => {
    const to = target.startsWith("https:") ? target : `${base}${prefix}${target}/`;
    return ["", "/"].map(end => `${base}${prefix}${slug}${end} ${to} 301`);
  }));
writeFileSync(path.join(assets, "_redirects"), redirects.join("\n") + "\n");
