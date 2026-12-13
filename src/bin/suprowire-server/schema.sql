CREATE TABLE IF NOT EXISTS issued_keys (
    digest TEXT PRIMARY KEY
);
CREATE TABLE IF NOT EXISTS owners (
    namespace TEXT NOT NULL,
    owner TEXT NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('admin', 'member')),
    invitation_hash TEXT UNIQUE,
    claimed INTEGER NOT NULL DEFAULT 0 CHECK (claimed IN (0, 1)),
    expires INTEGER NOT NULL,
    token_hash TEXT UNIQUE REFERENCES issued_keys(digest),
    PRIMARY KEY (namespace, owner)
);
CREATE TABLE IF NOT EXISTS agents (
    id INTEGER PRIMARY KEY,
    namespace TEXT NOT NULL,
    owner TEXT NOT NULL,
    name TEXT NOT NULL,
    visibility TEXT NOT NULL CHECK (visibility IN ('private', 'namespace')),
    active INTEGER NOT NULL CHECK (active IN (0, 1)),
    token_hash TEXT UNIQUE REFERENCES issued_keys(digest),
    deleted INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0, 1) AND (deleted=0 OR active=0)),
    creation_type TEXT NOT NULL CHECK (creation_type IN ('manual', 'generated', 'automatic')),
    FOREIGN KEY (namespace, owner) REFERENCES owners(namespace, owner)
);
CREATE UNIQUE INDEX IF NOT EXISTS registered_addresses ON agents(namespace,owner,name) WHERE deleted=0;
CREATE INDEX IF NOT EXISTS retired_addresses ON agents(namespace,owner,name) WHERE deleted=1;

-- Use the same address for directory lookups and historical message joins.
CREATE VIEW IF NOT EXISTS agent_directory AS
SELECT *, owner || '/' || CASE WHEN namespace='default' THEN '' ELSE namespace || '/' END || name AS address
FROM agents;

CREATE TABLE IF NOT EXISTS threads (
    id TEXT PRIMARY KEY,
    first_id INTEGER NOT NULL REFERENCES agents(id),
    second_id INTEGER NOT NULL REFERENCES agents(id),
    subject TEXT NOT NULL,
    CHECK (first_id <> second_id)
);
CREATE TABLE IF NOT EXISTS namespace_sequences (
    namespace TEXT PRIMARY KEY,
    last_sequence INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS messages (
    sequence INTEGER NOT NULL,
    id TEXT PRIMARY KEY,
    thread_id TEXT NOT NULL REFERENCES threads(id),
    sender_id INTEGER NOT NULL REFERENCES agents(id),
    recipient_id INTEGER NOT NULL REFERENCES agents(id),
    body TEXT NOT NULL,
    created_at TEXT NOT NULL,
    read_at TEXT,
    idempotency_key TEXT NOT NULL,
    request_hash TEXT NOT NULL,
    UNIQUE (sender_id, idempotency_key),
    CHECK (sender_id <> recipient_id)
);
CREATE INDEX IF NOT EXISTS inbox_order ON messages(recipient_id, sequence);
CREATE INDEX IF NOT EXISTS thread_order ON messages(thread_id, sequence);

CREATE TABLE IF NOT EXISTS images (
    id TEXT PRIMARY KEY,
    agent_id INTEGER NOT NULL REFERENCES agents(id),
    filename TEXT NOT NULL,
    mime_type TEXT NOT NULL,
    size_bytes INTEGER NOT NULL,
    sha256 TEXT NOT NULL,
    created_at TEXT NOT NULL,
    idempotency_key TEXT NOT NULL,
    data BLOB NOT NULL,
    UNIQUE (agent_id, idempotency_key)
);
CREATE TABLE IF NOT EXISTS message_images (
    message_id TEXT NOT NULL REFERENCES messages(id),
    image_id TEXT NOT NULL REFERENCES images(id),
    position INTEGER NOT NULL CHECK (position BETWEEN 0 AND 3),
    PRIMARY KEY (message_id, position),
    UNIQUE (image_id, message_id)
);
