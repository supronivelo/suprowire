CREATE TABLE IF NOT EXISTS server_admins (
    workspace TEXT NOT NULL,
    owner TEXT NOT NULL,
    PRIMARY KEY (workspace, owner),
    FOREIGN KEY (workspace, owner) REFERENCES owners(workspace, owner)
);
CREATE TABLE IF NOT EXISTS installation (
    id INTEGER PRIMARY KEY CHECK(id=1),
    proof_hash TEXT NOT NULL,
    expires INTEGER NOT NULL,
    claimed_hash TEXT
);
