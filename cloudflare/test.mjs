import { binary, readBody, TransferQueue } from "./http.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";
import { createHash, randomBytes, randomUUID } from "node:crypto";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Miniflare, convertV4MiniflareOptions } from "miniflare";

const token = () => randomBytes(32).toString("base64url");
const hash = data => createHash("sha256").update(data).digest("hex");
const header = data => Buffer.from(JSON.stringify(data)).toString("base64url");
const host = "mail.test";
const url = "https://" + host;
const base = url + "/v1/";
// Every 3.0 client reports its version. Older ones get upgrade_required.
const version = JSON.parse(await readFile(new URL("../integrations/claude/suprowire/.claude-plugin/plugin.json", import.meta.url))).version;
const auth = key => ({ authorization: "Bearer " + key, "suprowire-version": version });

test("a slow Cloud body leaves one slot free and ready transfers still serialize", { timeout: 2000 }, async () => {
  const transfers = new TransferQueue(2);
  const slowBody = Promise.withResolvers();
  const finishing = Promise.withResolvers();
  const processing = Promise.withResolvers();
  const order = [];
  const first = transfers.run(() => slowBody.promise, body => order.push(body));
  const second = transfers.run(() => "ready", async body => {
    order.push(body);
    processing.resolve();
    await finishing.promise;
    throw new Error("storage failure");
  });
  await processing.promise;
  const busy = await transfers.run(() => assert.fail("third body was buffered"), () => assert.fail());
  assert.equal(busy.status, 503);
  assert.equal((await busy.json()).error.code, "busy");
  slowBody.resolve("slow");
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(order, ["ready"]);
  finishing.resolve();
  await assert.rejects(second, /storage failure/);
  await first;
  assert.deepEqual(order, ["ready", "slow"]);
  await assert.rejects(transfers.run(() => { throw new Error("bad body"); }, () => assert.fail()), /bad body/);
  const retry = Promise.withResolvers();
  const waiting = transfers.run(() => retry.promise, body => body);
  assert.equal(await transfers.run(() => "other", body => body), "other");
  retry.resolve("again");
  assert.equal(await waiting, "again");
});

test("stalled request bodies release the reader at the deadline", { timeout: 2000 }, async () => {
  for (const type of [binary, "application/json"]) {
    let cancelled = false;
    const body = new ReadableStream({
      start(controller) { controller.enqueue(new Uint8Array([1])); },
      cancel() { cancelled = true; return new Promise(() => {}); },
    });
    const req = new Request(base, { method: "POST", headers: { "content-type": type }, body, duplex: "half" });
    await assert.rejects(readBody(req, type, 16, 5), error => error instanceof Response && error.status === 408);
    assert.ok(cancelled);
    assert.equal(req.body.locked, false);
  }
});

function start(dir, owner, proof, { managed = false, legacy = false, counters = false, probe = false, direct } = {}) {
  const options = convertV4MiniflareOptions({
    cf: false, name: "test",
    modules: [
      ...(managed || legacy || counters || probe || direct ? [{ type: "ESModule", path: "mailbox-test.mjs", contents: `
        export { default } from "./worker.mjs";
        import { Mailbox as Base } from "./worker.mjs";
        export class Mailbox extends Base {
          constructor(ctx, env) {
            ${legacy ? 'ctx.storage.sql.exec("ALTER TABLE agents DROP COLUMN creation_type");' : ""}
            super(ctx, env, ${managed});
            this.directRecipient = ${direct};
            if (this.directRecipient) this.managed = true;
          }
          async fetch(req) {
            if (!${probe} || !req.url.endsWith("/v1/probe")) return super.fetch(req);
            // Exercise the hosted owner lookup. Age or invalidate the attachment
            // in the test object without changing the server's clock or keys.
            const { namespace, address, age, invalidate, inspect, draft } = await req.json();
            if (draft) return Response.json(this.ctx.storage.sql.exec(
              "SELECT (SELECT count(*) FROM images WHERE id=?) AS images, (SELECT count(*) FROM file_parts WHERE image_id=?) AS parts",
              draft, draft).one());
            const socket = this.ctx.getWebSockets(namespace + "/" + address).find(ws => ws.readyState === WebSocket.OPEN);
            if (socket && inspect) {
              const info = socket.deserializeAttachment();
              return Response.json({ tags: this.ctx.getTags(socket), legacy: typeof info === "string",
                activityInfo: info?.activityInfo === true, state: info?.state });
            }
            if (socket && (age !== undefined || invalidate)) {
              const info = socket.deserializeAttachment();
              if (invalidate) info.events = "0".repeat(64);
              else if (age === null) delete info.at; // Accepted before sockets kept a time.
              else info.at = Date.now() - age;
              socket.serializeAttachment(info);
            }
            return Response.json(this.receiverActivity(namespace, address));
          }
          checkResult(result, route) {
            // A hosted hook can add counts to a non-directory response.
            if (${counters} && (route === "register" || result.notify)) {
              result.data.agents = 1;
              result.data.contacts = 1;
            }
            return result;
          }
        }
      ` }] : []),
      { type: "ESModule", path: "worker.mjs" },
      { type: "ESModule", path: "http.mjs" },
      { type: "ESModule", path: "pkg/core.js" },
      { type: "CompiledWasm", path: "pkg/core_bg.wasm" },
    ],
    compatibilityDate: "2026-09-01",
    durableObjects: { MAILBOX: { className: "Mailbox", useSQLite: true } },
    bindings: { HOST: host, REVISION: "local", ...(proof ? { CLAIM_SHA256: hash(proof) } :
      { OWNER: "alice", NAMESPACE: "private", OWNER_SHA256: hash(owner) }) },
  });
  return new Miniflare({ ...options, isolatedResourcePersistencePath: dir, resourcePersistencePath: dir });
}

test("legacy mailboxes backfill creation types once and preserve renamed addresses", { timeout: 30000 }, async t => {
  const dir = await mkdtemp(join(tmpdir(), "suprowire-creation-"));
  const owner = token(), a = token(), b = token();
  let worker = start(dir, owner);
  t.after(async () => { await worker.dispose(); await rm(dir, { recursive: true, force: true }); });
  const call = async (key, action, args = {}, expected = 200) => {
    const res = await worker.dispatchFetch(base + action, {
      method: "POST", headers: { ...auth(key), "content-type": "application/json" }, body: JSON.stringify(args),
    });
    assert.equal(res.status, expected, action);
    return res.json();
  };
  const register = { name: "codex-123456789a", token: a };
  await call(owner, "register", register, 400);
  await call(owner, "register", { ...register, creation_type: "unknown" }, 400);
  await call(owner, "register", { ...register, creation_type: "manual" });
  await call(owner, "register", { name: "code", token: b, creation_type: "manual" });
  assert.equal((await call(a, "me")).creation_type, "manual");
  await worker.dispose();

  // Recreate the pre-upgrade agents table before invoking the real constructor.
  worker = start(dir, owner, null, { legacy: true });
  const identity = await call(a, "suprowire_identity");
  assert.equal(identity.creation_type, "generated");
  assert.deepEqual(identity.contacts, [{ agent: "alice/private/code", state: "offline" }]);
  assert.equal((await call(b, "me")).creation_type, "manual");
  await call(owner, "rename_agent", { agent: identity.agent, agent_id: identity.agent_id, new_name: "app" });
  await worker.dispose();
  worker = start(dir, owner);
  const row = (await call(owner, "agents")).agents.find(r => r.agent === "alice/private/app");
  assert.equal(row.creation_type, "generated");
});

