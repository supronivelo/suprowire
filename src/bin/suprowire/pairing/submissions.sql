-- Additive. The Codex queue items that SuproWire added, so a wake-up runs
-- only SuproWire's own items. Only identifiers and digests, never content.
-- A row exists before the item is queued. Codex may start the item before
-- it reports the submission ID, which follows once the queue accepts it.
CREATE TABLE IF NOT EXISTS codex_submissions (
    session TEXT NOT NULL, client TEXT NOT NULL, submission TEXT,
    digest BLOB NOT NULL, created INTEGER NOT NULL DEFAULT (unixepoch()),
    PRIMARY KEY(session,client), UNIQUE(session,submission)
) WITHOUT ROWID;
