CREATE TABLE IF NOT EXISTS workspace_registry (
    id INTEGER PRIMARY KEY,
    workspace TEXT NOT NULL,
    deleted_by TEXT REFERENCES issued_keys(digest)
);
CREATE UNIQUE INDEX IF NOT EXISTS live_workspaces ON workspace_registry(workspace) WHERE deleted_by IS NULL;
CREATE TRIGGER IF NOT EXISTS register_workspace AFTER INSERT ON owners
WHEN NOT EXISTS (SELECT 1 FROM workspace_registry WHERE workspace=NEW.workspace AND deleted_by IS NULL)
BEGIN
    INSERT INTO workspace_registry(workspace) VALUES(NEW.workspace);
END;
INSERT OR IGNORE INTO workspace_registry(workspace) SELECT DISTINCT workspace FROM owners;

-- Keep spent credentials and allocated participant IDs without retaining mailbox contents.
CREATE TABLE IF NOT EXISTS retired_workspace_agents (
    id INTEGER PRIMARY KEY, token_hash TEXT UNIQUE, workspace_id INTEGER NOT NULL REFERENCES workspace_registry(id)
);
CREATE TABLE IF NOT EXISTS retired_workspace_owners (token_hash TEXT PRIMARY KEY);
