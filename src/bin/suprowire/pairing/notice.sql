-- Additive for clients with schema 6. No mail content goes into this database.
CREATE TABLE IF NOT EXISTS notice_refs (
    tag TEXT PRIMARY KEY NOT NULL, generation TEXT, mid TEXT,
    UNIQUE(generation,mid)
);
-- An old transcript can outlive a binding. Never recycle its code.
CREATE TRIGGER IF NOT EXISTS retire_notice_ref AFTER DELETE ON notices BEGIN
    UPDATE notice_refs SET generation=NULL,mid=NULL
    WHERE generation=old.generation AND mid=old.mid;
END;
CREATE TABLE IF NOT EXISTS hidden_previews (
    host TEXT NOT NULL, session TEXT NOT NULL, PRIMARY KEY(host,session)
);
