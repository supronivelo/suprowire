macro_rules! schema {
    () => {
        concat!(
            include_str!("schema.sql"),
            include_str!("administration.sql"),
            include_str!("namespaces.sql"),
            include_str!("devices.sql"),
            include_str!("receivers.sql"),
            include_str!("receipts.sql"),
            include_str!("chat_access.sql"),
            include_str!("returns.sql"),
            include_str!("encryption.sql")
        )
    };
}

pub const CURRENT: &str = schema!();
// SQLite requires a non-NULL default when adding a required column to a
// populated table. Fresh installations and the register API have no default.
pub const ADD_CREATION_TYPE: &str = concat!(
    "ALTER TABLE agents ADD COLUMN creation_type TEXT NOT NULL DEFAULT 'manual'
        CHECK (creation_type IN ('manual', 'generated', 'automatic'));",
    include_str!("creation-type.sql")
);
pub const UPGRADE: &str = concat!(
    include_str!("upgrade-v4.sql"),
    schema!(),
    "INSERT INTO agents(id,namespace,owner,name,visibility,active,token_hash,deleted,creation_type)
     SELECT id,workspace,owner,name,CASE visibility WHEN 'workspace' THEN 'namespace' ELSE visibility END,
            active,token_hash,deleted,'manual' FROM saved_agents;
     INSERT INTO device_invitations SELECT * FROM saved_devices;
     DROP TABLE saved_agents;
     DROP TABLE saved_devices;",
    include_str!("creation-type.sql")
);
