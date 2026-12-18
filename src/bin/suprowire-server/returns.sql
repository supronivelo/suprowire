-- One opaque tag per conversation opened by a work chat. Only the
-- initiating mailbox receives it, and only on incoming replies.
CREATE TABLE IF NOT EXISTS thread_returns (
    thread_id TEXT PRIMARY KEY REFERENCES threads(id) ON DELETE CASCADE,
    return_id TEXT NOT NULL
);

-- A deleted address can never be reactivated. Retire its drafts. Sent
-- attachments still belong to the conversation and must survive.
CREATE TRIGGER IF NOT EXISTS remove_retired_drafts AFTER UPDATE OF deleted ON agents
WHEN OLD.deleted=0 AND NEW.deleted=1
BEGIN
    DELETE FROM images WHERE agent_id=OLD.id
        AND NOT EXISTS (SELECT 1 FROM message_images WHERE image_id=images.id);
END;
