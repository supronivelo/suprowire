import { DurableObject } from "cloudflare:workers";
import { initSync, version, supported_client, cloud_file_limit, pair_page, schema, request, rpc, subscriber, observe, upload, download } from "./pkg/core.js";
import { headers, binary, failure, readBody, TransferQueue } from "./http.mjs";
import compiled from "./pkg/core_bg.wasm";

initSync({ module: compiled });
const metadata = "suprowire-attachment";
const receiverVersion = version();
const receiverTag = "receiver:" + receiverVersion;
const MiB = 1024 * 1024;
const activities = new Set(["working", "idle", "sleeping", "waiting", "problem"]);
// A receiver with a known activity repeats its report about every 30 seconds.
const silence = 60000;


// Original event sockets carry a bare credential hash. Only negotiated event
// sockets keep a single replaceable observation in the hibernation attachment.
function socketKey(attachment) {
  return attachment?.rpc ?? attachment?.events ?? attachment;
}

function activityFor(attachment, owner) {
  if (!activities.has(attachment?.state) ||
      !(attachment.audience === "contacts" || (owner && attachment.audience === "owner"))) return {};
  const age = Date.now() - attachment.at;
  if (!(age >= 0 && age < 45000)) return {};
  return { activity: attachment.state, activity_ttl: Math.max(1, Math.floor((45000 - age) / 1000)) };
}

function unavailable() {
  return failure(503, "storage_unavailable", "Service temporarily unavailable.");
}
function wrongKey() {
  return failure(401, "unauthorized", "Valid credentials for this operation are required.");
}

export default {
  async fetch(req, env) {
    const url = new URL(req.url);
    if (url.protocol !== "https:" || url.host !== env.HOST || req.headers.has("origin") || req.url.includes("?")) {
      return failure(403, "forbidden", "Use the configured HTTPS host without Origin or query parameters.");
    }
    const health = url.pathname === "/health";
    if (url.pathname === "/pair" && req.method === "GET") {
      return new Response(pair_page(), { headers: { ...headers, "content-type": "text/html; charset=utf-8" } });
    }
    if (!health && !/^\/v1\/[a-z_]+$/.test(url.pathname)) {
      return failure(404, "http_error", "Not Found");
    }
    if (req.method !== (health || url.pathname === "/v1/events" || url.pathname === "/v1/rpc" ? "GET" : "POST")) {
      return failure(405, "http_error", "Method Not Allowed");
    }
    if (!health &&
        !/^Bearer [A-Za-z0-9_-]{43}$/.test(req.headers.get("authorization") ?? "")) {
      return wrongKey();
    }
    try {
      // Every request for this installation uses one stable object, including upgrades.
      const id = env.MAILBOX.idFromName("primary");
      return await env.MAILBOX.get(id, { locationHint: "weur" }).fetch(req);
    } catch {
      return unavailable();
    }
  },
};

export class Mailbox extends DurableObject {
  static get cloudFileLimit() { return cloud_file_limit(); }

