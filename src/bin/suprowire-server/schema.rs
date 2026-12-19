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
            include_str!("encryption.sql"),
            include_str!("computers.sql")
        )
    };
}

pub const CURRENT: &str = schema!();
// SQLite requires a non-NULL default when adding a required column to a
// populated table. Fresh installations and the register API have no default.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub const ADD_CREATION_TYPE: &str = concat!(
    "ALTER TABLE agents ADD COLUMN creation_type TEXT NOT NULL DEFAULT 'manual'
        CHECK (creation_type IN ('manual', 'generated', 'automatic'));",
    include_str!("creation-type.sql")
);
/// The one conversion, from a 2.4 database. Automatic addresses and their
/// private return peers have no chat in 3.0. Retire them like deleted
/// addresses, with their unsent drafts. The 2.4 trigger that removed drafts
/// reads project_returns, so the conversion removes them itself.
pub const FROM_2_4: &str = "
    DROP TRIGGER IF EXISTS retire_project_return;
    DROP TRIGGER IF EXISTS remove_retired_drafts;
    UPDATE agents SET active=0, deleted=1
        WHERE deleted=0 AND (creation_type='automatic' OR id IN (SELECT agent_id FROM project_returns));
    DELETE FROM images WHERE agent_id IN (SELECT id FROM agents WHERE deleted=1)
        AND NOT EXISTS (SELECT 1 FROM message_images WHERE image_id=images.id);
    DROP TABLE IF EXISTS project_returns;
";