test("managed mailboxes ignore both self-hosted owner bootstrap methods", { timeout: 30000 }, async t => {
  const owner = token(), proof = token();
  for (const [action, key, args] of [
    ["me", owner, {}],
    ["claim", proof, { owner: "alice", namespace: "private", token: owner }],
  ]) {
    const dir = await mkdtemp(join(tmpdir(), "suprowire-managed-"));
    const worker = start(dir, owner, action === "claim" ? proof : null, { managed: true });
    t.after(async () => { await worker.dispose(); await rm(dir, { recursive: true, force: true }); });
    assert.equal((await worker.dispatchFetch(url + "/health")).status, 200);
    const response = await worker.dispatchFetch(base + action, {
      method: "POST", headers: { ...auth(key), "content-type": "application/json" }, body: JSON.stringify(args),
    });
    assert.equal(response.status, 401, action);
  }
});

test("managed mailboxes report the version only for matching live receivers", { timeout: 30000 }, async t => {
  const dir = await mkdtemp(join(tmpdir(), "suprowire-receivers-"));
  const owner = token(), current = token(), old = token();
  // Seed the synthetic mailbox using only the ordinary self-hosted API.
  let worker = start(dir, owner, null, { probe: true });
  t.after(async () => { await worker.dispose(); await rm(dir, { recursive: true, force: true }); });
  const call = async (action, data = {}, key = owner) => {
    const response = await worker.dispatchFetch(base + action, {
      method: "POST", headers: { ...auth(key), "content-type": "application/json" }, body: JSON.stringify(data),
    });
    assert.equal(response.status, 200);
    return response.json();
  };
  await call("register", { creation_type: "manual", name: "current", token: current });
  await call("register", { creation_type: "manual", name: "old", token: old });
  const open = (key, reported, activity) => worker.dispatchFetch(base + "events", { headers: {
    authorization: "Bearer " + key, upgrade: "websocket", ...(reported && { "suprowire-version": reported }),
    ...(activity && { "suprowire-activity": "1" }),
  } });
  const connect = async (key, reported, activity) => {
    const { webSocket } = await open(key, reported, activity);
    webSocket.accept();
    return webSocket;
  };
  const inspect = () => call("probe", { namespace: "private", address: "alice/private/old", inspect: true });
  const disconnect = ws => new Promise(resolve => {
    ws.addEventListener("close", resolve, { once: true });
    ws.close();
  });
  const unmanaged = await connect(old, version);
  assert.deepEqual((await inspect()).tags, ["private/alice/private/old"]);
  await disconnect(unmanaged);
  await worker.dispose();
  worker = start(dir, token(), null, { managed: true, probe: true });
  const deployed = (await (await worker.dispatchFetch(url + "/health")).json()).version;
  const a = await connect(current, deployed), b = await connect(old, "3.999.0");
  const { agents } = await call("agents");
  assert.equal(agents.length, 2);
  assert.ok(agents.every(agent => agent.state === "online"));
  assert.equal(agents.find(agent => agent.agent === "alice/private/current").receiver_version, deployed);
  assert.equal(agents.find(agent => agent.agent === "alice/private/old").receiver_version, undefined);
  assert.deepEqual((await call("suprowire_identity", {}, old)).contacts,
    [{ agent: "alice/private/current", state: "online" }]);
  assert.deepEqual(await inspect(), { tags: ["private/alice/private/old"], legacy: true, activityInfo: false });
  a.close();
  await disconnect(b);
  // A client older than 3.0, or one that names no version, must update first.
  // A header value is printable ASCII without surrounding spaces.
  const cases = JSON.parse(await readFile(new URL("../src/client-versions.json", import.meta.url)));
  const sendable = v => v === null || (/^[\x20-\x7e]*$/.test(v) && v === v.trim());
  for (const reported of cases.refused.filter(sendable)) {
    const refused = await open(old, reported ?? undefined);
    assert.equal(refused.status, 426, reported);
    assert.equal((await refused.json()).error.code, "upgrade_required");
  }
  for (const reported of cases.supported) await disconnect(await connect(old, reported));
  for (const [reported, activity] of [["3.0.0", false], ["3.1.0", true], ["10.0.0", false]]) {
    const ws = await connect(old, reported, activity);
    assert.equal((await inspect()).legacy, !activity, reported);
    await disconnect(ws);
  }
});

