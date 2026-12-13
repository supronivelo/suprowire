-- Additive for clients with schema 6. No mail content goes into this database.
CREATE TABLE IF NOT EXISTS notice_refs (
    tag TEXT PRIMARY KEY NOT NULL, generation TEXT, mid TEXT,
    UNIQUE(generation,mid)
) WITHOUT ROWID;
-- A chat transcript can outlive a binding. One high-water mark prevents
-- reuse without keeping a tombstone for every retired notice.
CREATE TABLE IF NOT EXISTS notice_cursor (
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    issued INTEGER NOT NULL CHECK(issued BETWEEN 0 AND 16777215)
);
INSERT OR IGNORE INTO notice_cursor VALUES(1,0);
DROP TRIGGER IF EXISTS retire_notice_ref;
CREATE TRIGGER retire_notice_ref AFTER DELETE ON notices BEGIN
    DELETE FROM notice_refs WHERE generation=old.generation AND mid=old.mid
        AND tag <= (SELECT printf('%06x',issued) FROM notice_cursor);
    -- A preview build issued random tags. Reserve any ahead of the cursor.
    UPDATE notice_refs SET generation=NULL,mid=NULL
        WHERE generation=old.generation AND mid=old.mid;
END;
CREATE TABLE IF NOT EXISTS hidden_previews (
    host TEXT NOT NULL, session TEXT NOT NULL, PRIMARY KEY(host,session)
) WITHOUT ROWID;
