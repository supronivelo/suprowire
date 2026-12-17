-- One opaque tag per conversation opened by a work chat. Only the
-- initiating mailbox receives it, and only on incoming replies.
CREATE TABLE IF NOT EXISTS thread_returns (
    thread_id TEXT PRIMARY KEY REFERENCES threads(id) ON DELETE CASCADE,
    return_id TEXT NOT NULL
);

-- A conversation with the only paired chat needs two distinct keys. One
-- private peer per confirmed pairing, never a reusable account credential.
CREATE TABLE IF NOT EXISTS project_returns (
    pairing_id TEXT PRIMARY KEY,
    parent_id INTEGER NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    agent_id INTEGER NOT NULL UNIQUE REFERENCES agents(id) ON DELETE CASCADE,
    CHECK (parent_id<>agent_id)
);
CREATE TRIGGER IF NOT EXISTS retire_project_return AFTER DELETE ON chat_access
BEGIN
    UPDATE agents SET active=0,deleted=1 WHERE id=(
        SELECT agent_id FROM project_returns WHERE pairing_id=OLD.pairing_id
    );
END;

-- A revoked project return can never be reactivated. Retire its drafts just
-- like an explicitly deleted address, including on an indirect pairing change.
-- Sent attachments still belong to the conversation and must survive.
CREATE TRIGGER IF NOT EXISTS remove_retired_drafts AFTER UPDATE OF active,deleted ON agents
WHEN (OLD.deleted=0 AND NEW.deleted=1) OR
     (OLD.active=1 AND NEW.active=0 AND EXISTS(
         SELECT 1 FROM project_returns WHERE agent_id=OLD.id))
BEGIN
    DELETE FROM images WHERE agent_id=OLD.id
        AND NOT EXISTS (SELECT 1 FROM message_images WHERE image_id=images.id);
END;
