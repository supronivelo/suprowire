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
pub const UPGRADE: &str = concat!(
    include_str!("upgrade-v4.sql"),
    schema!(),
    "INSERT INTO agents(id,namespace,owner,name,visibility,active,token_hash,deleted)
     SELECT id,workspace,owner,name,CASE visibility WHEN 'workspace' THEN 'namespace' ELSE visibility END,
            active,token_hash,deleted FROM saved_agents;
     INSERT INTO device_invitations SELECT * FROM saved_devices;
     DROP TABLE saved_agents;
     DROP TABLE saved_devices;"
);
