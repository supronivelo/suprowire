pub const CURRENT: &str = concat!(
    include_str!("schema.sql"),
    include_str!("administration.sql"),
    include_str!("workspaces.sql"),
    include_str!("devices.sql")
);

// Keep the participant IDs referenced by threads, messages and attachments.
// Reinserting them in the same transaction satisfies the deferred foreign keys.
pub const UPGRADE: &str = concat!(
    "PRAGMA defer_foreign_keys=ON;
     CREATE TABLE agents_before_upgrade AS SELECT id,workspace,owner,name,visibility,active,token_hash FROM agents;
     DROP TABLE agents;",
    include_str!("schema.sql"),
    include_str!("administration.sql"),
    include_str!("workspaces.sql"),
    include_str!("devices.sql"),
    "INSERT INTO agents(id,workspace,owner,name,visibility,active,token_hash)
     SELECT id,workspace,owner,name,visibility,active,token_hash FROM agents_before_upgrade;
     DROP TABLE agents_before_upgrade;"
);
