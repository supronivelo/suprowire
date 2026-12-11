CREATE TABLE IF NOT EXISTS setup (
    singleton INTEGER PRIMARY KEY CHECK(singleton=1), device TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS accounts (
    workspace TEXT PRIMARY KEY, origin TEXT NOT NULL, username TEXT NOT NULL,
    owner TEXT, codex TEXT, claude TEXT, preferred INTEGER NOT NULL
);
CREATE TABLE bindings (
    project TEXT NOT NULL, host TEXT NOT NULL, session TEXT, label TEXT NOT NULL,
    profile TEXT NOT NULL, origin TEXT NOT NULL, workspace TEXT NOT NULL, agent TEXT NOT NULL,
    generation TEXT NOT NULL UNIQUE, state TEXT NOT NULL, credential TEXT NOT NULL, slot TEXT NOT NULL,
    PRIMARY KEY(project,host,workspace,slot), UNIQUE(host,session), UNIQUE(origin,workspace,agent)
);
CREATE TABLE IF NOT EXISTS notices (
    generation TEXT NOT NULL, mid TEXT NOT NULL, tid TEXT NOT NULL, seq INTEGER NOT NULL,
    answered INTEGER, PRIMARY KEY(generation,mid)
);
CREATE INDEX IF NOT EXISTS bursts ON notices(tid,answered);
