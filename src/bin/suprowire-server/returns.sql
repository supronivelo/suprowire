-- One opaque tag per conversation opened by a work chat. Only the
-- initiating mailbox receives it, and only on incoming replies.
CREATE TABLE IF NOT EXISTS thread_returns (
    thread_id TEXT PRIMARY KEY REFERENCES threads(id) ON DELETE CASCADE,
    return_id TEXT NOT NULL
);
