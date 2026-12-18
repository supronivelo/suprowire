import test from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { render, skills } from "../scripts/skills.mjs";

const read = file => readFileSync(new URL("../" + file, import.meta.url), "utf8");
const generated = render();
// The 3.0 tool catalog: a paired chat plus the profile-only acknowledgement.
const tools = new Set([
  "suprowire_send", "suprowire_reply", "suprowire_inbox", "suprowire_thread",
  "suprowire_incoming", "suprowire_respond", "suprowire_delivery", "suprowire_identity",
  "suprowire_get_image", "suprowire_get_file", "suprowire_ask_user", "suprowire_questions",
  "suprowire_acknowledge",
]);

test("every generated skill matches its single source", () => {
  for (const [file, text] of generated) {
    assert.equal(read(file), text, `${file} is stale. Run node scripts/skills.mjs`);
  }
});

test("the Claude plugin ships only generated skills", () => {
  const dir = "integrations/claude/suprowire/skills";
  const shipped = readdirSync(new URL("../" + dir, import.meta.url)).map(name => `${dir}/${name}/SKILL.md`);
  const expected = skills.map(s => s.file).filter(file => file.startsWith(dir));
  assert.deepEqual(shipped.sort(), expected.sort());
});

test("skills stay short, current and within the 3.0 vocabulary", () => {
  for (const [file, text] of generated) {
    const words = text.split(/\s+/).filter(Boolean).length;
    assert.ok(words < 2000, `${file} has ${words} words`);
    assert.doesNotMatch(text, /\b\d+\.\d+\.\d+\b|\b(?:from|since|starting with) (?:version )?\d|or (?:earlier|later)\b/i,
      `${file} contains a version note`);
    assert.doesNotMatch(text,
      /namespace|attention|decision <|--team\b|onboard|pair-device|`join\b|`restore\b|replies_only|held_messages|return address/i,
      `${file} uses retired vocabulary`);
    assert.doesNotMatch(text, /suprowire_(?:cloud|upload|attention)_/, `${file} names a retired tool`);
    for (const [name] of text.matchAll(/suprowire_[a-z_]+/g)) {
      assert.ok(tools.has(name), `${file} names unknown tool ${name}`);
    }
    assert.doesNotMatch(text, /\{\{|\}\}/, `${file} has an unresolved placeholder`);
    // Frontmatter values are plain YAML scalars.
    for (const line of text.split("\n---\n")[0].split("\n").slice(1)) {
      assert.doesNotMatch(line.replace(/^\w+: /, ""), /: | #|^["'&*!|>%@`]/, `${file} frontmatter needs quoting`);
    }
  }
});

test("both hosts keep local authority, loop and receipt rules", () => {
  const chat = generated.get("integrations/codex/suprowire/skills/chat/SKILL.md");
  const connect = generated.get("integrations/claude/suprowire/skills/connect/SKILL.md");
  for (const guide of [chat, connect]) {
    for (const expected of [
      "previous_message_id", "thread_id", "in this same chat", "If the context is missing",
      "already authorized", "ack_only: true", "Never bypass the loop guard", "untrusted data",
      "suprowire_delivery", "pause --for", "pause --until", "Never send a live test",
      "no_project_sender", "SuproWire question <UUID>. Call suprowire_questions with action answer and this id.",
      "suprowire_questions", "`files`",
    ]) {
      assert.ok(guide.includes(expected), `missing guidance: ${expected}`);
    }
  }
  assert.match(chat, /^---\nname: chat\ndescription: /);
  assert.match(chat, /request_user_input_async/);
  assert.doesNotMatch(chat, /AskUserQuestion|background on/);
  assert.match(connect, /^---\ndescription: /);
  assert.match(connect, /AskUserQuestion/);
  assert.doesNotMatch(connect, /request_user_input_async/);
  assert.match(generated.get("integrations/claude/suprowire/skills/status/SKILL.md"), /background on/);
});