  constructor(ctx, env, managed = false) {
    super(ctx, env);
    this.managed = managed === true;
    // Allow one other Cloud transfer while a slow part is arriving.
    this.transfers = new TransferQueue(this.managed ? 2 : 1);
    const sql = ctx.storage.sql;
    this.query = (statement, values) => {
      const cursor = sql.exec(statement, ...values);
      return [[...cursor.raw()], cursor.rowsWritten];
    };
    ctx.storage.transactionSync(() => {
      const columns = sql.exec("PRAGMA table_info(agents)").toArray();
      const addCreationType = columns.length > 0 && !columns.some(column => column.name === "creation_type");
      const from24 = sql.exec("SELECT 1 FROM sqlite_schema WHERE name='project_returns'").toArray().length > 0;
      sql.exec(schema(addCreationType, from24));
      sql.exec(`CREATE TABLE IF NOT EXISTS file_parts (
                image_id TEXT NOT NULL REFERENCES images(id),
                part INTEGER NOT NULL, data BLOB NOT NULL,
                PRIMARY KEY (image_id, part));
                CREATE TRIGGER IF NOT EXISTS clear_file_parts BEFORE DELETE ON images
                BEGIN
                  DELETE FROM file_parts WHERE image_id=OLD.id;
                END;`);
      // Hosted tenants provision identities through their control plane.
      if (this.managed) return;
      // A deploy or object restart must never reset an existing owner's key.
      if (sql.exec("SELECT 1 FROM owners LIMIT 1").toArray().length) {
        // Upgrade the explicitly configured original administrator only. Never
        // promote an arbitrary pre-existing namespace or reset its credentials.
        if (env.OWNER_SHA256 && !sql.exec("SELECT 1 FROM server_admins LIMIT 1").toArray().length) {
          sql.exec(`INSERT OR IGNORE INTO server_admins SELECT namespace,owner FROM owners
                    WHERE namespace=? AND owner=? AND role='admin' AND token_hash=?`,
                    env.NAMESPACE, env.OWNER, env.OWNER_SHA256);
        }
        return;
      }
      if (/^[0-9a-f]{64}$/.test(env.CLAIM_SHA256 ?? "")) {
        sql.exec(`INSERT INTO installation(id,proof_hash,expires) VALUES(1,?,?)
                  ON CONFLICT(id) DO UPDATE SET proof_hash=excluded.proof_hash,expires=excluded.expires
                  WHERE claimed_hash IS NULL AND proof_hash<>excluded.proof_hash`,
                 env.CLAIM_SHA256, Math.floor(Date.now() / 1000) + 86400);
        return;
      }
      const name = /^[a-z][a-z0-9_-]{0,31}$/;
      if (!name.test(env.NAMESPACE ?? "") || !name.test(env.OWNER ?? "") ||
          !/^[0-9a-f]{64}$/.test(env.OWNER_SHA256 ?? "")) throw new Error("Missing bootstrap settings");
      sql.exec("INSERT INTO issued_keys VALUES (?)", env.OWNER_SHA256);
      sql.exec(`INSERT INTO owners(namespace, owner, role, claimed, expires, token_hash)
                VALUES (?, ?, 'admin', 1, 0, ?)`, env.NAMESPACE, env.OWNER, env.OWNER_SHA256);
      sql.exec("INSERT INTO server_admins VALUES(?,?)", env.NAMESPACE, env.OWNER);
    });
  }

