CREATE TABLE IF NOT EXISTS device_invitations (
    agent_id INTEGER PRIMARY KEY REFERENCES agents(id) ON DELETE CASCADE,
    invitation_hash TEXT NOT NULL UNIQUE,
    source_hash TEXT NOT NULL REFERENCES issued_keys(digest),
    expires INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS transferred_keys (token_hash TEXT PRIMARY KEY REFERENCES issued_keys(digest));
