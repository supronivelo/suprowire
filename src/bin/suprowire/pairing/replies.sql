-- Additive. Replies each address sent from this computer in the last ten
-- minutes, per conversation, to stop loops between agents. Only a digest of
-- the sending key, the conversation and the retry key are kept.
CREATE TABLE IF NOT EXISTS reply_budget (
    sender BLOB NOT NULL, tid TEXT NOT NULL, key TEXT NOT NULL, at INTEGER NOT NULL,
    PRIMARY KEY (sender,tid,key)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS reply_budget_age ON reply_budget(at);
