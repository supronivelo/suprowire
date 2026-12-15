CREATE TABLE accounts (
    namespace TEXT NOT NULL, origin TEXT NOT NULL, username TEXT NOT NULL,
    owner TEXT, codex TEXT, claude TEXT, preferred INTEGER NOT NULL, namespace_id INTEGER,
    PRIMARY KEY(origin,namespace)
);
