"""Invitation-based workspace membership and independently revocable agent keys."""

import hashlib
import re
import secrets
import sqlite3
import time
from datetime import UTC, datetime

from .errors import SuproWireError

SEGMENT = re.compile(r"[a-z][a-z0-9_-]{0,31}")
TOKEN = re.compile(r"[A-Za-z0-9_-]{43}")
DEFAULT_TTL = 24 * 3600

SCHEMA = """
CREATE TABLE IF NOT EXISTS issued_keys (
    digest TEXT PRIMARY KEY
);
CREATE TABLE IF NOT EXISTS owners (
    workspace TEXT NOT NULL,
    owner TEXT NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('admin', 'member')),
    invitation_hash TEXT UNIQUE,
    claimed INTEGER NOT NULL DEFAULT 0 CHECK (claimed IN (0, 1)),
    expires INTEGER NOT NULL,
    token_hash TEXT UNIQUE REFERENCES issued_keys(digest),
    PRIMARY KEY (workspace, owner)
);
CREATE TABLE IF NOT EXISTS agents (
    id INTEGER PRIMARY KEY,
    workspace TEXT NOT NULL,
    owner TEXT NOT NULL,
    name TEXT NOT NULL,
    visibility TEXT NOT NULL CHECK (visibility IN ('private', 'workspace')),
    active INTEGER NOT NULL CHECK (active IN (0, 1)),
    token_hash TEXT UNIQUE REFERENCES issued_keys(digest),
    FOREIGN KEY (workspace, owner) REFERENCES owners(workspace, owner),
    UNIQUE (workspace, owner, name)
);
"""


def fields(args: dict, *required: str, optional: tuple[str, ...] = ()) -> None:
    if not set(required) <= args.keys() <= set(required + optional):
        raise SuproWireError("invalid_arguments", "Unexpected or missing fields.")


def segment(value: object) -> str:
    if not isinstance(value, str) or not SEGMENT.fullmatch(value):
        raise SuproWireError("invalid_name", "Expected a name matching [a-z][a-z0-9_-]{0,31}.")
    return value


def digest(value: object) -> str:
    if not isinstance(value, str) or not TOKEN.fullmatch(value):
        raise SuproWireError("invalid_key", "Expected a 32-byte URL-safe key.")
    return hashlib.sha256(value.encode("ascii")).hexdigest()


def issue(db: sqlite3.Connection, key: str) -> None:
    # Keep retired hashes as tombstones. A delayed register/rotate request cannot
    # bring a compromised token back to life, even under a different address.
    if not db.execute("INSERT OR IGNORE INTO issued_keys VALUES (?)", (key,)).rowcount:
        raise SuproWireError("key_reused", "Use a fresh key for this operation.", 409)


def revoke_owner(db: sqlite3.Connection, workspace: str, owner: str) -> None:
    who = (segment(workspace), segment(owner))
    if not db.execute(
        """UPDATE owners SET token_hash=NULL, invitation_hash=NULL, expires=0
           WHERE workspace=? AND owner=?""",
        who,
    ).rowcount:
        raise SuproWireError("not_found", "Owner not found.", 404)
    db.execute("UPDATE agents SET active=0, token_hash=NULL WHERE workspace=? AND owner=?", who)


def invite(db: sqlite3.Connection, workspace: str, owner: str, *, mode: str = "invite") -> dict:
    who = (segment(workspace), segment(owner))
    row = db.execute("SELECT * FROM owners WHERE workspace=? AND owner=?", who).fetchone()
    now = int(time.time())
    role = "member"
    if mode == "bootstrap":
        if db.execute("SELECT 1 FROM owners WHERE workspace=?", (workspace,)).fetchone():
            raise SuproWireError("already_exists", "This workspace already exists.", 409)
        role = "admin"
    elif mode == "recover":
        revoke_owner(db, workspace, owner)
        role = row["role"]
    elif mode == "invite":
        # Admins may re-issue expired invitations, never take over active
        # accounts, disabled accounts, or invitations to the admin account.
        if row and (
            row["claimed"]
            or not row["invitation_hash"]
            or row["expires"] > now
            or row["role"] != "member"
        ):
            raise SuproWireError("already_exists", "This name is already assigned.", 409)
    else:
        raise ValueError("Invalid invitation mode")
    raw = secrets.token_urlsafe(32)
    expires = now + DEFAULT_TTL
    db.execute(
        """INSERT INTO owners(workspace, owner, role, invitation_hash, expires)
           VALUES (?, ?, ?, ?, ?) ON CONFLICT(workspace, owner) DO UPDATE SET
           invitation_hash=excluded.invitation_hash, expires=excluded.expires""",
        (*who, role, digest(raw), expires),
    )
    return {
        "workspace": workspace,
        "owner": owner,
        "invitation": raw,
        "expires_at": datetime.fromtimestamp(expires, UTC).isoformat(),
    }


