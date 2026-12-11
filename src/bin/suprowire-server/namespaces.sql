CREATE TABLE IF NOT EXISTS namespace_registry (
    id INTEGER PRIMARY KEY,
    namespace TEXT NOT NULL,
    deleted_by TEXT REFERENCES issued_keys(digest)
);
CREATE UNIQUE INDEX IF NOT EXISTS live_namespaces ON namespace_registry(namespace) WHERE deleted_by IS NULL;
CREATE TRIGGER IF NOT EXISTS register_namespace AFTER INSERT ON owners
WHEN NOT EXISTS (SELECT 1 FROM namespace_registry WHERE namespace=NEW.namespace AND deleted_by IS NULL)
BEGIN
    INSERT INTO namespace_registry(namespace) VALUES(NEW.namespace);
END;
INSERT OR IGNORE INTO namespace_registry(namespace) SELECT DISTINCT namespace FROM owners;

-- Keep spent credentials and allocated participant IDs without retaining mailbox contents.
CREATE TABLE IF NOT EXISTS retired_namespace_agents (
    id INTEGER PRIMARY KEY, token_hash TEXT UNIQUE, namespace_id INTEGER NOT NULL REFERENCES namespace_registry(id)
);
CREATE TABLE IF NOT EXISTS retired_namespace_owners (token_hash TEXT PRIMARY KEY);
