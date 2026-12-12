-- A handoff is an optional receiver report, independent of read acknowledgement.
CREATE TABLE IF NOT EXISTS delivery_receipts (
    message_id TEXT PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
    delivered_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS sent_order ON messages(sender_id,recipient_id,sequence);
