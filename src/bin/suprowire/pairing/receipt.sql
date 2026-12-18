-- Additive for open schema-7 clients. Codex can accept mail into the queue
-- and still warn that --resume found another writer. The route stays
-- queue_unverified until the destination chat acknowledges that exact mail.
-- Only identifiers are stored, never content.
CREATE TABLE IF NOT EXISTS queue_receipts (
    generation TEXT PRIMARY KEY NOT NULL, mid TEXT NOT NULL, session TEXT NOT NULL
) WITHOUT ROWID;
-- Any later route, from this or an older client, supersedes the receipt.
CREATE TRIGGER IF NOT EXISTS supersede_receipt_on_route AFTER UPDATE OF route ON chat_state BEGIN
    DELETE FROM queue_receipts WHERE generation=new.generation;
END;
CREATE TRIGGER IF NOT EXISTS supersede_receipt_on_state AFTER INSERT ON chat_state BEGIN
    DELETE FROM queue_receipts WHERE generation=new.generation;
END;
CREATE TRIGGER IF NOT EXISTS clear_moved_receipt AFTER UPDATE OF generation,session ON bindings BEGIN
    DELETE FROM queue_receipts WHERE generation=old.generation;
END;
CREATE TRIGGER IF NOT EXISTS clear_deleted_receipt AFTER DELETE ON bindings BEGIN
    DELETE FROM queue_receipts WHERE generation=old.generation;
END;
