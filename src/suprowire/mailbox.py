"""Transactional, two-party mailboxes. The caller authenticates and owns the transaction."""

import base64
import hashlib
import json
import re
import sqlite3
from datetime import UTC, datetime
from uuid import uuid4

from .errors import SuproWireError
from .images import FORMATS, MAX_IMAGE_BYTES, check_image
from .v01 import STORED_ACTION

SCHEMA = """
CREATE TABLE IF NOT EXISTS threads (
    id TEXT PRIMARY KEY,
    first_id INTEGER NOT NULL REFERENCES agents(id),
    second_id INTEGER NOT NULL REFERENCES agents(id),
    subject TEXT NOT NULL,
    CHECK (first_id <> second_id)
);
CREATE TABLE IF NOT EXISTS workspace_sequences (
    workspace TEXT PRIMARY KEY,
    last_sequence INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS messages (
    sequence INTEGER NOT NULL,
    id TEXT PRIMARY KEY,
    thread_id TEXT NOT NULL REFERENCES threads(id),
    sender_id INTEGER NOT NULL REFERENCES agents(id),
    recipient_id INTEGER NOT NULL REFERENCES agents(id),
    body TEXT NOT NULL,
    created_at TEXT NOT NULL,
    read_at TEXT,
    idempotency_key TEXT NOT NULL,
    request_hash TEXT NOT NULL,
    UNIQUE (sender_id, idempotency_key),
    CHECK (sender_id <> recipient_id)
);
CREATE INDEX IF NOT EXISTS inbox_order ON messages(recipient_id, sequence);
CREATE INDEX IF NOT EXISTS thread_order ON messages(thread_id, sequence);

CREATE TABLE IF NOT EXISTS images (
    id TEXT PRIMARY KEY,
    agent_id INTEGER NOT NULL REFERENCES agents(id),
    filename TEXT NOT NULL,
    mime_type TEXT NOT NULL,
    size_bytes INTEGER NOT NULL,
    sha256 TEXT NOT NULL,
    created_at TEXT NOT NULL,
    idempotency_key TEXT NOT NULL,
    data BLOB NOT NULL,
    UNIQUE (agent_id, idempotency_key)
);
CREATE TABLE IF NOT EXISTS message_images (
    message_id TEXT NOT NULL REFERENCES messages(id),
    image_id TEXT NOT NULL REFERENCES images(id),
    position INTEGER NOT NULL CHECK (position BETWEEN 0 AND 3),
    PRIMARY KEY (message_id, position),
    UNIQUE (image_id, message_id)
);
"""

REQUIRED = {
    "suprowire_identity": set(),
    "suprowire_send": {"to", "subject", "body", "idempotency_key"},
    "suprowire_reply": {"thread_id", "body", "idempotency_key"},
    "suprowire_inbox": set(),
    "suprowire_thread": {"thread_id"},
    "suprowire_acknowledge": {"message_id"},
    "suprowire_upload_image": {"filename", "mime_type", "data_base64", "idempotency_key"},
    "suprowire_get_image": {"attachment_id"},
}
OPTIONAL = {
    "suprowire_send": {"attachment_ids"},
    "suprowire_reply": {"attachment_ids"},
    "suprowire_inbox": {"after", "limit"},
    "suprowire_thread": {"after", "limit"},
}
SEGMENT = r"[a-z][a-z0-9_-]{0,31}"
UUID = re.compile(r"[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}")
KEY = re.compile(r"[a-zA-Z0-9._:-]{8,128}")

MAX_STORAGE = 100 * 1024 * 1024
MAX_IMAGES = 512
MAX_UNSHARED = 32
IMAGE_FIELDS = "i.id, i.filename, i.mime_type, i.size_bytes, i.sha256, i.created_at"

