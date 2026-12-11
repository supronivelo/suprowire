CREATE TABLE IF NOT EXISTS server_admins (
    namespace TEXT NOT NULL,
    owner TEXT NOT NULL,
    PRIMARY KEY (namespace, owner),
    FOREIGN KEY (namespace, owner) REFERENCES owners(namespace, owner)
);
CREATE TABLE IF NOT EXISTS installation (
    id INTEGER PRIMARY KEY CHECK(id=1),
    proof_hash TEXT NOT NULL,
    expires INTEGER NOT NULL,
    claimed_hash TEXT
);
