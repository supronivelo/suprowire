-- Only opaque IDs and ownership live here. The original host session never leaves this device.
CREATE TABLE IF NOT EXISTS work_routes (
    generation TEXT NOT NULL, host TEXT NOT NULL, session TEXT NOT NULL,
    request_key TEXT NOT NULL, return_id TEXT NOT NULL UNIQUE, tid TEXT,
    PRIMARY KEY(generation,request_key), UNIQUE(generation,tid)
);
CREATE INDEX IF NOT EXISTS work_session ON work_routes(host,session,generation);
CREATE TABLE IF NOT EXISTS work_sent (
    generation TEXT NOT NULL, tid TEXT NOT NULL, mid TEXT NOT NULL,
    seq INTEGER NOT NULL, recipient TEXT NOT NULL, PRIMARY KEY(generation,mid)
);
CREATE TABLE IF NOT EXISTS work_files (
    generation TEXT NOT NULL, host TEXT NOT NULL, session TEXT NOT NULL, id TEXT NOT NULL,
    PRIMARY KEY(generation,host,session,id)
);
-- Received IDs allow downloads only, never reattachment as the uploader.
CREATE TABLE IF NOT EXISTS work_received (
    generation TEXT NOT NULL, tid TEXT NOT NULL, id TEXT NOT NULL,
    PRIMARY KEY(generation,tid,id)
);
CREATE TRIGGER IF NOT EXISTS clear_received AFTER DELETE ON work_routes BEGIN
    DELETE FROM work_received WHERE generation=old.generation AND tid=old.tid;
END;
CREATE TRIGGER IF NOT EXISTS clear_moved_routes AFTER UPDATE OF generation ON bindings
WHEN old.generation<>new.generation BEGIN
    DELETE FROM work_sent WHERE generation=old.generation;
    DELETE FROM work_routes WHERE generation=old.generation;
    DELETE FROM work_files WHERE generation=old.generation;
END;
CREATE TRIGGER IF NOT EXISTS clear_deleted_routes AFTER DELETE ON bindings BEGIN
    DELETE FROM work_sent WHERE generation=old.generation;
    DELETE FROM work_routes WHERE generation=old.generation;
    DELETE FROM work_files WHERE generation=old.generation;
END;
-- desktop_pending is 1 while queued for a host, 2 for an unconfirmed
-- Codex work handoff (including process interruption), and 0 once handled.
CREATE INDEX IF NOT EXISTS uncertain_work_notices ON notices(generation,seq) WHERE desktop_pending=2;
-- Keep the original sender for retries. Changing or retiring a pairing must
-- not turn a lost receipt into a second send from a different agent.
-- There is no expiry on retry keys. Store the composite key once instead
-- of duplicating it in a second SQLite primary-key index.
CREATE TABLE IF NOT EXISTS send_sources (
    host TEXT NOT NULL, session TEXT NOT NULL, request_key TEXT NOT NULL,
    generation TEXT NOT NULL, PRIMARY KEY(host,session,request_key)
) WITHOUT ROWID;
INSERT OR IGNORE INTO send_sources
    SELECT host,session,request_key,CASE WHEN count(*)=1 THEN min(generation) ELSE '' END
    FROM work_routes GROUP BY host,session,request_key;
-- A project can receive routed replies without assigning a main chat.
-- Disconnected bindings also have NULL sessions, but never this marker.
CREATE TABLE IF NOT EXISTS work_senders (generation TEXT PRIMARY KEY);
CREATE TRIGGER IF NOT EXISTS remove_work_sender AFTER UPDATE OF generation,session ON bindings
WHEN old.generation<>new.generation OR new.session IS NOT NULL BEGIN
    DELETE FROM work_senders WHERE generation=old.generation;
END;
CREATE TRIGGER IF NOT EXISTS forget_work_sender AFTER DELETE ON bindings BEGIN
    DELETE FROM work_senders WHERE generation=old.generation;
END;
CREATE VIEW IF NOT EXISTS active_receivers AS
    SELECT generation FROM bindings WHERE state<>'disabled' AND
        (session IS NOT NULL OR generation IN (SELECT generation FROM work_senders));
DROP VIEW IF EXISTS notice_targets;
CREATE VIEW notice_targets AS
    SELECT n.generation,n.mid,n.tid,n.seq,n.desktop_pending,
           coalesce(w.host,b.host) AS host,coalesce(w.session,b.session) AS session,
           w.return_id,cs.paused_until
    FROM notices n JOIN bindings b USING(generation)
    JOIN active_receivers USING(generation)
    LEFT JOIN work_routes w USING(generation,tid)
    LEFT JOIN chat_state cs USING(generation)
    WHERE b.session IS NOT NULL OR w.session IS NOT NULL;