test("activity stays on one live event socket, scoped to owner or authorized contacts", { timeout: 30000 }, async t => {
  const dir = await mkdtemp(join(tmpdir(), "suprowire-activity-"));
  const owner = token(), a = token(), sibling = token(), bob = token(), peer = token();
  const worker = start(dir, owner, null, { probe: true });
  t.after(async () => { await worker.dispose(); await rm(dir, { recursive: true, force: true }); });
  const call = async (key, action, args = {}) => {
    const response = await worker.dispatchFetch(base + action, {
      method: "POST", headers: { ...auth(key), "content-type": "application/json" }, body: JSON.stringify(args),
    });
    assert.equal(response.status, 200, action);
    return response.json();
  };
  await call(owner, "register", { creation_type: "manual", name: "code", visibility: "namespace", token: a });
  await call(owner, "register", { creation_type: "manual", name: "other", token: sibling });
  const { invitation } = await call(owner, "invite", { owner: "bob" });
  await call(invitation, "enroll", { namespace: "private", owner: "bob", token: bob });
  await call(bob, "register", { creation_type: "manual", name: "watch", visibility: "namespace", token: peer });

  const address = "alice/private/code";
  const mine = async () => (await call(owner, "agents")).agents.find(row => row.agent === address);
  const probe = args => call(owner, "probe", { namespace: "private", address, ...args });
  const event = (ws, type) => new Promise(resolve => ws.addEventListener(type, resolve, { once: true }));
  const connect = async (route = "events", flag = "1", info) => {
    const res = await worker.dispatchFetch(base + route, { headers: {
      ...auth(route === "events" ? a : peer), upgrade: "websocket", "suprowire-activity": flag,
      ...(info && { "suprowire-activity-info": info }),
    } });
    assert.equal(res.status, 101);
    const ws = res.webSocket;
    const ready = route === "events" && event(ws, "message");
    ws.accept();
    if (ready) assert.deepEqual(JSON.parse((await ready).data), flag !== "1" ? { type: "ready" } :
      { type: "ready", activity: 1, activity_sleeping: 1, ...(info === "1" && { activity_info: 1 }) });
    return ws;
  };
  const rpc = await connect("rpc");
  const check = (row, expected) => {
    assert.equal(row.activity, expected);
    assert.equal(row.activity_reason, undefined);
    if (!expected) assert.equal(row.activity_ttl, undefined);
    else assert.ok(Number.isInteger(row.activity_ttl) && row.activity_ttl >= 1 && row.activity_ttl <= 45);
  };
  const contacts = async (expected, state = "online") => {
    const reply = event(rpc, "message");
    rpc.send(JSON.stringify({ action: "suprowire_identity", args: {} }));
    for (const data of [JSON.parse((await reply).data).data, await call(peer, "suprowire_identity")]) {
      if (!state) assert.deepEqual(data.contacts, []);
      else {
        assert.equal(data.contacts.length, 1);
        const [row] = data.contacts;
        check(row, expected);
        const { activity, activity_ttl, ...rest } = row;
        assert.deepEqual(rest, { agent: address, state });
      }
    }
  };
  let receiver = await connect();
  const publish = async (state, audience) => {
    receiver.send(JSON.stringify({ type: "activity", state, audience }));
    const stored = state === "unknown" ? undefined : state;
    const expected = ["off", "unavailable"].includes(state) ? undefined : stored;
    // The test HTTP request can race the inbound WebSocket frame.
    for (let i = 0; i < 30 && (await probe({ inspect: true })).state !== stored; i++)
      await new Promise(resolve => setTimeout(resolve, 10));
    assert.equal((await probe({ inspect: true })).state, stored);
    check(await probe(), expected);
    check(await mine(), expected);
  };

  check(await mine(), undefined);
  await publish("working", "owner");
  await contacts(undefined);
  // Even the same username on another socket is not an authenticated owner.
  check((await call(sibling, "suprowire_identity")).contacts[0], undefined);
  assert.deepEqual(await probe({ namespace: "other" }), {});
  await publish("waiting", "contacts");
  await contacts("waiting");
  await call(owner, "visibility", { name: "code", visibility: "private" });
  await contacts(undefined, null);
  await call(owner, "visibility", { name: "code", visibility: "namespace" });
  await contacts("waiting");
  assert.deepEqual(await probe({ age: 44500 }), { activity: "waiting", activity_ttl: 1 });
  assert.deepEqual(await probe({ age: 45000 }), {});
  await contacts(undefined);
  check(await mine(), undefined);
  await publish("problem", "contacts");
  await contacts("problem");
  await publish("idle", "owner");
  await contacts(undefined);
  await publish("unknown", "contacts");
  assert.deepEqual(await probe(), {});
  const hint = event(receiver, "message");
  await call(peer, "suprowire_send", { to: address, body: "Ready?", idempotency_key: "activity-test" });
  assert.equal((await hint).data, '{"type":"inbox"}');
  await publish("waiting", "contacts");
  const closed = event(receiver, "close");
  receiver.close();
  await closed;
  await contacts(undefined, "offline");
  assert.deepEqual(await probe(), {});
  receiver = await connect();
  check(await mine(), undefined);
  await publish("working", "contacts");
  assert.deepEqual(await probe({ invalidate: true }), {});
  await contacts(undefined, "offline");
  const revoked = event(receiver, "close");
  receiver.send('{"type":"activity","state":"idle","audience":"contacts"}');
  assert.equal((await revoked).code, 1008);

  const valid = '{"type":"activity","state":"idle","audience":"owner"}';
  // Clears cost the same as reports. Overflow closes this connection before
  // an extra subscriber lookup. Reconnecting starts with a fresh budget.
  receiver = await connect();
  for (let i = 0; i < 3; i++) {
    await publish("working", "contacts");
    await publish("unknown", "owner");
  }
  const limited = event(receiver, "close");
  receiver.send(valid);
  assert.equal((await limited).code, 1008);
  await contacts(undefined, "offline");
  receiver = await connect();
  await publish("sleeping", "owner");
  await contacts(undefined);
  await publish("sleeping", "contacts");
  await contacts("sleeping");
  assert.deepEqual(await probe({ age: 45000 }), {});
  await contacts(undefined);
  await publish("idle", "owner");
  const done = event(receiver, "close");
  receiver.close();
  await done;
  // Both the observation and its clearing have to preserve negotiation.
  // No diagnostic state may appear in agents, receiverActivity or contacts.
  receiver = await connect("events", "1", "1");
  await publish("working", "contacts");
  await contacts("working");
  for (const [state, audience] of [["off", "owner"], ["unknown", "contacts"],
    ["unavailable", "contacts"], ["unavailable", "owner"]]) {
    await publish(state, audience);
    assert.equal((await probe({ inspect: true })).activityInfo, true);
    assert.deepEqual(await probe(), {});
    await contacts(undefined);
  }
  await publish("idle", "contacts");
  await contacts("idle");
  const finished = event(receiver, "close");
  receiver.close();
  await finished;
  for (const [frame, flag = "1", code = 1008, info] of [
    [valid, "0"], [valid, "2"], ["not JSON"], [Buffer.from(valid)], ["x".repeat(1025), "1", 1009],
    [valid.replace("idle", "off")], [valid.replace("idle", "unavailable")],
    [valid.replace("idle", "unavailable"), "0", 1008, "1"],
    [valid.replace("idle", "unavailable"), "1", 1008, "1, 1"],
    [valid.replace("idle", "off").replace("owner", "contacts"), "1", 1008, "1"],
    [valid.replace("idle", "unavailable").replace("}", ',"reason":"text"}'), "1", 1008, "1"],
    [valid.replace("owner", "everyone")], [valid.replace("idle", "free text")],
    [valid.replace("activity", "other")], [valid.replace(',"audience":"owner"', '')],
    [valid.replace("}", ',"agent":"bob/private/watch"}')], [valid.replace("}", ',"state":"working"}')],
    [valid.replace("}", ',"audi\\u0065nce":"contacts"}')],
  ]) {
    const ws = await connect("events", flag, info);
    const rejected = event(ws, "close");
    ws.send(frame);
    assert.equal((await rejected).code, code);
  }
  rpc.close();
});

