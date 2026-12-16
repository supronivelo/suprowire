-- No mail text, credentials or session identifiers enter a wake prompt.
-- A mobile answer is independent of host handoff and explicit resolution.
CREATE TABLE IF NOT EXISTS questions (
    id TEXT PRIMARY KEY, generation TEXT NOT NULL, host TEXT NOT NULL,
    session TEXT NOT NULL, payload TEXT NOT NULL,
    created_at INTEGER NOT NULL, answer TEXT,
    resolved INTEGER NOT NULL DEFAULT 0, synced INTEGER NOT NULL DEFAULT 0,
    -- 0 waiting, 2 in flight or uncertain, 1 handed to the host.
    notified INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS question_expiry ON questions(created_at);

-- Local scheduling survives a receiver restart. A new question or a change
-- to resolved must bypass any delay set by the previous sync.
CREATE TABLE IF NOT EXISTS phone_poll (
    id TEXT PRIMARY KEY, due INTEGER NOT NULL, closing INTEGER NOT NULL,
    status TEXT NOT NULL
);
