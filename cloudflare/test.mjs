import { test } from "node:test";
import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Miniflare, convertV4MiniflareOptions } from "miniflare";

const token = () => randomBytes(32).toString("base64url");
const hash = data => createHash("sha256").update(data).digest("hex");
const header = data => Buffer.from(JSON.stringify(data)).toString("base64url");
const host = "mail.test";
const url = "https://" + host;
const base = url + "/v1/";
const auth = key => ({ authorization: "Bearer " + key });

function start(dir, owner) {
  const options = convertV4MiniflareOptions({
    cf: false, name: "test",
    modules: [
      { type: "ESModule", path: "worker.mjs" },
      { type: "ESModule", path: "pkg/core.js" },
      { type: "CompiledWasm", path: "pkg/core_bg.wasm" },
    ],
    compatibilityDate: "2026-09-01",
    durableObjects: { MAILBOX: { className: "Mailbox", useSQLite: true } },
    bindings: { HOST: host, OWNER: "alice", WORKSPACE: "private", OWNER_SHA256: hash(owner), REVISION: "local" },
  });
  return new Miniflare({ ...options, isolatedResourcePersistencePath: dir, resourcePersistencePath: dir });
}

test("private mailbox, delivery, attachments and persistent credentials", { timeout: 60000 }, async t => {
  const dir = await mkdtemp(join(tmpdir(), "suprowire-test-"));
  const owner = token(), a = token(), b = token();
  let worker = start(dir, owner);
  t.after(async () => { await worker.dispose(); await rm(dir, { recursive: true, force: true }); });
  const post = (key, op, args, extra = {}) => worker.dispatchFetch(base + op, {
    method: "POST", headers: { ...auth(key), "content-type": "application/json", ...extra },
    body: typeof args === "string" ? args : JSON.stringify(args),
  });
  const call = async (key, op, args = {}, status = 200) => {
    const res = await post(key, op, args);
    const data = await res.json();
    assert.equal(res.status, status, op + " " + (data.error?.code ?? res.status));
    return data;
  };
  const upload = (key, bytes, name = "soubor.zip") => worker.dispatchFetch(base + "suprowire_upload_file", {
    method: "POST", body: bytes, duplex: "half",
    headers: { ...auth(key), "content-type": "application/octet-stream",
      "suprowire-attachment": header({ filename: name, idempotency_key: "transfer-001" }) },
  });
  const health = await worker.dispatchFetch(url + "/health");
  assert.equal(health.status, 200);
  assert.equal((await health.json()).revision, "local");
  assert.equal((await post(owner, "me", {}, { origin: url })).status, 403);
  assert.equal((await post(owner, "me?test", {})).status, 403);
  await call(token(), "me", {}, 401);
  assert.equal((await call(owner, "me")).role, "admin");
  await call(owner, "register", '{"name":"foo","name":"bar"}', 400);
  await call(owner, "register", { name: "one", token: a });
  await call(owner, "register", { name: "two", token: b });
  await call(a, "agents", {}, 401);
  assert.deepEqual((await call(a, "suprowire_identity")).contacts, [{ agent: "alice/two" }]);
  const invite = await call(owner, "invite", { owner: "bob" });
  const bob = token();
  assert.equal((await call(null, "enroll", { invitation: invite.invitation, token: bob })).role, "member");
  await call(bob, "invite", { owner: "charlie" }, 403);
  const image = {
    filename: "image.png", mime_type: "image/png", idempotency_key: "test-png",
    data_base64: "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=",
  };
  const picture = await call(a, "suprowire_upload_image", image);
  const readImage = { attachment_id: picture.attachment.id };
  assert.equal((await call(a, "suprowire_get_image", readImage)).data_base64, image.data_base64);
  await call(b, "suprowire_get_image", readImage, 404);
  const bytes = Buffer.alloc(16 * 1024 * 1024, 17);
  bytes[bytes.length - 1] = 201;
  const file = await upload(a, bytes);
  assert.equal(file.status, 200);
  const { attachment } = await file.json();
  assert.equal(attachment.sha256, hash(bytes));
  const get = { attachment_id: attachment.id };
  await call(b, "suprowire_get_file", get, 404);
  assert.equal((await upload(a, new Blob([bytes, "x"]).stream())).status, 413);
  assert.equal((await upload(a, Buffer.alloc(12))).status, 409);
  const send = { to: "alice/two", body: "Ahoj", subject: "Přenos", attachment_ids: [attachment.id],
    idempotency_key: "first-message" };
  const connect = () => worker.dispatchFetch(base + "events", { headers: { ...auth(b), upgrade: "websocket" } });
  const { webSocket: ws } = await connect();
  const event = type => new Promise(resolve => ws.addEventListener(type, resolve, { once: true }));
  const ready = event("message");
  ws.accept();
  assert.deepEqual(JSON.parse((await ready).data), { type: "ready" });
  assert.equal((await connect()).status, 409);
  const inboxHint = event("message");
  const { message } = await call(a, "suprowire_send", send);
  assert.deepEqual(JSON.parse((await inboxHint).data), { type: "inbox" });
  assert.equal((await call(a, "suprowire_send", send)).replayed, true);
  await call(a, "suprowire_send", { ...send, body: "Conflict" }, 409);
  await call(b, "suprowire_get_image", get, 404);
  const downloaded = await post(b, "suprowire_get_file", get);
  assert.equal(downloaded.status, 200);
  assert.equal(hash(Buffer.from(await downloaded.arrayBuffer())), hash(bytes));
  assert.deepEqual(JSON.parse(Buffer.from(downloaded.headers.get("suprowire-attachment"), "base64url")), attachment);
  await call(b, "suprowire_reply", { thread_id: message.thread_id, body: "OK", idempotency_key: "reply-001" });
  assert.equal((await call(a, "suprowire_thread", { thread_id: message.thread_id })).messages.length, 2);
  await call(b, "suprowire_acknowledge", { message_id: message.id });
  await call(owner, "revoke", { name: "one" });
  await call(a, "me", {}, 401);
  await call(owner, "rotate", { name: "one", token: a }, 409);
  const closed = event("close");
  const rotated = token();
  await call(owner, "rotate", { name: "two", token: rotated });
  assert.equal((await closed).code, 1008);
  await call(b, "me", {}, 401);
  await worker.dispose();
  const replacement = token();
  worker = start(dir, replacement);
  await call(replacement, "me", {}, 401);
  assert.equal((await call(owner, "me")).role, "admin");
  await call(a, "me", {}, 401);
  const inbox = await call(rotated, "suprowire_inbox");
  assert.equal(inbox.messages.length, 1);
  assert.ok(inbox.messages[0].read_at);
  assert.equal(inbox.messages[0].id, message.id);
  assert.equal(hash(Buffer.from(await (await post(rotated, "suprowire_get_file", get)).arrayBuffer())), hash(bytes));
});