def enroll(db: sqlite3.Connection, args: dict) -> dict:
    fields(args, "invitation", "token")
    invitation, key = digest(args["invitation"]), digest(args["token"])
    row = db.execute("SELECT * FROM owners WHERE invitation_hash=?", (invitation,)).fetchone()
    if (
        not row
        or row["token_hash"] not in (None, key)
        or (row["token_hash"] is None and row["expires"] <= time.time())
    ):
        raise SuproWireError("invalid_invitation", "Invitation unavailable or expired.", 403)
    if invitation == key:
        raise SuproWireError("key_reused", "Use a fresh key for this operation.", 409)
    if row["token_hash"] is None:
        issue(db, key)
        db.execute(
            "UPDATE owners SET token_hash=?, claimed=1 WHERE invitation_hash=?", (key, invitation)
        )
    return {k: row[k] for k in ("workspace", "owner", "role")}


def authenticate(db: sqlite3.Connection, key: str, *, agent: bool) -> sqlite3.Row:
    if agent:
        sql = "SELECT * FROM agents WHERE token_hash=? AND active=1"
    else:
        sql = "SELECT * FROM owners WHERE token_hash=?"
    row = db.execute(sql, (key,)).fetchone()
    if not row:
        raise SuproWireError(
            "unauthorized", "Valid credentials for this operation are required.", 401
        )
    return row


def public_agent(row: sqlite3.Row) -> dict:
    return {
        "agent": f"{row['owner']}/{row['name']}",
        "visibility": row["visibility"],
        "active": bool(row["active"]),
    }


def manage(db: sqlite3.Connection, key: str, action: str, args: dict) -> dict:
    if action == "me":
        fields(args)
        row = db.execute("SELECT * FROM agents WHERE token_hash=? AND active=1", (key,)).fetchone()
        if row:
            return {
                "workspace": row["workspace"],
                "owner": row["owner"],
                "role": "agent",
                "agent": public_agent(row)["agent"],
            }
    user = authenticate(db, key, agent=False)
    who = (user["workspace"], user["owner"])
    if action == "me":
        return {k: user[k] for k in ("workspace", "owner", "role")}
    if action == "invite":
        fields(args, "owner")
        if user["role"] != "admin":
            raise SuproWireError("forbidden", "Workspace administrator required.", 403)
        return invite(db, user["workspace"], args["owner"])
    if action == "agents":
        fields(args)
        rows = db.execute("SELECT * FROM agents WHERE workspace=? AND owner=? ORDER BY name", who)
        return {"agents": [public_agent(row) for row in rows]}

    match action:
        case "register":
            fields(args, "name", "token", optional=("visibility",))
        case "rotate":
            fields(args, "name", "token")
        case "visibility":
            fields(args, "name", "visibility")
        case "revoke":
            fields(args, "name")
        case _:
            raise SuproWireError("not_found", "Operation not found.", 404)
    name = segment(args["name"])
    visibility = args.get("visibility", "private")
    if visibility not in ("private", "workspace"):
        raise SuproWireError("invalid_visibility", "Choose private or workspace.")
    address = (*who, name)
    row = db.execute(
        "SELECT * FROM agents WHERE workspace=? AND owner=? AND name=?", address
    ).fetchone()
    if action != "register" and not row:
        raise SuproWireError("not_found", "No such agent under this account.", 404)

    if action == "register":
        new_key = digest(args["token"])
        if row:
            if row["token_hash"] != new_key or row["visibility"] != visibility:
                raise SuproWireError(
                    "already_exists", "Agent already exists. Rotate its key instead.", 409
                )
        else:
            issue(db, new_key)
            db.execute(
                """INSERT INTO agents(workspace,owner,name,visibility,active,token_hash)
                   VALUES (?,?,?,?,1,?)""",
                (*address, visibility, new_key),
            )
    elif action == "rotate":
        new_key = digest(args["token"])
        if row["token_hash"] != new_key:
            issue(db, new_key)
            db.execute("UPDATE agents SET token_hash=?, active=1 WHERE id=?", (new_key, row["id"]))
        visibility = row["visibility"]
    elif action == "revoke":
        db.execute("UPDATE agents SET active=0, token_hash=NULL WHERE id=?", (row["id"],))
        return {"workspace": who[0], "agent": f"{who[1]}/{name}", "active": False}
    else:
        db.execute("UPDATE agents SET visibility=? WHERE id=?", (visibility, row["id"]))
    return {"workspace": who[0], "agent": f"{who[1]}/{name}", "visibility": visibility}