test("a restarted receiver replaces only its own silent socket", { timeout: 30000 }, async t => {
  const dir = await mkdtemp(join(tmpdir(), "suprowire-takeover-"));
  const owner = token(), a = token(), peer = token();
  const worker = start(dir, owner, null, { probe: true });
  t.after(async () => { await worker.dispose(); await rm(dir, { recursive: true, force: true }); });
  const call = async (key, action, args = {}) => {
    const response = await worker.dispatchFetch(base + action, {
      method: "POST", headers: { ...auth(key), "content-type": "application/json" }, body: JSON.stringify(args),
    });
    assert.equal(response.status, 200, action);
    return response.json();
  };
  await call(owner, "register", { creation_type: "manual", name: "code", token: a });
  await call(owner, "register", { creation_type: "manual", name: "watch", token: peer });
  const address = "alice/private/code";
  const probe = args => call(owner, "probe", { namespace: "private", address, ...args });
  const contact = async () => (await call(peer, "suprowire_identity")).contacts[0];
  const event = (ws, type) => new Promise(resolve => ws.addEventListener(type, resolve, { once: true }));
  const open = (pairing, activity = "1") => worker.dispatchFetch(base + "events", { headers: {
    ...auth(a), upgrade: "websocket", "suprowire-client": "codex", "suprowire-activity": activity,
    ...(pairing && { "suprowire-pairing": pairing }),
  } });
  const connect = async (...args) => {
    const res = await open(...args);
    assert.equal(res.status, 101);
    const ws = res.webSocket;
    const ready = event(ws, "message");
    ws.accept();
    assert.equal(JSON.parse((await ready).data).type, "ready");
    return ws;
  };
  const refused = async (...args) => {
    const res = await open(...args);
    assert.equal(res.status, 409);
    assert.equal((await res.json()).error.code, "already_connected");
  };
  const report = async (ws, state) => {
    ws.send(JSON.stringify({ type: "activity", state, audience: "contacts" }));
    for (let i = 0; i < 30 && (await probe({ inspect: true })).state !== state; i++)
      await new Promise(resolve => setTimeout(resolve, 10));
    assert.equal((await probe({ inspect: true })).state, state);
  };
  const pairing = hash(token());

  const old = await connect(pairing);
  const stale = [];
  old.addEventListener("message", message => stale.push(message.data));
  await probe({ age: 60000 });
  await refused(hash(token()));
  await refused();
  await refused("invalid");
  const replaced = event(old, "close");
  const current = await connect(pairing);

  // Late frames and the close handshake of the old socket change nothing.
  try { old.send('{"type":"activity","state":"problem","audience":"contacts"}'); } catch { /* already closed */ }
  try { old.close(); } catch { /* already closed */ }
  await report(current, "working");
  assert.equal((await contact()).activity, "working");
  assert.equal((await contact()).state, "online");
  const hint = event(current, "message");
  await call(peer, "suprowire_send", { to: address, body: "Ready?", idempotency_key: "takeover-test" });
  assert.equal((await hint).data, '{"type":"inbox"}');

  // A receiver that connected or reported recently is alive. A copied profile
  // must not make two of them replace each other in a loop.
  await refused(pairing);
  await probe({ age: 59000 });
  await refused(pairing);
  await probe({ age: 60000 });
  await report(current, "idle");
  await refused(pairing);
  // Reports only delay the replacement.
  await probe({ age: 60000 });
  const gone = event(current, "close");
  const last = await connect(pairing);
  await refused(pairing);
  const closed = event(last, "close");
  last.close();
  await closed;

  // The server also knows the pairing of a socket accepted by an earlier version.
  const earlier = await connect(pairing);
  await probe({ age: null });
  await refused(hash(token()));
  const upgraded = event(earlier, "close");
  const latest = await connect(pairing);
  const finished = event(latest, "close");
  latest.close();
  await finished;

  // A socket without a pairing, or without activity, never gives way.
  const other = hash(token());
  for (const args of [[undefined], [other, "0"]]) {
    const ws = await connect(...args);
    if (!args[1]) await probe({ age: 60000 });
    await refused(other);
    const done = event(ws, "close");
    ws.close();
    await done;
  }
  for (const { code } of await Promise.all([replaced, gone, upgraded])) assert.equal(code, 1008);
  assert.deepEqual(stale, []);
});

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
  await call(owner, "register", { creation_type: "manual", name: "one", token: a });
  await call(owner, "register", { creation_type: "manual", name: "two", token: b });
  await call(a, "agents", {}, 401);
  assert.deepEqual((await call(a, "suprowire_identity")).contacts, [{ agent: "alice/private/two", state: "offline" }]);
  const invite = await call(owner, "invite", { owner: "bob" });
  const bob = token();
  const membership = {namespace: "private", owner: "bob", token: bob};
  await call(null, "enroll", { invitation: invite.invitation, token: bob }, 401);
  await call(invite.invitation, "enroll", { ...membership, owner: "eve" }, 403);
  await call(invite.invitation, "enroll", { ...membership, namespace: "other" }, 403);
  assert.equal((await call(invite.invitation, "enroll", membership)).role, "member");
  await call(invite.invitation, "enroll", membership, 403);
  await call(invite.invitation, "enroll", { ...membership, token: token() }, 403);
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
  const send = { to: "alice/private/two", body: "Ahoj", subject: "Přenos", attachment_ids: [attachment.id],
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
  const receipt = { message_id: message.id };
  const lookup = () => call(a, "suprowire_delivery", receipt);
  assert.equal((await lookup()).delivered_at, null);
  await call(a, "suprowire_delivered", receipt, 404);
  await call(b, "suprowire_delivery", receipt, 404);
  const handed = await call(b, "suprowire_delivered", receipt);
  assert.ok(handed.delivered_at);
  assert.deepEqual(handed, await call(b, "suprowire_delivered", receipt));
  const pending = await call(a, "suprowire_delivery", { to: "two" });
  assert.equal(pending.created_at, message.created_at);
  assert.equal(pending.delivered_at, handed.delivered_at);
  assert.equal(pending.read_at, null);
  assert.equal(pending.reply_in_thread_at, null);
  const response = await call(b, "suprowire_reply", { thread_id: message.thread_id, body: "OK", idempotency_key: "reply-001" });
  assert.equal(response.message.previous_message_id, message.id);
  assert.equal((await lookup()).reply_in_thread_at, response.message.created_at);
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
  assert.equal(inbox.messages[0].delivered_at, handed.delivered_at);
  assert.equal(inbox.messages[0].id, message.id);
  assert.equal(hash(Buffer.from(await (await post(rotated, "suprowire_get_file", get)).arrayBuffer())), hash(bytes));
  const { agent_id } = (await call(owner, "agents")).agents.find(row => row.agent === "alice/private/one");
  const deletion = { name: "one", agent_id };
  await call(bob, "delete_agent", deletion, 404);
  assert.equal((await call(owner, "delete_agent", deletion)).changed, true);
  const fresh = token();
  await call(owner, "register", { creation_type: "manual", name: "one", token: fresh });
  assert.equal((await call(owner, "delete_agent", deletion)).changed, false);
  assert.deepEqual((await call(fresh, "suprowire_inbox")).messages, []);
  await call(fresh, "suprowire_get_file", get, 404);
  await call(fresh, "suprowire_get_image", readImage, 404);
  await call(rotated, "suprowire_reply", { thread_id: message.thread_id, body: "Old thread", idempotency_key: "old-target" }, 404);
  const preservedFile = await post(rotated, "suprowire_get_file", get);
  assert.equal(preservedFile.status, 200);
  assert.equal(hash(Buffer.from(await preservedFile.arrayBuffer())), hash(bytes));

  const secondOwner = token(), sender = token(), peer = token();
  const { namespace_id } = await call(owner, "create_namespace", { namespace: "archive", token: secondOwner });
  const target = { namespace: "archive", namespace_id };
  await call(secondOwner, "register", { creation_type: "manual", name: "one", token: sender });
  await call(secondOwner, "register", { creation_type: "manual", name: "two", token: peer });
  const chunked = await (await upload(sender, Buffer.alloc(1024 * 1024, 7))).json();
  const archived = await call(sender, "suprowire_send", { ...send, to: "alice/archive/two", attachment_ids: [chunked.attachment.id] });
  await call(peer, "suprowire_delivered", { message_id: archived.message.id });
  const waitForClose = async route => {
    const { webSocket } = await worker.dispatchFetch(base + route, { headers: {
      ...auth(peer), upgrade: "websocket", "suprowire-activity": "1",
    } });
    const closed = new Promise(resolve => webSocket.addEventListener("close", resolve, { once: true }));
    webSocket.accept();
    return { closed };
  };
  const sockets = await Promise.all(["events", "rpc"].map(waitForClose));
  await call(secondOwner, "delete_namespace", target, 403);
  assert.equal((await call(owner, "delete_namespace", target)).changed, true);
  for (const socket of sockets) assert.equal((await socket.closed).code, 1008);
  await call(peer, "me", {}, 410);
  await call(secondOwner, "me", {}, 410);
  assert.equal((await call(rotated, "suprowire_inbox")).messages[0].id, message.id);
  await worker.dispose();
  worker = start(dir, replacement);
  const again = await call(owner, "create_namespace", { namespace: "archive", token: token() });
  assert.notEqual(again.namespace_id, namespace_id);
  assert.equal((await call(owner, "delete_namespace", target)).changed, false);
  assert.equal((await call(owner, "namespaces")).namespaces.length, 2);
});