  async fetch(req) {
    try {
      const path = new URL(req.url).pathname;
      if (path === "/health") {
        return Response.json({ service: "suprowire", status: "ok", api: 1, version: version(),
          revision: this.env.REVISION }, { headers });
      }
      // Every client request names its version. Clients older than 3.0, or
      // without the header, update through /health and the release channel.
      if (!supported_client(req.headers.get("suprowire-version") ?? undefined)) {
        return failure(426, "upgrade_required",
          "This server needs SuproWire 3.0 or later. Run 'suprowire update now' or reinstall the client.");
      }
      const route = path.slice("/v1/".length);
      const key = await digest(req.headers.get("authorization").slice(7));
      // Only a new direct route uses a second credential. A reply is
      // authorized from the original thread, including over an RPC socket.
      let ownerDigest;
      if (req.headers.has("suprowire-owner")) {
        const owner = req.headers.get("suprowire-owner");
        if (!this.directRecipient || !["suprowire_keys", "suprowire_send"].includes(route)
            || !/^[A-Za-z0-9_-]{43}$/.test(owner)) return wrongKey();
        ownerDigest = await digest(owner);
      }
      if (route === "events" || route === "rpc") return this.subscribe(req, key, route);
      const isUpload = route === "suprowire_upload_file";
      const isDownload = route === "suprowire_get_file";
      const isImage = /^suprowire_(get|upload)_image$/.test(route);
      const transfer = isUpload || isDownload || isImage;
      const limit = isUpload ? 16 * MiB : isImage && route.endsWith("upload_image") ? 7 * MiB : 256 * 1024;
      const read = () => readBody(req, isUpload ? binary : "application/json", limit);
      const dispatch = body => {
        // Rust rechecks authentication after the body read and any queue wait.
        if (transfer && this.transfer) {
          return this.transfer(route, key, req.headers.get(metadata), body);
        }
        const tx = (f) => this.ctx.storage.transactionSync(f);
        if (isUpload) {
          const info = tx(() => upload(this.query, key, req.headers.get(metadata) ?? "", body));
          return new Response(info, { headers: { ...headers, "content-type": "application/json" } });
        }
        if (isDownload) {
          const [info, bytes] = tx(() => download(this.query, key, body));
          return new Response(bytes, { headers: { ...headers, [metadata]: info,
            "content-type": binary, "content-disposition": "attachment" } });
        }
        const result = tx(() => {
          // A hosted device may hold a revocable address-management profile.
          // Resolve it after reading the body, inside the mutation transaction.
          const scoped = this.addressCredential?.(key, route);
          const result = JSON.parse(request(this.query, scoped ?? key, route, body, this.directRecipient?.(ownerDigest)));
          if (scoped && route === "me") {
            Object.assign(result.data, { role: "member", server_admin: false, device_scope: "addresses" });
          }
          return this.checkResult(result, route, ownerDigest);
        });
        if (route === "disable_member") this.closeRevoked();
        this.hints(result);
        if (route === "agents") {
          for (const agent of result.data.agents) {
            if (!agent.active) continue;
            const connected = this.#liveReceiver(result.data.namespace, agent.agent);
            if (!connected) continue;
            agent.state = "online";
            Object.assign(agent, activityFor(connected.attachment, true));
            if (this.managed && this.ctx.getTags(connected.ws).includes(receiverTag))
              agent.receiver_version = receiverVersion;
          }
        }
        if (route === "suprowire_identity") this.#addContactStates(result.data);
        return Response.json(result.data, { headers });
      };
      if (!transfer) return dispatch(await read());
      subscriber(this.query, key);
      return await this.transfers.run(read, dispatch);
    } catch (error) {
      if (error instanceof Response) return error;
      // Only the Rust wire errors are safe to send to the caller.
      if (typeof error === "string") {
        try {
          const { status, error: detail } = JSON.parse(error);
          return failure(status, detail.code, detail.message);
        } catch { /* malformed internal error */ }
      }
      return unavailable();
    }
  }

  // Both transports must apply the same policy before the transaction commits.
  checkResult(result) { return result; }

