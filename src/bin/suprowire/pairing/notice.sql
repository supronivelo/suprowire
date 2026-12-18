-- Short notice codes such as #42. No mail content goes into this database.
-- AUTOINCREMENT keeps a high-water mark: a chat transcript can outlive its
-- notice, and its code must never point at another message.
CREATE TABLE IF NOT EXISTS notice_refs (
    tag INTEGER PRIMARY KEY AUTOINCREMENT,
    generation TEXT NOT NULL, mid TEXT NOT NULL,
    UNIQUE(generation,mid)
);
CREATE TRIGGER IF NOT EXISTS retire_notice_ref AFTER DELETE ON notices BEGIN
    DELETE FROM notice_refs WHERE generation=old.generation AND mid=old.mid;
END;
CREATE TABLE IF NOT EXISTS hidden_previews (
    host TEXT NOT NULL, session TEXT NOT NULL, PRIMARY KEY(host,session)
) WITHOUT ROWID;