test("empty installation, delegated administration and bidirectional WebSocket messages", { timeout: 30000 }, async t => {
  const dir = await mkdtemp(join(tmpdir(), "suprowire-init-"));
  const proof = token(), owner = token(), user = token(), client = token(), reviewer = token();
  const expired = token();
  let worker = start(dir, null, expired);
  t.after(async () => { await worker.dispose(); await rm(dir, { recursive: true, force: true }); });
  const call = async (key, action, args = {}, expected = 200) => {
    const res = await worker.dispatchFetch(base + action, {
      method: "POST", headers: { ...auth(key), "content-type": "application/json" }, body: JSON.stringify(args),
    });
    const data = await res.json();
    assert.equal(res.status, expected, action + " " + (data.error?.code ?? res.status));
    return data;
  };
  const args = { owner: "alice", namespace: "shop", token: owner };
  await call(token(), "claim", args, 401);
  await worker.dispose();
  worker = start(dir, null, proof, { counters: true });
  await call(expired, "claim", args, 401);
  assert.equal((await call(proof, "claim", args)).server_admin, true);
  assert.equal((await call(proof, "claim", args)).server_admin, true);
  await call(proof, "claim", { ...args, token: token() }, 401);
  const invite = await call(owner, "invite", { owner: "bob" });
  await call(invite.invitation, "enroll", { namespace: "shop", owner: "bob", token: user });
  await call(user, "members", {}, 403);
  await call(owner, "set_role", { owner: "bob", role: "admin" });
  assert.equal((await call(user, "members")).members.length, 2);
  await call(user, "namespaces", {}, 403);
  await call(owner, "server_role", { owner: "bob", enabled: true });
  await call(user, "create_namespace", { namespace: "studio", token: token() });
  assert.equal((await call(owner, "namespaces")).namespaces.length, 2);
  await call(owner, "server_role", { owner: "bob", enabled: false });
  await call(user, "namespaces", {}, 403);
  await call(owner, "register", { creation_type: "manual", name: "code", visibility: "namespace", token: client });
  await call(user, "register", { creation_type: "manual", name: "review", visibility: "namespace", token: reviewer });
  const connect = async key => {
    const res = await worker.dispatchFetch(base + "rpc", { headers: { ...auth(key), upgrade: "websocket" } });
    assert.equal(res.status, 101);
    const ws = res.webSocket;
    ws.accept();
    return {
      async call(action, args = {}) {
        const received = new Promise(resolve => ws.addEventListener("message", resolve, { once: true }));
        ws.send(JSON.stringify({ action, args }));
        return JSON.parse((await received).data);
      },
      close: () => ws.close(),
    };
  };
  const a = await connect(client), b = await connect(reviewer);
  const checkContacts = async expected => {
    const data = await call(client, "suprowire_identity");
    assert.deepEqual(data.contacts, expected);
    assert.deepEqual(await a.call("suprowire_identity"), { data });
  };
  // An RPC socket alone is not a receiver. Visibility still applies to live agents.
  // Contacts learn whether a chat is Codex or Claude, never its computer.
  const offline = [{ agent: "bob/shop/review", client: "codex", state: "offline" }];
  const online = [{ agent: "bob/shop/review", client: "codex", state: "online" }];
  await checkContacts([{ agent: "bob/shop/review", state: "offline" }]);
  const computer = "0123456789abcdef0123456789abcdef";
  const { webSocket } = await worker.dispatchFetch(base + "events", { headers: {
    ...auth(reviewer), upgrade: "websocket", "suprowire-client": "codex",
    "suprowire-computer": computer + "." + Buffer.from("Studio Mac").toString("base64url"),
  } });
  const ready = new Promise(resolve => webSocket.addEventListener("message", resolve, { once: true }));
  webSocket.accept();
  assert.deepEqual(JSON.parse((await ready).data), { type: "ready" });
  await checkContacts(online);
  // Only its owner sees, and may rename, the computer that runs the chat.
  const review = async () => (await call(user, "agents")).agents.find(r => r.agent === "bob/shop/review");
  assert.deepEqual((await review()).computer, { id: computer, name: "Studio Mac" });
  assert.deepEqual(await call(user, "rename_computer", { id: computer, name: " Work\nMac " }),
    { computer: { id: computer, name: "Work Mac" }, changed: true });
  assert.deepEqual((await review()).computer, { id: computer, name: "Work Mac" });
  await call(client, "rename_computer", { id: computer, name: "x" }, 401);
  await call(user, "visibility", { name: "review", visibility: "private" });
  await checkContacts([]);
  await call(user, "visibility", { name: "review", visibility: "namespace" });
  await checkContacts(online);
  const hint = new Promise(resolve => webSocket.addEventListener("message", resolve, { once: true }));
  const returnId = randomUUID();
  const { data: sent } = await a.call("suprowire_send", {
    return_id: returnId, to: "bob/shop/review", subject: "Review", body: "Ready?", idempotency_key: "test-ws-01",
  });
  assert.equal(sent.contacts, 1);
  assert.deepEqual(JSON.parse((await hint).data), { type: "inbox" });
  const closed = new Promise(resolve => webSocket.addEventListener("close", resolve, { once: true }));
  webSocket.close();
  await closed;
  await checkContacts(offline);
  const message = (await b.call("suprowire_inbox")).data.messages[0];
  assert.equal(message.id, sent.message.id);
  assert.equal(message.return_id, undefined);
  assert.equal(sent.message.return_id, undefined);
  assert.equal((await b.call("invite", { owner: "oscar" })).status, 400);
  const reply = (await b.call("suprowire_reply", {
    thread_id: message.thread_id, body: "Yes", idempotency_key: "test-ws-02",
  })).data.message;
  assert.equal(reply.return_id, undefined);
  const returned = (await a.call("suprowire_inbox")).data.messages[0];
  assert.equal(returned.id, reply.id);
  assert.equal(returned.return_id, returnId);
  await b.call("suprowire_acknowledge", { message_id: message.id });
  const { agent_id } = (await call(user, "agents")).agents[0];
  await call(owner, "delete_agent", { name: "review", agent_id }, 404);
  await call(reviewer, "delete_agent", { name: "review", agent_id }, 401);
  await call(user, "delete_agent", { name: "review", agent_id });
  await checkContacts([]);
  assert.equal((await b.call("suprowire_inbox")).status, 410);
  a.close(); b.close();
  await worker.dispose();
  worker = start(dir, null, token());
  assert.equal((await call(owner, "me")).server_admin, true);
  await call(proof, "claim", { ...args, token: token() }, 401);
});

