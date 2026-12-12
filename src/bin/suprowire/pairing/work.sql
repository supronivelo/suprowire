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
CREATE VIEW IF NOT EXISTS notice_targets AS
    SELECT n.generation,n.mid,n.tid,n.seq,n.desktop_pending,
           coalesce(w.host,b.host) AS host,coalesce(w.session,b.session) AS session,
           w.return_id,cs.paused_until
    FROM notices n JOIN bindings b USING(generation)
    LEFT JOIN work_routes w USING(generation,tid)
    LEFT JOIN chat_state cs USING(generation)
    WHERE b.session IS NOT NULL AND b.state<>'disabled';
