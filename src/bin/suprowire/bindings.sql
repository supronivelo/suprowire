CREATE TABLE bindings (
    project TEXT NOT NULL, host TEXT NOT NULL, session TEXT,
    profile TEXT NOT NULL, origin TEXT NOT NULL, namespace TEXT NOT NULL, agent TEXT NOT NULL,
    generation TEXT NOT NULL UNIQUE, state TEXT NOT NULL, credential TEXT NOT NULL,
    namespace_id INTEGER, agent_id INTEGER, visibility TEXT,
    PRIMARY KEY(origin,agent), UNIQUE(host,session)
);
