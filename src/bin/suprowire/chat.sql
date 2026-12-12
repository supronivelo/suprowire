-- Additive local state. Older open MCP processes can keep using schema 6.
CREATE TABLE IF NOT EXISTS chat_state (
    generation TEXT PRIMARY KEY, paused_until INTEGER, route TEXT
);
CREATE TABLE IF NOT EXISTS pending_receipts (
    generation TEXT NOT NULL, mid TEXT NOT NULL, PRIMARY KEY(generation,mid)
);
CREATE TRIGGER IF NOT EXISTS clear_moved_chat AFTER UPDATE OF generation ON bindings
WHEN old.generation<>new.generation BEGIN
    DELETE FROM chat_state WHERE generation=old.generation;
    DELETE FROM pending_receipts WHERE generation=old.generation;
END;
CREATE TRIGGER IF NOT EXISTS clear_forgotten_chat AFTER DELETE ON bindings BEGIN
    DELETE FROM chat_state WHERE generation=old.generation;
    DELETE FROM pending_receipts WHERE generation=old.generation;
END;
