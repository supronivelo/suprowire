-- The name of each computer that runs an owner's chats. Only the owner sees
-- it. `reported` is the name the computer last reported. A new report renames
-- the computer, and a rename in Cloud lasts until the computer is renamed.
-- Names follow their owner when a workspace is renamed and go with it.
CREATE TABLE IF NOT EXISTS computers (
    namespace TEXT NOT NULL,
    owner TEXT NOT NULL,
    id TEXT NOT NULL CHECK (length(id) = 32 AND id NOT GLOB '*[^0-9a-f]*'),
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 256),
    reported TEXT CHECK (length(reported) BETWEEN 1 AND 256),
    PRIMARY KEY (namespace, owner, id),
    FOREIGN KEY (namespace, owner) REFERENCES owners(namespace, owner)
        ON UPDATE CASCADE ON DELETE CASCADE
) WITHOUT ROWID;

-- The computer whose receiver last connected for an address.
CREATE TABLE IF NOT EXISTS receiver_computers (
    agent_id INTEGER PRIMARY KEY REFERENCES agents(id) ON DELETE CASCADE,
    computer TEXT NOT NULL
);
