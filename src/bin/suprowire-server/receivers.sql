-- Remember only the last receiver kind for this credential. Online status
-- comes from a live event socket, never from this table.
CREATE TABLE IF NOT EXISTS receiver_clients (
    agent_id INTEGER PRIMARY KEY REFERENCES agents(id) ON DELETE CASCADE,
    credential TEXT NOT NULL REFERENCES issued_keys(digest),
    client TEXT NOT NULL CHECK(client IN ('codex','claude','unknown'))
);