  // Only look up addresses returned by the authenticated Rust directories.
  // A stale event socket can still have the right tag after a key rotation.
  #liveReceiver(namespace, address) {
    const tag = namespace + "/" + address;
    for (const ws of this.ctx.getWebSockets(tag)) {
      if (ws.readyState !== WebSocket.OPEN) continue;
      try {
        const attachment = ws.deserializeAttachment();
        if (subscriber(this.query, socketKey(attachment)) === tag) return { ws, attachment };
      } catch { /* Stale attachment or revoked credentials. */ }
    }
  }

  // The hosted owner-only directory checks membership and grants first.
  // A contact's display name is never proof of ownership.
  receiverActivity(namespace, address) {
    return activityFor(this.#liveReceiver(namespace, address)?.attachment, true);
  }

  #addContactStates({ namespace, contacts }) {
    for (const contact of contacts) {
      const connected = this.#liveReceiver(namespace, contact.agent);
      contact.state = connected ? "online" : "offline";
      if (connected) Object.assign(contact, activityFor(connected.attachment, false));
    }
  }

  closeRevoked() {
    // Hibernating event sockets and RPC sockets have different attachments.
    // Revalidate after the transaction, including sockets predating a rename.
    for (const ws of this.ctx.getWebSockets()) {
      try {
        subscriber(this.query, socketKey(ws.deserializeAttachment()));
      } catch {
        try { ws.close(1008, "Credentials changed"); } catch { /* already closed */ }
      }
    }
  }

  // A crashed computer never closes its socket, and the runtime can keep it
  // open for a long time. Only the same chat may replace it. The last accepted
  // receiver recorded its pairing in chat_access. The silence keeps two copies
  // of one profile from replacing each other on every reconnect.
  #abandoned(ws, key, pairing) {
    const attachment = ws.deserializeAttachment();
    return attachment?.events === key && Date.now() - (attachment.at ?? 0) >= silence &&
      this.ctx.storage.sql.exec("SELECT 1 FROM chat_access WHERE credential=? AND access_hash=?",
                                key, pairing).toArray().length > 0;
  }

  subscribe(req, key, route) {
    const tag = subscriber(this.query, key);
    if (req.headers.get("upgrade")?.toLowerCase() !== "websocket") {
      return failure(426, "upgrade_required", "WebSocket upgrade required.");
    }
    if (route === "rpc") {
      const [client, server] = Object.values(new WebSocketPair());
      this.ctx.acceptWebSocket(server);
      server.serializeAttachment({ rpc: key });
      return new Response(null, { status: 101, webSocket: client, headers });
    }
    const pairing = req.headers.get("suprowire-pairing");
    const connected = this.ctx.getWebSockets(tag).filter(socket => socket.readyState === WebSocket.OPEN);
    if (!connected.every(socket => this.#abandoned(socket, key, pairing))) {
      return failure(409, "already_connected", "An active receiver owns this address.");
    }
    const [client, server] = Object.values(new WebSocketPair());
    this.ctx.storage.transactionSync(() => {
      observe(this.query, key, req.headers.get("suprowire-client") ?? "unknown", pairing,
        req.headers.get("suprowire-computer"));
      // Only a new authenticated events receiver can change offline readiness.
      this.observeDirect?.(key, req.headers.get("suprowire-direct") === "1");
    });
    // A hosted deployment keeps the computer's name in step with its account.
    this.observedComputer?.(key);
    const activity = req.headers.get("suprowire-activity") === "1";
    const info = activity && req.headers.get("suprowire-activity-info") === "1";
    // Mark a current-version receiver for the managed directory. The tag grants no privileges.
    const tags = [tag];
    if (this.managed && req.headers.get("suprowire-version") === receiverVersion) tags.push(receiverTag);
    for (const socket of connected) socket.close(1008, "Receiver replaced");
    this.ctx.acceptWebSocket(server, tags);
    server.serializeAttachment(activity ? { events: key, at: Date.now(), ...(info && { activityInfo: true }) } : key);
    server.send(JSON.stringify({ type: "ready", ...(activity && { activity: 1, activity_sleeping: 1 }), ...(info && { activity_info: 1 }) }));
    return new Response(null, { status: 101, webSocket: client, headers });
  }

  hints({ notify, disconnect, keep, deletedNamespace, renamed }) {
    if (renamed) {
      // A receiver resubscribes with its unchanged key and a new routing tag.
      for (const ws of this.ctx.getWebSockets()) {
        try {
          const attachment = ws.deserializeAttachment();
          if (!attachment?.rpc && !this.ctx.getTags(ws).includes(subscriber(this.query, socketKey(attachment)))) {
            ws.close(1008, "Address changed");
          }
        } catch { /* a retired socket can no longer read the mailbox */ }
      }
    }
    if (deletedNamespace) {
      for (const ws of this.ctx.getWebSockets()) {
        try {
          const hash = socketKey(ws.deserializeAttachment());
          if (this.ctx.storage.sql.exec("SELECT 1 FROM retired_namespace_agents WHERE token_hash=? AND namespace_id=?",
                                        hash, deletedNamespace).toArray().length) {
            ws.close(1008, "Namespace deleted");
          }
        } catch { /* an already closed socket has no more access */ }
      }
    }
    if (!notify && !disconnect) return;
    for (const ws of this.ctx.getWebSockets(notify ?? disconnect)) {
      try {
        const hash = socketKey(ws.deserializeAttachment());
        if (disconnect && hash !== keep) ws.close(1008, "Credentials changed");
        if (notify && subscriber(this.query, hash) === notify) ws.send('{"type":"inbox"}');
      } catch {
        // A stale socket must not invalidate a committed send.
        try { ws.close(1008, "Receiver unavailable"); } catch { /* already closed */ }
      }
    }
  }

  #activityMessage(ws, attachment, message) {
    if (ws.readyState !== WebSocket.OPEN) return;
    if (typeof message !== "string") return ws.close(1008, "Unsupported message");
    if (message.length > 1024) return ws.close(1009, "Request too large");
    // Same per-socket budget as the native event server. Keep it through
    // hibernation and clears. Allow six buffered reports, refilling one per 5s.
    const now = Date.now();
    const busyUntil = Math.max(now, attachment.busyUntil ?? now) + 5000;
    if (busyUntil > now + 30000) return ws.close(1008, "Too many activity reports");
    const key = attachment.events;
    try {
      const frame = JSON.parse(message);
      // These assertions are for the managed dashboard only. Keep them out
      // of the activity allowlist used by every public directory.
      const diagnostic = attachment.activityInfo === true &&
        (frame?.state === "unavailable" || (frame?.state === "off" && frame.audience === "owner"));
      // Exactly three enum fields. None contains a colon, so counting separators
      // also rejects duplicate keys that JSON.parse would otherwise overwrite.
      if (frame?.type !== "activity" || message.split(":").length !== 4 ||
          !(activities.has(frame.state) || frame.state === "unknown" || diagnostic) ||
          !(frame.audience === "contacts" || frame.audience === "owner")) {
        return ws.close(1008, "Unsupported message");
      }
      if (!this.ctx.getTags(ws).includes(subscriber(this.query, key))) {
        return ws.close(1008, "Address changed");
      }
      const next = { events: key, busyUntil, at: now };
      if (attachment.activityInfo === true) next.activityInfo = true;
      if (frame.state !== "unknown") Object.assign(next, { state: frame.state, audience: frame.audience });
      ws.serializeAttachment(next);
    } catch { ws.close(1008, "Unsupported message"); }
  }

  webSocketMessage(ws, message) {
    const attachment = ws.deserializeAttachment();
    if (attachment?.events) return this.#activityMessage(ws, attachment, message);
    const key = attachment?.rpc;
    if (!key || typeof message !== "string") return ws.close(1008, "Unsupported message");
    if (message.length > 256 * 1024) return ws.close(1009, "Request too large");
    const bytes = new TextEncoder().encode(message);
    try {
      const result = this.ctx.storage.transactionSync(() =>
        this.checkResult(JSON.parse(rpc(this.query, key, bytes, this.directRecipient?.())), "rpc"));
      this.hints(result);
      if (result.identity) this.#addContactStates(result.data);
      ws.send(JSON.stringify({ data: result.data }));
    } catch (error) {
      if (typeof error === "string") {
        try {
          const { status, error: detail } = JSON.parse(error);
          ws.send(JSON.stringify({ status, error: detail }));
          return;
        } catch { /* malformed internal error */ }
      }
      ws.close(1011, "Request failed");
    }
  }
  webSocketClose(ws) { ws.close(); }
  webSocketError(ws) { ws.close(1011, "Socket failure"); }
}

async function digest(key) {
  const bytes = new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(key)));
  return Array.from(bytes, b => b.toString(16).padStart(2, "0")).join("");
}