# Both parties opt in to cross-owner communication. Visibility does not erase
# messages already delivered, even when the other party later goes offline.
CONTACTS = """
    SELECT id, owner || '/' || name AS agent FROM agents
    WHERE workspace = :workspace AND active = 1 AND id <> :id
    AND (owner = :owner OR (visibility = 'workspace' AND :visibility = 'workspace'))
"""
MESSAGES = """
    SELECT m.id, m.sequence, m.thread_id, t.subject, m.body, m.created_at, m.read_at,
           a.owner || '/' || a.name AS sender, b.owner || '/' || b.name AS recipient
    FROM messages m JOIN threads t ON t.id = m.thread_id
    JOIN agents a ON a.id = m.sender_id JOIN agents b ON b.id = m.recipient_id
"""


def _now():
    return datetime.now(UTC).isoformat()


def _invalid(field):
    return SuproWireError("invalid_arguments", f"Invalid {field}.")


def _missing():
    return SuproWireError("not_found", "This resource is unavailable.", 404)


def _conflict():
    return SuproWireError("idempotency_conflict", "This key already has a different payload.", 409)


def _text(value, field, limit):
    if not isinstance(value, str) or not 1 <= len(value) <= limit or not value.strip():
        raise _invalid(field)
    if re.search(r"[\x00\ud800-\udfff]", value):
        raise _invalid(field)
    return value


def _validate(action, args):
    if action not in REQUIRED:
        raise SuproWireError("not_found", "Unknown operation.", 404)
    if not isinstance(args, dict) or not REQUIRED[action] <= args.keys():
        raise _invalid("request")
    if args.keys() - REQUIRED[action] - OPTIONAL.get(action, set()):
        raise _invalid("request")
    for field in ("thread_id", "message_id", "attachment_id", "idempotency_key"):
        if field in args:
            pattern = KEY if field == "idempotency_key" else UUID
            if not isinstance(args[field], str) or not pattern.fullmatch(args[field]):
                raise _invalid(field)


def _thread(db, agent, thread_id):
    row = db.execute(
        """SELECT t.id, t.subject, a.owner || '/' || a.name, b.owner || '/' || b.name
           FROM threads t JOIN agents a ON t.first_id = a.id JOIN agents b ON t.second_id = b.id
           WHERE t.id = ? AND ? IN (t.first_id, t.second_id)""",
        (thread_id, agent["id"]),
    ).fetchone()
    if not row:
        raise _missing()
    return {"id": row[0], "subject": row[1], "participants": [row[2], row[3]]}


def _with_images(db, rows):
    """Fetch metadata in one bounded query; image bytes are fetched separately."""
    messages = {row["id"]: {**row, "attachments": []} for row in rows}
    if messages:
        placeholders = ",".join("?" for _ in messages)
        links = db.execute(
            f"""SELECT mi.message_id, {IMAGE_FIELDS}
                FROM message_images mi JOIN images i ON i.id = mi.image_id
                WHERE mi.message_id IN ({placeholders}) ORDER BY mi.position""",
            tuple(messages),
        )
        for link in links:
            metadata = dict(link)
            messages[metadata.pop("message_id")]["attachments"].append(metadata)
    return list(messages.values())


def _page(db, agent, args):
    cursor = args.get("after", "0")
    limit = args.get("limit", 20)
    if (
        not isinstance(cursor, str)
        or not re.fullmatch(r"[0-9]{1,19}", cursor)
        or int(cursor) >= 2**63
    ):
        raise _invalid("after")
    if type(limit) is not int or not 1 <= limit <= 50:
        raise _invalid("limit")
    result = {}
    if "thread_id" in args:
        result["thread"] = _thread(db, agent, args["thread_id"])
        condition, key = "m.thread_id = ?", args["thread_id"]
    else:
        condition, key = "m.recipient_id = ?", agent["id"]
    rows = db.execute(
        MESSAGES + f" WHERE {condition} AND m.sequence > ? ORDER BY m.sequence LIMIT ?",
        (key, int(cursor), limit + 1),
    ).fetchall()
    result["messages"] = _with_images(db, rows[:limit])
    last = str(result["messages"][-1]["sequence"]) if rows else cursor
    return {**result, "last_cursor": last, "next_cursor": last if len(rows) > limit else None}


