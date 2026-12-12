import { DurableObject } from "cloudflare:workers";
import { initSync, version, pair_page, schema, request, rpc, subscriber, observe, upload, download } from "./pkg/core.js";
import compiled from "./pkg/core_bg.wasm";

initSync({ module: compiled });
const headers = { "cache-control": "no-store", "x-content-type-options": "nosniff" };
const binary = "application/octet-stream";
const metadata = "suprowire-attachment";
const MiB = 1024 * 1024;

function failure(status, code, message) {
  return Response.json({ error: { code, message } }, { status, headers });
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

async function readBody(req, type, limit) {
  const mime = req.headers.get("content-type")?.split(";", 1)[0].trim().toLowerCase();
  if (mime !== type || req.headers.has("content-encoding")) {
    throw failure(415, "unsupported_type", "Send an uncompressed " + type + " body.");
  }
  const tooLarge = () => failure(413, "too_large", "Request exceeds the size limit.");
  const length = req.headers.get("content-length");
  if (length !== null && Number(length) > limit) throw tooLarge();
  if (!req.body) return new Uint8Array();
  const bytes = new Uint8Array(length === null ? limit : Number(length));
  let offset = 0;
  for await (const chunk of req.body) {
    if (offset + chunk.length > bytes.length) throw tooLarge();
    bytes.set(chunk, offset);
    offset += chunk.length;
  }
  if (length !== null && offset !== bytes.length) {
    throw failure(400, "invalid_arguments", "Incomplete request body.");
  }
  return bytes.subarray(0, offset);
}

export class Mailbox extends DurableObject {
  constructor(ctx, env, managed = false) {
    super(ctx, env);
    const sql = ctx.storage.sql;
    this.query = (statement, values) => {
      const cursor = sql.exec(statement, ...values);
      return [[...cursor.raw()], cursor.rowsWritten];
    };
    ctx.storage.transactionSync(() => {
      const columns = sql.exec("PRAGMA table_info(agents)").toArray();
      sql.exec(schema(columns.some(column => column.name === "workspace")));
      sql.exec(`CREATE TABLE IF NOT EXISTS file_parts (
                image_id TEXT NOT NULL REFERENCES images(id),
                part INTEGER NOT NULL, data BLOB NOT NULL,
                PRIMARY KEY (image_id, part))`);
      // Hosted tenants provision identities through their control plane.
      if (managed === true) return;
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
      const route = path.slice("/v1/".length);
      const key = await digest(req.headers.get("authorization").slice(7));
      if (route === "events" || route === "rpc") return this.subscribe(req, key, route);
      const isUpload = route === "suprowire_upload_file";
      const isDownload = route === "suprowire_get_file";
      const isImage = /^suprowire_(get|upload)_image$/.test(route);
      const transfer = isUpload || isDownload || isImage;
      if (transfer) {
        subscriber(this.query, key);
        if (this.transferring) return failure(503, "busy", "Another transfer is in progress.");
        this.transferring = true;
      }
      try {
        const limit = isUpload ? 16 * MiB : isImage && route.endsWith("upload_image") ? 7 * MiB : 256 * 1024;
        const body = await readBody(req, isUpload ? binary : "application/json", limit);
        // Rust rechecks authentication here, after the last asynchronous read.
        if (transfer && this.transfer) {
          return await this.transfer(route, key, req.headers.get(metadata), body);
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
        const result = tx(() => this.checkResult(JSON.parse(request(this.query, key, route, body)), route));
        if (route === "disable_member") this.closeRevoked();
        if (route === "agents") {
          for (const agent of result.data.agents) {
            const tag = result.data.namespace + "/" + agent.agent;
            const connected = this.ctx.getWebSockets(tag).some(ws => {
              if (ws.readyState !== WebSocket.OPEN) return false;
              try { return subscriber(this.query, ws.deserializeAttachment()) === tag; }
              catch { return false; }
            });
            if (connected && agent.active) agent.state = "online";
          }
        }
        this.hints(result);
        return Response.json(result.data, { headers });
      } finally {
        if (transfer) this.transferring = false;
      }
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

  closeRevoked() {
    // Hibernating event sockets and RPC sockets have different attachments.
    // Revalidate after the transaction, including sockets predating a rename.
    for (const ws of this.ctx.getWebSockets()) {
      try {
        const attachment = ws.deserializeAttachment();
        subscriber(this.query, attachment?.rpc ?? attachment);
      } catch {
        try { ws.close(1008, "Credentials changed"); } catch { /* already closed */ }
      }
    }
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
    if (this.ctx.getWebSockets(tag).some(socket => socket.readyState === WebSocket.OPEN)) {
      return failure(409, "already_connected", "An active receiver owns this address.");
    }
    const [client, server] = Object.values(new WebSocketPair());
    this.ctx.storage.transactionSync(() => observe(this.query, key, req.headers.get("suprowire-client") ?? "unknown",
      req.headers.get("suprowire-pairing")));
    this.ctx.acceptWebSocket(server, [tag]);
    server.serializeAttachment(key);
    server.send('{"type":"ready"}');
    return new Response(null, { status: 101, webSocket: client, headers });
  }

  hints({ notify, disconnect, keep, deletedNamespace, renamed }) {
    if (renamed) {
      // A receiver resubscribes with its unchanged key and a new routing tag.
      for (const ws of this.ctx.getWebSockets()) {
        try {
          const key = ws.deserializeAttachment();
          if (typeof key === "string" && !this.ctx.getTags(ws).includes(subscriber(this.query, key))) {
            ws.close(1008, "Address changed");
          }
        } catch { /* a retired socket can no longer read the mailbox */ }
      }
    }
    if (deletedNamespace) {
      for (const ws of this.ctx.getWebSockets()) {
        try {
          const attachment = ws.deserializeAttachment();
          const hash = attachment?.rpc ?? attachment;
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
        const hash = ws.deserializeAttachment();
        if (disconnect && hash !== keep) ws.close(1008, "Credentials changed");
        if (notify && subscriber(this.query, hash) === notify) ws.send('{"type":"inbox"}');
      } catch {
        // A stale socket must not invalidate a committed send.
        try { ws.close(1008, "Receiver unavailable"); } catch { /* already closed */ }
      }
    }
  }
  webSocketMessage(ws, message) {
    const key = ws.deserializeAttachment()?.rpc;
    if (!key || typeof message !== "string") return ws.close(1008, "Unsupported message");
    if (message.length > 256 * 1024) return ws.close(1009, "Request too large");
    const bytes = new TextEncoder().encode(message);
    try {
      const result = this.ctx.storage.transactionSync(() =>
        this.checkResult(JSON.parse(rpc(this.query, key, bytes)), "rpc"));
      this.hints(result);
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
