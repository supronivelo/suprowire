CREATE TABLE setup (
    singleton INTEGER PRIMARY KEY CHECK(singleton=1), device TEXT NOT NULL
);
CREATE TABLE accounts (
    namespace TEXT PRIMARY KEY, origin TEXT NOT NULL, username TEXT NOT NULL,
    owner TEXT, codex TEXT, claude TEXT, preferred INTEGER NOT NULL, namespace_id INTEGER
);
CREATE TABLE bindings (
    project TEXT NOT NULL, host TEXT NOT NULL, session TEXT, label TEXT NOT NULL,
    profile TEXT NOT NULL, origin TEXT NOT NULL, namespace TEXT NOT NULL, agent TEXT NOT NULL,
    generation TEXT NOT NULL UNIQUE, state TEXT NOT NULL, credential TEXT NOT NULL, slot TEXT NOT NULL,
    namespace_id INTEGER, agent_id INTEGER,
    PRIMARY KEY(project,host,namespace,slot), UNIQUE(host,session), UNIQUE(origin,namespace,agent)
);
CREATE TABLE notices (
    generation TEXT NOT NULL, mid TEXT NOT NULL, tid TEXT NOT NULL, seq INTEGER NOT NULL,
    answered INTEGER, desktop_pending INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(generation,mid)
);
CREATE INDEX bursts ON notices(tid,answered);
CREATE INDEX desktop_pending_notices ON notices(generation,seq) WHERE desktop_pending=1;
CREATE TABLE address_deletions (
    origin TEXT NOT NULL, namespace TEXT NOT NULL, agent TEXT NOT NULL, agent_id INTEGER NOT NULL,
    generation TEXT, namespace_id INTEGER, PRIMARY KEY(origin,namespace,agent)
);
CREATE TABLE namespace_deletions (
    origin TEXT NOT NULL, namespace TEXT NOT NULL, namespace_id INTEGER NOT NULL,
    PRIMARY KEY(origin,namespace)
);