test("deleting an address drops only its unshared file chunks", async t => {
  const dir = await mkdtemp(join(tmpdir(), "suprowire-drafts-"));
  const owner = token(), agent = token(), peer = token();
  const worker = start(dir, owner, undefined, { probe: true });
  t.after(async () => { await worker.dispose(); await rm(dir, { recursive: true, force: true }); });
  const call = async (key, action, data = {}, status = 200) => {
    const response = await worker.dispatchFetch(base + action, {
      method: "POST", headers: { ...auth(key), "content-type": "application/json" },
      body: JSON.stringify(data),
    });
    const result = await response.json();
    assert.equal(response.status, status, action + " " + (result.error?.code ?? ""));
    return result;
  };
  await call(owner, "register", { creation_type: "manual", name: "code", token: agent });
  await call(owner, "register", { creation_type: "manual", name: "peer", token: peer });
  const upload = async () => {
    const response = await worker.dispatchFetch(base + "suprowire_upload_file", {
      method: "POST", body: new Uint8Array(1024 * 1024 + 1), duplex: "half",
      headers: { ...auth(peer), "content-type": "application/octet-stream",
        "suprowire-attachment": header({ filename: "draft.txt", idempotency_key: randomUUID() }) },
    });
    assert.equal(response.status, 200);
    return (await response.json()).attachment.id;
  };
  const shared = await upload(), draft = await upload();
  await call(peer, "suprowire_send", { to: "code", body: "Test", attachment_ids: [shared], idempotency_key: randomUUID() });
  const inspect = id => call(owner, "probe", { draft: id });
  const original = await inspect(shared);
  assert.ok(original.parts > 0 && original.images === 1);
  assert.deepEqual(await inspect(draft), original);
  const { agent_id } = (await call(owner, "agents")).agents.find(row => row.agent === "alice/private/peer");
  await call(owner, "delete_agent", { name: "peer", agent_id });
  assert.deepEqual(await inspect(draft), { images: 0, parts: 0 });
  assert.deepEqual(await inspect(shared), original);
  assert.equal((await call(peer, "me", {}, 410)).error.code, "agent_deleted");
});

test("device invitation moves one existing address and its socket", { timeout: 30000 }, async t => {
  const dir = await mkdtemp(join(tmpdir(), "suprowire-device-"));
  const owner = token(), previous = token(), next = token(), peer = token();
  const worker = start(dir, owner);
  t.after(async () => { await worker.dispose(); await rm(dir, { recursive: true, force: true }); });
  const call = async (key, action, args = {}, expected = 200) => {
    const res = await worker.dispatchFetch(base + action, {
      method: "POST", headers: { ...auth(key), "content-type": "application/json" }, body: JSON.stringify(args),
    });
    const data = await res.json();
    assert.equal(res.status, expected, action + " " + (data.error?.code ?? res.status));
    return data;
  };
  const page = await worker.dispatchFetch(url + "/pair");
  assert.equal(page.status, 200);
  assert.match(await page.text(), /Copy prompt/);
  await call(owner, "register", { creation_type: "generated", name: "review", token: previous });
  await call(owner, "register", { creation_type: "manual", name: "code", token: peer });
  const review = async () => (await call(owner, "agents")).agents.find(a => a.agent === "alice/private/review");
  assert.equal((await review()).state, "registered");
  const sent = await call(peer, "suprowire_send", { to: "review", body: "Ready?", idempotency_key: "device-test-01" });
  assert.equal(sent.message.subject, "Ready?");
  const chat = token();
  const socket = await worker.dispatchFetch(base + "events", { headers: {
    ...auth(previous), upgrade: "websocket", "suprowire-client": "codex", "suprowire-pairing": hash(chat),
  } });
  assert.equal(socket.status, 101);
  socket.webSocket.accept();
  const closed = new Promise(resolve => socket.webSocket.addEventListener("close", resolve, { once: true }));
  assert.equal((await review()).state, "online");
  assert.equal((await review()).client, "codex");
  const target = { agent: "alice/private/review" };
  await call(owner, "chat_role", target, 404);
  assert.equal((await call(chat, "confirm_chat")).server_admin, false);
  const { pairing_id } = await call(owner, "chat_role", target);
  await call(chat, "namespaces", {}, 401);
  await call(previous, "chat_role", { ...target, pairing_id, enabled: true }, 401);
  await call(owner, "chat_role", { ...target, pairing_id: "stale", enabled: true }, 409);
  const grant = { ...target, pairing_id, enabled: true };
  await call(owner, "chat_role", grant);
  assert.equal((await call(chat, "me")).server_admin, true);
  await call(chat, "namespaces");
  await call(previous, "namespaces", {}, 401);
  await call(peer, "namespaces", {}, 401);
  await call(chat, "suprowire_inbox", {}, 401);
  await call(owner, "chat_role", { ...grant, enabled: false });
  await call(chat, "namespaces", {}, 401);
  await call(owner, "chat_role", grant);
  const { invitation } = await call(owner, "invite_device", target);
  const scope = { namespace: "private", agent: "alice/private/review" };
  assert.deepEqual(await call(invitation, "check_device", scope), scope);
  const args = { namespace: "private", agent: "alice/private/review", token: next };
  await call(invitation, "redeem_device", { ...args, agent: "alice/private/code" }, 403);
  const claims = await Promise.all([next, token()].map(async key => {
    const res = await worker.dispatchFetch(base + "redeem_device", {
      method: "POST", headers: { ...auth(invitation), "content-type": "application/json" }, body: JSON.stringify({ ...args, token: key }),
    });
    await res.json();
    return { key, status: res.status };
  }));
  assert.deepEqual(claims.map(c => c.status).sort(), [200, 403]);
  await call(invitation, "check_device", scope, 403);
  const active = claims.find(c => c.status === 200).key;
  await closed;
  assert.equal((await review()).state, "registered");
  assert.equal((await review()).creation_type, "generated");
  assert.equal((await call(active, "me")).creation_type, "generated");
  assert.equal((await review()).client, null);
  assert.equal((await call(previous, "me", {}, 410)).error.code, "agent_transferred");
  await call(owner, "chat_role", grant, 404);
  await call(chat, "namespaces", {}, 401);
  await call(active, "namespaces", {}, 401);
  assert.equal((await call(owner, "me")).server_admin, true);
  assert.equal((await call(active, "suprowire_inbox")).messages[0].id, sent.message.id);
  await call(active, "suprowire_reply", { thread_id: sent.message.thread_id, body: "OK", idempotency_key: "device-test-02" });
  assert.equal((await call(peer, "suprowire_inbox")).messages[0].body, "OK");
});

