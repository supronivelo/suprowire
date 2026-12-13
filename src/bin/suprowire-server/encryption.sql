-- Token rotation invalidates the published key but must never re-enable
-- plaintext. Keep the row until the mailbox itself is removed.
CREATE TABLE IF NOT EXISTS agent_public_keys (
    agent_id INTEGER PRIMARY KEY REFERENCES agents(id) ON DELETE CASCADE,
    credential TEXT NOT NULL REFERENCES issued_keys(digest),
    public_key TEXT NOT NULL CHECK (length(public_key)=4267)
);

-- A legacy message may contain any text, including an envelope-shaped string.
CREATE TABLE IF NOT EXISTS sealed_messages (
    message_id TEXT PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
    address_hash TEXT NOT NULL CHECK (length(address_hash)=64)
);
