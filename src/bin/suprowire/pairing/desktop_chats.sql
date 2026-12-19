-- Additive. The Claude Desktop chat of each paired session, by the ID Claude
-- Desktop gives it, so the service can open the chat when mail waits for it.
CREATE TABLE IF NOT EXISTS desktop_chats (
    session TEXT PRIMARY KEY NOT NULL,
    chat TEXT NOT NULL,
    -- When the service first found the chat closed with mail waiting, when
    -- it last opened the chat, and how often since the chat last ran.
    closed INTEGER,
    opened INTEGER,
    tries INTEGER NOT NULL DEFAULT 0
) WITHOUT ROWID;
