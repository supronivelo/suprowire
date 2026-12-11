-- Runs once inside the same transaction as the v5 schema. Participant IDs
-- and all references from conversations, files and receipts stay in place.
PRAGMA defer_foreign_keys=ON;
DROP TRIGGER register_workspace;
DROP INDEX live_workspaces;
ALTER TABLE workspace_registry RENAME TO namespace_registry;
ALTER TABLE namespace_registry RENAME COLUMN workspace TO namespace;
ALTER TABLE retired_workspace_agents RENAME TO retired_namespace_agents;
ALTER TABLE retired_namespace_agents RENAME COLUMN workspace_id TO namespace_id;
ALTER TABLE retired_workspace_owners RENAME TO retired_namespace_owners;
ALTER TABLE workspace_sequences RENAME TO namespace_sequences;
ALTER TABLE namespace_sequences RENAME COLUMN workspace TO namespace;
ALTER TABLE server_admins RENAME COLUMN workspace TO namespace;
ALTER TABLE owners RENAME COLUMN workspace TO namespace;

-- Rebuild the visibility constraint. Save outstanding device grants before
-- DROP TABLE triggers their ON DELETE CASCADE.
CREATE TABLE saved_devices AS SELECT * FROM device_invitations;
CREATE TABLE saved_agents AS SELECT * FROM agents;
DROP TABLE agents;
