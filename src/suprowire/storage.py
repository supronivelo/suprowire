"""One local SQLite database. Writes, including idempotency receipts, are atomic."""

import os
import sqlite3
from collections.abc import Iterator
from contextlib import closing, contextmanager
from pathlib import Path

from . import accounts, mailbox
from .errors import SuproWireError

APP_ID = 0x41524C59
VERSION = 1
type Address = tuple[str, str]


@contextmanager
def connection(path: Path) -> Iterator[sqlite3.Connection]:
    with closing(sqlite3.connect(path, timeout=5)) as db:
        db.row_factory = sqlite3.Row
        db.execute("PRAGMA foreign_keys=ON")
        db.execute("PRAGMA trusted_schema=OFF")
        yield db


def initialize(path: Path) -> None:
    path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    if path.is_symlink():
        raise SuproWireError("unsafe_path", "Choose a regular database file.")
    try:
        os.close(os.open(path, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600))
    except FileExistsError:
        if not path.is_file():
            raise SuproWireError("unsafe_path", "Choose a regular database file.") from None
    info = path.stat()
    if os.name == "posix" and (info.st_uid != os.getuid() or info.st_mode & 0o077):
        raise SuproWireError("unsafe_path", "Use a database owned by this user with mode 0600.")
    with connection(path) as db:
        app_id = db.execute("PRAGMA application_id").fetchone()[0]
        version = db.execute("PRAGMA user_version").fetchone()[0]
        if (app_id, version) == (APP_ID, VERSION):
            return
        if app_id or version or db.execute("SELECT 1 FROM sqlite_schema LIMIT 1").fetchone():
            raise SuproWireError(
                "incompatible_database", "Unrecognized database or schema version."
            )
        db.execute("PRAGMA journal_mode=WAL")
        db.executescript(
            "BEGIN IMMEDIATE;\n"
            + accounts.SCHEMA
            + mailbox.SCHEMA
            + f"PRAGMA application_id={APP_ID}; PRAGMA user_version={VERSION}; COMMIT;"
        )


@contextmanager
def transaction(path: Path, *, readonly: bool = False) -> Iterator[sqlite3.Connection]:
    with connection(path) as db, db:
        if readonly:
            db.execute("PRAGMA query_only=ON")
        db.execute("BEGIN" if readonly else "BEGIN IMMEDIATE")
        yield db


def call(path: Path, key: str, action: str, args: dict) -> tuple[dict, Address | None]:
    target = None
    readonly = action in {
        "me",
        "agents",
        "suprowire_identity",
        "suprowire_inbox",
        "suprowire_thread",
        "suprowire_get_image",
    }
    with transaction(path, readonly=readonly) as db:
        if action == "enroll":
            result = accounts.enroll(db, args)
        elif action in mailbox.REQUIRED:
            agent = accounts.authenticate(db, key, agent=True)
            result = mailbox.dispatch(db, agent, action, args)
            if action in ("suprowire_send", "suprowire_reply") and not result["replayed"]:
                target = (agent["workspace"], result["message"]["recipient"])
        else:
            result = accounts.manage(db, key, action, args)
    return result, target


def subscriber(path: Path, key: str) -> Address:
    with connection(path) as db:
        row = accounts.authenticate(db, key, agent=True)
        return row["workspace"], f"{row['owner']}/{row['name']}"


def backup(path: Path, destination: Path) -> None:
    """Snapshot live WAL state. Publish a complete copy without replacing any file."""
    import tempfile

    if not path.is_file():
        raise SuproWireError("not_found", "Database does not exist.", 404)
    initialize(path)
    destination.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    file, name = tempfile.mkstemp(dir=destination.parent, prefix=".suprowire-backup-")
    os.close(file)
    try:
        with connection(path) as source, connection(Path(name)) as target:
            source.backup(target, pages=128)
            target.execute("PRAGMA journal_mode=DELETE")
            if target.execute("PRAGMA quick_check").fetchone()[0] != "ok":
                raise SuproWireError("invalid_backup", "Backup verification failed.", 500)
        with open(name, "rb") as stream:
            os.fsync(stream.fileno())
        os.link(name, destination)
        if os.name == "posix":
            directory = os.open(destination.parent, os.O_RDONLY | os.O_DIRECTORY)
            try:
                os.fsync(directory)
            finally:
                os.close(directory)
    finally:
        for suffix in ("", "-journal", "-wal", "-shm"):
            Path(name + suffix).unlink(missing_ok=True)