test("direct policy sees exact IDs, shares cursors and notifies the other namespace", { timeout: 30000 }, async t => {
  const dir = await mkdtemp(join(tmpdir(), "suprowire-direct-"));
  const owner = token(), other = token(), a = token(), b = token(), local = token();
  // Deliberately weak policy: the shared core must still reject mismatched
  // targets, plaintext, and a new agent occupying the same address.
  const worker = start(dir, owner, null, { direct: function (digest) {
    return (sender, to, thread) => {
      if (!thread && digest !== this.env.OWNER_SHA256)
        throw JSON.stringify({ status: 403, error: { code: "sender_owner_required", message: "Owner required." } });
      if (typeof sender !== "number") throw new Error("Missing authenticated sender");
      const peer = to === "alice/wrong" ? "alice/review" : to;
      return this.ctx.storage.sql.exec("SELECT id FROM agent_directory WHERE address=? AND deleted=0", peer).one().id;
    };
  } });
  t.after(async () => { await worker.dispose(); await rm(dir, { recursive: true, force: true }); });
  const post = async (key, action, args, status = 200, proof, direct) => {
    const res = await worker.dispatchFetch(base + action, {
      method: "POST", headers: { ...auth(key), "content-type": "application/json",
        ...(direct && { "suprowire-direct": direct }),
        ...(proof && { "suprowire-owner": proof }) }, body: JSON.stringify(args),
    });
    const result = await res.json();
    assert.equal(res.status, status, action + " " + result.error?.code);
    return result;
  };
  const register = (key, name, token) => post(key, "register", { name, token, creation_type: "manual" });
  await post(owner, "create_namespace", { namespace: "default", token: other });
  await register(owner, "code", a);
  await register(other, "review", b);
  await register(other, "local", local);
  const to = "alice/review";
  const plain = { to, body: "test", idempotency_key: randomUUID() };
  await post(local, "suprowire_send", plain);
  assert.equal((await post(a, "suprowire_send", plain, 409, owner)).error.code, "encryption_required");
  await post(a, "suprowire_keys", { to }, 401, "bad");
  await post(a, "suprowire_identity", {}, 401, owner);
  await post(a, "suprowire_keys", { to: "alice/wrong" }, 404, owner);
  await post(a, "suprowire_keys", { to: "bob/review" }, 404, owner);
  await post(a, "suprowire_keys", { to: "alice/default/review" }, 400, owner);
  const from = Buffer.alloc(3200, 1).toString("base64url"), peer = Buffer.alloc(3200, 2).toString("base64url");
  const envelope = (x, y) => ({ sealed_id: randomUUID(), idempotency_key: randomUUID(),
    body: ["sw1", x, y, Buffer.alloc(5700, 4).toString("base64url")].join(".") });
  await post(b, "suprowire_keys", { public_key: peer });
  const info = await post(a, "suprowire_keys", { to, public_key: from }, 200, owner);
  assert.equal(info.peer.public_key, peer);
  const next = ws => new Promise(resolve =>
    ws.addEventListener("message", event => resolve(JSON.parse(event.data)), { once: true }));
  const { webSocket: events } = await worker.dispatchFetch(base + "events", { headers: { ...auth(b), upgrade: "websocket" } });
  const ready = next(events);
  events.accept();
  await ready;
  const thread_id = randomUUID(), return_id = randomUUID();
  const send = { to, ...envelope(from, peer), sealed_thread: thread_id, return_id, subject: "Encrypted message" };
  assert.equal((await post(a, "suprowire_send", send, 403)).error.code, "sender_owner_required");
  const hint = next(events);
  const { message } = await post(a, "suprowire_send", send, 200, owner);
  assert.deepEqual(await hint, { type: "inbox" });
  events.close();
  assert.equal(message.sequence, 2);
  assert.equal(message.sender, "alice/private/code");
  // Every 3.0 receiver reads direct letters, over HTTP and RPC alike.
  const inbox = { after: "1" };
  assert.equal((await post(b, "suprowire_inbox", { limit: 1 })).messages[0].sequence, 1);
  assert.equal((await post(b, "suprowire_inbox", inbox)).messages[0].id, message.id);
  assert.equal((await post(b, "suprowire_thread", { thread_id })).messages[0].id, message.id);
  await post(b, "suprowire_inbox", { ...inbox, sw1: true }, 400);
  assert.equal((await post(a, "suprowire_send", send, 200, owner)).replayed, true);
  const connect = async headers => {
    const { webSocket: socket } = await worker.dispatchFetch(base + "rpc", {
      headers: { ...auth(b), upgrade: "websocket", ...headers },
    });
    socket.accept();
    return { socket, rpc(action, args) {
      const result = next(socket);
      socket.send(JSON.stringify({ action, args }));
      return result;
    } };
  };
  const { rpc, socket } = await connect({ "suprowire-direct": "1" });
  assert.equal((await rpc("suprowire_inbox", inbox)).data.messages[0].id, message.id);
  await post(b, "suprowire_acknowledge", { message_id: message.id });
  assert.equal((await post(b, "suprowire_inbox", inbox)).messages[0].id, message.id);
  assert.equal((await rpc("suprowire_keys", { to: message.sender })).status, 403);
  assert.equal((await rpc("suprowire_keys", { thread_id })).data.peer.public_key, from);
  assert.equal((await rpc("suprowire_delivery", { to: message.sender })).status, 404);
  const response = await rpc("suprowire_reply", { thread_id, ...envelope(peer, from) });
  assert.equal(response.data.message.sequence, 3);
  assert.equal(response.data.message.previous_message_id, message.id);
  assert.equal((await post(a, "suprowire_inbox", {}, 200, null, "1")).messages[0].return_id, return_id);
  assert.ok((await post(a, "suprowire_delivery", { to })).reply_in_thread_at);
  const receipt = await rpc("suprowire_delivery", { to: message.sender });
  assert.equal(receipt.data.message_id, response.data.message.id);
  assert.equal((await rpc("suprowire_keys", { to: message.sender })).status, 403);
  await post(local, "suprowire_delivery", { to: message.sender }, 404);
  await post(owner, "delete_agent", { name: "code", agent_id: info.agent_id });
  await register(owner, "code", token());
  assert.equal((await rpc("suprowire_keys", { thread_id })).status, 404);
  assert.equal((await rpc("suprowire_delivery", { to: message.sender })).status, 404);
  socket.close();
});

