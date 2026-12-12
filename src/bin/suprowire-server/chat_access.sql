-- A receiver advertises a separate, initially powerless credential. Its
-- random public ID pins an administrator's decision across concurrent moves.
CREATE TABLE IF NOT EXISTS chat_access (
    agent_id INTEGER PRIMARY KEY REFERENCES agents(id) ON DELETE CASCADE,
    credential TEXT NOT NULL REFERENCES issued_keys(digest),
    access_hash TEXT NOT NULL UNIQUE REFERENCES issued_keys(digest),
    pairing_id TEXT NOT NULL UNIQUE,
    confirmed INTEGER NOT NULL DEFAULT 0 CHECK(confirmed IN (0,1)),
    server_admin INTEGER NOT NULL DEFAULT 0 CHECK(server_admin IN (0,1) AND server_admin<=confirmed)
);
CREATE TRIGGER IF NOT EXISTS clear_chat_access AFTER UPDATE OF token_hash, active, deleted ON agents
WHEN NEW.token_hash IS NOT OLD.token_hash OR NEW.active=0 OR NEW.deleted=1 BEGIN
    DELETE FROM chat_access WHERE agent_id=OLD.id;
END;
CREATE TRIGGER IF NOT EXISTS demote_admin_chats AFTER UPDATE OF role ON owners
WHEN NEW.role<>'admin' BEGIN
    UPDATE chat_access SET server_admin=0 WHERE agent_id IN
        (SELECT id FROM agents WHERE namespace=NEW.namespace AND owner=NEW.owner);
END;
CREATE VIEW IF NOT EXISTS paired_chats AS
    SELECT a.id AS agent_id,a.namespace,a.owner,a.address,c.access_hash,c.pairing_id,c.confirmed,
           c.server_admin,o.role,r.client
    FROM chat_access c JOIN agent_directory a ON a.id=c.agent_id AND a.token_hash=c.credential
    JOIN owners o ON o.namespace=a.namespace AND o.owner=a.owner
    JOIN receiver_clients r ON r.agent_id=a.id AND r.credential=c.credential
    WHERE a.active=1 AND a.deleted=0 AND o.token_hash IS NOT NULL;