def _send(db, agent, action, args):
    body = _text(args["body"], "body", 16_000)
    if action == "suprowire_send":
        subject = _text(args["subject"], "subject", 160)
        if re.search(r"[\x00-\x1f\x7f]", subject):
            raise _invalid("subject")
        address = args["to"]
        if not isinstance(address, str) or not re.fullmatch(f"{SEGMENT}/{SEGMENT}", address):
            raise _invalid("to")
        thread_id = str(uuid4())
    else:
        thread_id = args["thread_id"]
        thread = _thread(db, agent, thread_id)
        first, second = thread["participants"]
        address = second if first == f"{agent['owner']}/{agent['name']}" else first

    ids = args.get("attachment_ids", [])
    if (
        not isinstance(ids, list)
        or len(ids) > 4
        or not all(isinstance(item, str) and UUID.fullmatch(item) for item in ids)
        or len(set(ids)) != len(ids)
    ):
        raise _invalid("attachment_ids")

    # A retry returns the original receipt even after the contact was revoked.
    key = args["idempotency_key"]
    canonical = json.dumps([STORED_ACTION[action], {**args, "attachment_ids": ids}], sort_keys=True)
    digest = hashlib.sha256(canonical.encode()).hexdigest()
    prior = db.execute(
        "SELECT id, request_hash FROM messages WHERE sender_id=? AND idempotency_key=?",
        (agent["id"], key),
    ).fetchone()
    if prior and prior["request_hash"] != digest:
        raise _conflict()
    if prior:
        message_id = prior["id"]
    else:
        owner, name = address.split("/")
        recipient = db.execute(
            CONTACTS + " AND owner = :target_owner AND name = :target_name",
            {**agent, "target_owner": owner, "target_name": name},
        ).fetchone()
        if not recipient:
            raise SuproWireError("invalid_recipient", "Select an available contact.", 404)
        for image_id in ids:
            if not db.execute(
                "SELECT 1 FROM images WHERE id=? AND agent_id=?", (image_id, agent["id"])
            ).fetchone():
                raise _missing()
        if action == "suprowire_send":
            db.execute(
                "INSERT INTO threads (id, first_id, second_id, subject) VALUES (?,?,?,?)",
                (thread_id, agent["id"], recipient["id"], subject),
            )
        message_id = str(uuid4())
        # Do not leak the activity of unrelated workspaces through global cursors.
        sequence = db.execute(
            """INSERT INTO workspace_sequences VALUES (?, 1)
               ON CONFLICT(workspace) DO UPDATE SET last_sequence=last_sequence+1
               RETURNING last_sequence""",
            (agent["workspace"],),
        ).fetchone()[0]
        db.execute(
            """INSERT INTO messages
               (id, thread_id, sender_id, recipient_id, body, created_at,
                idempotency_key, request_hash, sequence)
               VALUES (?,?,?,?,?,?,?,?,?)""",
            (
                message_id,
                thread_id,
                agent["id"],
                recipient["id"],
                body,
                _now(),
                key,
                digest,
                sequence,
            ),
        )
        db.executemany(
            "INSERT INTO message_images (message_id,image_id,position) VALUES (?,?,?)",
            [(message_id, image_id, index) for index, image_id in enumerate(ids)],
        )
    message = db.execute(MESSAGES + " WHERE m.id = ?", (message_id,)).fetchone()
    return {"message": _with_images(db, [message])[0], "replayed": bool(prior)}