test("namespace and address rename keep IDs, sockets, history and default isolation", { timeout: 30000 }, async t => {
  const dir = await mkdtemp(join(tmpdir(), "suprowire-rename-"));
  const owner = token(), a = token(), b = token(), other = token();
  let worker = start(dir, owner);
  t.after(async () => { await worker.dispose(); await rm(dir, { recursive: true, force: true }); });
  const call = async (key, action, args = {}, expected = 200) => {
    const res = await worker.dispatchFetch(base + action, {
      method: "POST", headers: { ...auth(key), "content-type": "application/json" }, body: JSON.stringify(args),
    });
    const data = await res.json();
    assert.equal(res.status, expected, action + " " + (data.error?.code ?? res.status));
    return data;
  };
  const { namespace_id } = await call(owner, "me");
  await call(owner, "register", { creation_type: "manual", name: "code", token: a });
  await call(owner, "register", { creation_type: "manual", name: "qa", token: b });
  const { agent_id } = await call(b, "suprowire_identity");
  const { message } = await call(a, "suprowire_send", {
    to: "alice/private/qa", subject: "Review", body: "Ready?", idempotency_key: "before-rename",
  });
  const { webSocket } = await worker.dispatchFetch(base + "events", { headers: {
    ...auth(b), upgrade: "websocket", "suprowire-activity": "1",
  } });
  const closed = new Promise(resolve => webSocket.addEventListener("close", resolve, { once: true }));
  webSocket.accept();
  const rename = { namespace_id, namespace: "private", new_name: "project" };
  await call(a, "rename_namespace", rename, 401);
  assert.equal((await call(owner, "rename_namespace", rename)).changed, true);
  assert.equal((await closed).code, 1008);
  assert.equal((await call(owner, "rename_namespace", rename)).changed, false);
  const target = { agent_id, agent: "alice/project/qa", new_name: "review" };
  await call(owner, "rename_agent", { ...target, new_name: "code" }, 409);
  assert.equal((await call(owner, "rename_agent", target)).agent, "alice/project/review");
  assert.equal((await call(owner, "rename_agent", target)).changed, false);
  await call(owner, "create_namespace", { namespace: "default", token: other });
  const local = token(), otherPeer = token();
  await call(other, "register", { creation_type: "manual", name: "code", token: local });
  assert.equal((await call(other, "register", { creation_type: "manual", name: "review", token: otherPeer })).agent, "alice/review");
  const send = {to: "alice/review", subject: "QA", body: "Check", idempotency_key: "after-rename"};
  await call(a, "suprowire_send", send, 404);
  await call(local, "suprowire_send", { ...send, to: "alice/project/review" }, 404);
  await call(local, "suprowire_send", send);
  await worker.dispose();
  worker = start(dir, owner);
  const current = await call(b, "suprowire_identity");
  assert.equal(current.namespace_id, namespace_id);
  assert.equal(current.agent_id, agent_id);
  assert.equal(current.agent, "alice/project/review");
  const history = await call(b, "suprowire_thread", {thread_id: message.thread_id});
  assert.equal(history.messages[0].id, message.id);
  assert.deepEqual(history.thread.participants, ["alice/project/code", "alice/project/review"]);
  const reply = await call(b, "suprowire_reply", {thread_id: message.thread_id, body: "OK", idempotency_key: "after-rename"});
  assert.equal(reply.message.sequence, message.sequence + 1);
});

test("server admin restores one disabled membership without reusing keys or moving mail", { timeout: 30000 }, async t => {
  const dir = await mkdtemp(join(tmpdir(), "suprowire-recovery-"));
  const root = token(), shop = token(), bob = token(), guest = token(), code = token(), qa = token();
  let worker = start(dir, root);
  t.after(async () => { await worker.dispose(); await rm(dir, { recursive: true, force: true }); });
  const call = async (key, action, args = {}, expected = 200) => {
    const res = await worker.dispatchFetch(base + action, {
      method: "POST", headers: { ...auth(key), "content-type": "application/json" }, body: JSON.stringify(args),
    });
    const data = await res.json();
    assert.equal(res.status, expected, action + " " + (data.error?.code ?? res.status));
    return data;
  };
  const { namespace_id } = await call(root, "create_namespace", { namespace: "shop", token: shop });
  const scope = { namespace: "shop", owner: "bob" };
  const target = { ...scope, namespace_id };
  const list = async () => (await call(root, "members", { namespace: "shop" })).members.find(m => m.owner === "bob");
  const invitation = (await call(shop, "invite", { owner: "bob" })).invitation;
  assert.equal((await list()).state, "invited");
  await call(root, "recover_member", target, 404);
  await call(invitation, "restore", { ...scope, token: bob }, 403);
  await call(invitation, "enroll", { ...scope, token: bob });
  const other = await call(root, "invite", { owner: "bob" });
  await call(other.invitation, "enroll", { ...scope, namespace: "private", token: guest });
  await call(bob, "register", { creation_type: "manual", name: "qa", token: qa, visibility: "namespace" });
  await call(shop, "register", { creation_type: "manual", name: "code", token: code, visibility: "namespace" });
  const agent = "bob/shop/qa";
  const { message } = await call(code, "suprowire_send", { to: agent, body: "before", idempotency_key: "before-recovery" });
  const { agent_id } = await call(qa, "suprowire_identity");
  const pending = await call(bob, "invite_device", { agent });
  const own = await call(root, "me");
  await call(root, "disable_member", { namespace: "private", owner: "alice", namespace_id: own.namespace_id }, 403);
  await call(root, "recover_member", target, 409);
  await call(root, "disable_member", { ...target, namespace_id: own.namespace_id }, 404);
  await call(shop, "members", { namespace: "private" }, 403);
  for (const action of ["disable_member", "recover_member"]) {
    await call(shop, action, target, 403);
    await call(bob, action, target, 403);
    await call(qa, action, target, 401);
  }
  const sockets = [];
  for (const route of ["events", "rpc"]) {
    const { webSocket: ws } = await worker.dispatchFetch(base + route, { headers: {
      ...auth(qa), upgrade: "websocket", "suprowire-activity": "1",
    } });
    sockets.push(new Promise(resolve => ws.addEventListener("close", resolve, { once: true })));
    ws.accept();
  }
  assert.equal((await call(root, "disable_member", target)).changed, true);
  for (const closed of sockets) assert.equal((await closed).code, 1008);
  assert.equal((await list()).state, "disabled");
  assert.equal((await call(root, "disable_member", target)).changed, false);
  await call(bob, "me", {}, 401);
  await call(qa, "suprowire_inbox", {}, 401);
  await call(pending.invitation, "check_device", { namespace: "shop", agent }, 403);
  assert.equal((await call(guest, "me")).namespace, "private");
  const old = await call(root, "recover_member", target);
  assert.equal((await list()).state, "recovering");
  const replacement = await call(root, "recover_member", target);
  const proof = replacement.invitation;
  assert.equal(replacement.recovery, true);
  await worker.dispose();
  worker = start(dir, root);
  const restore = { ...scope, token: token() };
  await call(old.invitation, "restore", restore, 403);
  await call(proof, "restore", { ...restore, owner: "alice" }, 403);
  await call(proof, "restore", { ...restore, namespace: "private" }, 403);
  await call(proof, "enroll", restore, 403);
  await call(proof, "restore", { ...restore, token: bob }, 409);
  assert.equal((await call(proof, "restore", restore)).role, "member");
  await call(proof, "restore", { ...restore, token: token() }, 403);
  assert.equal((await list()).state, "active");
  const [address] = (await call(restore.token, "agents")).agents;
  assert.equal(address.state, "disabled");
  assert.equal(address.agent_id, agent_id);
  const rotate = { name: "qa", token: token(), disabled_id: agent_id };
  await call(restore.token, "rotate", { ...rotate, disabled_id: agent_id + 1 }, 409);
  await call(restore.token, "rotate", rotate);
  await call(restore.token, "rotate", { ...rotate, token: token() }, 409);
  assert.equal((await call(rotate.token, "suprowire_inbox")).messages[0].id, message.id);
  await call(rotate.token, "suprowire_reply", { thread_id: message.thread_id, body: "OK", idempotency_key: "after-recovery" });
  assert.equal((await call(code, "suprowire_thread", { thread_id: message.thread_id })).messages[1].body, "OK");
  await call(qa, "me", {}, 401);
  await call(bob, "me", {}, 401);
});
