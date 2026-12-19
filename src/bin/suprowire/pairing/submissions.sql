-- Additive. The Codex queue items that SuproWire added, so a wake-up runs
-- only SuproWire's own items. Only identifiers and digests, never content.
CREATE TABLE IF NOT EXISTS codex_submissions (
    session TEXT NOT NULL, submission TEXT NOT NULL, client TEXT NOT NULL,
    digest BLOB NOT NULL, created INTEGER NOT NULL DEFAULT (unixepoch()),
    PRIMARY KEY(session,submission), UNIQUE(session,client)
) WITHOUT ROWID;
