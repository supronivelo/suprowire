-- Historical names cannot distinguish automatic senders from generated chat
-- names. Run once on legacy rows only, never on a rename or a new connection.
UPDATE agents SET creation_type='generated'
WHERE (name GLOB 'codex-??????????' OR name GLOB 'claude-??????????')
  AND substr(name, -10) NOT GLOB '*[^0-9a-f]*';
