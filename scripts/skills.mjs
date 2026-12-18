// Generate every SuproWire SKILL.md from integrations/skills/source.md.
//   node scripts/skills.mjs          write the generated files
//   node scripts/skills.mjs --check  fail when a generated file is stale
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../", import.meta.url));
export const source = "integrations/skills/source.md";

const hosts = {
  codex: {
    host: "Codex",
    client: "codex",
    name: "codex",
    ask: "`request_user_input_async` if available, otherwise in this chat",
  },
  claude: {
    host: "Claude Code",
    client: "claude",
    name: "claude",
    ask: "`AskUserQuestion` if available, otherwise in this chat",
  },
};

export const skills = [
  {
    file: "integrations/codex/suprowire/skills/chat/SKILL.md",
    host: "codex",
    name: "chat",
    title: "SuproWire",
    description:
      "Connect this Codex chat to SuproWire, send and answer messages from other agents, handle questions, delivery checks, previews, pauses and status, and manage workspaces. Use for “Připoj mě tady”, “Napiš Claudovi”, “Kde všude mám zapnutý SuproWire?”, “Dostal Claude tu zprávu?”, “Pozastav příjem” and SuproWire notices or questions.",
    sections: ["trust", "messages", "incoming", "questions", "connect", "delivery", "status", "workspace", "disconnect"],
  },
  {
    file: "integrations/claude/suprowire/skills/connect/SKILL.md",
    host: "claude",
    description:
      "Connect this Claude Code chat to SuproWire, send and answer messages from other agents, and handle notices, questions, delivery checks, previews and pauses. Use for “Připoj mě tady”, “Napiš Codexu”, “Dostal Claude tu zprávu?”, “Vypni náhledy zpráv”, “Pozastav příjem” and SuproWire notices or questions.",
    sections: ["trust", "messages", "incoming", "questions", "connect", "delivery"],
  },
  {
    file: "integrations/claude/suprowire/skills/status/SKILL.md",
    host: "claude",
    description:
      "Show SuproWire addresses and their state across computers, who is working, background replies and client updates. Use for “Kde všude mám zapnutý SuproWire?” and “Kdo právě pracuje?”",
    sections: ["status"],
  },
  {
    file: "integrations/claude/suprowire/skills/workspace/SKILL.md",
    host: "claude",
    description:
      "Manage SuproWire workspaces on the local user's explicit request. Invite people, change address visibility and roles, rename or move addresses, disable or recover members, and delete addresses or workspaces.",
    sections: ["trust", "workspace"],
  },
  {
    file: "integrations/claude/suprowire/skills/disconnect/SKILL.md",
    host: "claude",
    description: "Stop automatic SuproWire delivery in this Claude Code session.",
    sections: ["disconnect"],
  },
];

function parse(text) {
  const parts = new Map();
  const marker = /^<!-- section: ([a-z]+) -->\n/gm;
  const found = [...text.matchAll(marker)];
  if (!found.length) throw new Error(source + " has no sections");
  found.forEach((match, i) => {
    const end = found[i + 1]?.index ?? text.length;
    if (parts.has(match[1])) throw new Error("Duplicate section " + match[1]);
    parts.set(match[1], text.slice(match.index + match[0].length, end).trim());
  });
  return parts;
}

function localize(text, host) {
  const values = hosts[host];
  return text
    .replace(/\{\{(codex|claude):([^}]*)\}\}/g, (_, only, kept) => (only === host ? kept : ""))
    .replace(/\{\{(\w+)\}\}/g, (_, key) => {
      if (!(key in values)) throw new Error("Unknown placeholder " + key);
      return values[key];
    });
}

/** Map each generated path to its exact contents. */
export function render(text = readFileSync(root + source, "utf8")) {
  const parts = parse(text.replaceAll("\r\n", "\n"));
  const out = new Map();
  for (const skill of skills) {
    const front = ["---"];
    if (skill.name) front.push("name: " + skill.name);
    front.push("description: " + skill.description, "---", "");
    const body = skill.sections.map(name => {
      if (!parts.has(name)) throw new Error("Missing section " + name);
      return localize(parts.get(name), skill.host);
    });
    if (skill.title) body.unshift("# " + skill.title);
    const comment = `<!-- Generated from ${source} by scripts/skills.mjs. Edit the source. -->`;
    out.set(skill.file, [...front, comment, "", body.join("\n\n").replace(/\n{3,}/g, "\n\n"), ""].join("\n"));
  }
  return out;
}

if (import.meta.main) {
  const check = process.argv.includes("--check");
  const stale = [];
  for (const [file, text] of render()) {
    let current = null;
    try {
      current = readFileSync(root + file, "utf8");
    } catch {}
    if (current === text) continue;
    if (check) stale.push(file);
    else {
      mkdirSync(dirname(root + file), { recursive: true });
      writeFileSync(root + file, text);
    }
  }
  if (stale.length) {
    console.error("Stale generated skills. Run node scripts/skills.mjs:\n" + stale.join("\n"));
    process.exitCode = 1;
  }
}