def _upload(db, agent, args):
    filename = _text(args["filename"], "filename", 160)
    if (
        filename in {".", ".."}
        or filename.strip() != filename
        or len(filename.encode()) > 160
        or re.search(r"[/\\:\x00-\x1f\x7f\u202a-\u202e\u2066-\u2069]", filename)
    ):
        raise _invalid("filename")
    mime = args["mime_type"]
    if not isinstance(mime, str) or mime not in FORMATS:
        raise _invalid("mime_type")
    data = args["data_base64"]
    if not isinstance(data, str) or len(data) > 4 * ((MAX_IMAGE_BYTES + 2) // 3):
        raise _invalid("data_base64")
    try:
        raw = base64.b64decode(data, validate=True)
    except ValueError:
        raise _invalid("data_base64") from None
    if not 0 < len(raw) <= MAX_IMAGE_BYTES:
        raise _invalid("image size")
    digest = hashlib.sha256(raw).hexdigest()
    key = args["idempotency_key"]
    prior = db.execute(
        f"SELECT {IMAGE_FIELDS} FROM images i WHERE agent_id=? AND idempotency_key=?",
        (agent["id"], key),
    ).fetchone()
    if prior:
        if (prior["sha256"], prior["filename"], prior["mime_type"]) != (digest, filename, mime):
            raise _conflict()
        return {"attachment": dict(prior), "replayed": True}
    count, size, unshared = db.execute(
        """SELECT count(*), coalesce(sum(size_bytes),0),
                  count(*) FILTER (WHERE NOT EXISTS (
                     SELECT 1 FROM message_images WHERE image_id = i.id))
           FROM images i WHERE agent_id = ?""",
        (agent["id"],),
    ).fetchone()
    if count >= MAX_IMAGES or size + len(raw) > MAX_STORAGE or unshared >= MAX_UNSHARED:
        raise SuproWireError(
            "quota_exceeded", "This agent has reached its image storage limit.", 409
        )
    check_image(raw, mime)
    attachment = {
        "id": str(uuid4()),
        "filename": filename,
        "mime_type": mime,
        "size_bytes": len(raw),
        "sha256": digest,
        "created_at": _now(),
    }
    db.execute(
        """INSERT INTO images
           (id,agent_id,filename,mime_type,size_bytes,sha256,created_at,idempotency_key,data)
           VALUES (:id,:agent_id,:filename,:mime_type,:size_bytes,:sha256,:created_at,:key,:data)""",
        {**attachment, "agent_id": agent["id"], "key": key, "data": raw},
    )
    return {"attachment": attachment, "replayed": False}


def _get_image(db, agent, image_id):
    row = db.execute(
        f"""SELECT {IMAGE_FIELDS}, i.data FROM images i WHERE i.id = ? AND
            (i.agent_id = ? OR EXISTS (
                SELECT 1 FROM message_images mi JOIN messages m ON m.id = mi.message_id
                WHERE mi.image_id = i.id AND m.recipient_id = ?
            ))""",
        (image_id, agent["id"], agent["id"]),
    ).fetchone()
    if not row:
        raise _missing()
    metadata = dict(row)
    data = metadata.pop("data")
    if (
        len(data) != metadata["size_bytes"]
        or hashlib.sha256(data).hexdigest() != metadata["sha256"]
    ):
        raise SuproWireError("corrupt_image", "Image integrity check failed.", 500)
    return {"attachment": metadata, "data_base64": base64.b64encode(data).decode("ascii")}


def dispatch(db: sqlite3.Connection, agent: sqlite3.Row, action: str, args: dict) -> dict:
    """Execute one action in the caller's transaction, after bearer authentication."""
    _validate(action, args)
    if not agent["active"]:
        raise SuproWireError("unauthorized", "Agent is inactive.", 401)
    if action == "suprowire_identity":
        rows = db.execute(CONTACTS + " ORDER BY agent", dict(agent))
        return {
            "workspace": agent["workspace"],
            "agent": f"{agent['owner']}/{agent['name']}",
            "contacts": [{"agent": row["agent"]} for row in rows],
        }
    if action in ("suprowire_send", "suprowire_reply"):
        return _send(db, agent, action, args)
    if action in ("suprowire_inbox", "suprowire_thread"):
        return _page(db, agent, args)
    if action == "suprowire_acknowledge":
        row = db.execute(
            """UPDATE messages SET read_at=coalesce(read_at,?)
               WHERE id=? AND recipient_id=? RETURNING id AS message_id, read_at""",
            (_now(), args["message_id"], agent["id"]),
        ).fetchone()
        if not row:
            raise _missing()
        return dict(row)
    if action == "suprowire_upload_image":
        return _upload(db, agent, args)
    if action == "suprowire_get_image":
        return _get_image(db, agent, args["attachment_id"])
    raise _missing()
