-- Additive. Replies each address sent from this computer in the last ten
-- minutes, per conversation, to stop loops between agents. Only a digest of
-- the sending key, the conversation and the retry key are kept.
CREATE TABLE IF NOT EXISTS reply_budget (
    sender BLOB NOT NULL, tid TEXT NOT NULL, key TEXT NOT NULL,
    -- When the reply was or may have been sent, or else when its place was taken.
    at INTEGER NOT NULL,
    -- Attempts with this key that have not finished, and when the last one began.
    holders INTEGER NOT NULL DEFAULT 0,
    held INTEGER NOT NULL,
    -- 1 once an attempt with this key may have sent the reply.
    sent INTEGER NOT NULL DEFAULT 0 CHECK (sent IN (0,1)),
    PRIMARY KEY (sender,tid,key)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS reply_budget_age ON reply_budget(at);
