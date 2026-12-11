"""Compatibility with 0.1.0 databases, clients and local paths during an upgrade."""

import os
from pathlib import Path

# The original action strings are part of the schema-1 send and reply hashes.
# A retry across the upgrade must return the receipt stored by the original server.
STORED_ACTION = {
    "suprowire_send": "relay_send",
    "suprowire_reply": "relay_reply",
}
HTTP_ALIASES = {
    **{old: new for new, old in STORED_ACTION.items()},
    "relay_identity": "suprowire_identity",
    "relay_inbox": "suprowire_inbox",
    "relay_thread": "suprowire_thread",
    "relay_acknowledge": "suprowire_acknowledge",
    "relay_upload_image": "suprowire_upload_image",
    "relay_get_image": "suprowire_get_image",
}


def previous_database_configured() -> bool:
    return bool(os.getenv("AGENT_RELAY_DB")) or Path("data/relay.sqlite3").exists()


def previous_ledger_exists(base: Path, mailbox: str) -> bool:
    directory = Path(os.getenv("AGENT_RELAY_STATE_DIR") or base / "agent-relay")
    return (directory / f"{mailbox}.db").exists()
