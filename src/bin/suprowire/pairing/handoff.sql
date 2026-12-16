-- Additive for open schema-7 clients. No prompts, previews or mailbox keys.
CREATE TABLE IF NOT EXISTS notice_handoffs (
    generation TEXT NOT NULL, mid TEXT NOT NULL, host TEXT NOT NULL, session TEXT NOT NULL,
    acknowledged INTEGER NOT NULL DEFAULT 0,
    deadline INTEGER NOT NULL DEFAULT (unixepoch()+60), check_at INTEGER,
    submission TEXT, digest BLOB,
    attempts INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (generation,mid)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS cleanup_ready ON notice_handoffs(check_at)
    WHERE acknowledged=1 AND submission IS NOT NULL;
-- Start each work reply's grace period on arrival, including replies behind
-- another in the same chat. A probe moves its due time, never its deadline.
CREATE TRIGGER IF NOT EXISTS schedule_codex_reply AFTER INSERT ON notices
WHEN new.desktop_pending=1 BEGIN
    INSERT OR IGNORE INTO notice_handoffs(generation,mid,host,session,check_at)
        SELECT new.generation,new.mid,host,session,unixepoch() FROM work_routes
        WHERE generation=new.generation AND tid=new.tid AND host='codex';
END;
CREATE TRIGGER IF NOT EXISTS forget_notice_handoff AFTER DELETE ON notices BEGIN
    DELETE FROM notice_handoffs WHERE generation=old.generation AND mid=old.mid;
END;
CREATE TRIGGER IF NOT EXISTS clear_moved_handoffs AFTER UPDATE OF generation ON bindings
WHEN old.generation<>new.generation BEGIN
    DELETE FROM notice_handoffs WHERE generation=old.generation;
END;
CREATE TRIGGER IF NOT EXISTS clear_deleted_handoffs AFTER DELETE ON bindings BEGIN
    DELETE FROM notice_handoffs WHERE generation=old.generation;
END;

-- A Desktop prompt can be in flight when its chat reads the mail. Keep
-- desktop_pending intact for the real --accepted receipt, but stop offering it.
CREATE VIEW IF NOT EXISTS waiting_notices AS
    SELECT n.*,h.check_at,h.deadline FROM notice_targets n
    LEFT JOIN notice_handoffs h USING(generation,mid,host,session)
    WHERE n.desktop_pending=1 AND coalesce(n.paused_until,0)<=unixepoch()
      AND coalesce(h.acknowledged,0)=0;
