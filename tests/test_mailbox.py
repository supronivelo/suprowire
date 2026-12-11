"""Mailbox invariants for multiple agents, owners and workspaces."""

import base64
import hashlib
import io
import sqlite3
from contextlib import closing
from itertools import permutations
from uuid import uuid4

import pytest
from PIL import Image

from suprowire import accounts, mailbox
from suprowire.errors import SuproWireError


@pytest.fixture
def db():
    with closing(sqlite3.connect(":memory:")) as conn:
        conn.row_factory = sqlite3.Row
        conn.executescript("PRAGMA foreign_keys=ON;" + accounts.SCHEMA + mailbox.SCHEMA)
        for workspace in ("one", "two"):
            for owner in ("alice", "bob"):
                conn.execute(
                    "INSERT INTO owners (workspace,owner,role,expires) VALUES (?,?,'member',0)",
                    (workspace, owner),
                )
                for name in ("code", "review"):
                    conn.execute(
                        """INSERT INTO agents (workspace,owner,name,visibility,active)
                           VALUES (?,?,?,'workspace',1)""",
                        (workspace, owner, name),
                    )
        conn.commit()
        yield conn


def call(db, address, action, workspace="one", **args):
    with db:
        db.execute("BEGIN IMMEDIATE")
        row = db.execute(
            "SELECT * FROM agents WHERE workspace=? AND owner=? AND name=?",
            (workspace, *address.split("/")),
        ).fetchone()
        return mailbox.dispatch(db, row, "suprowire_" + action, args)


def send(db, sender="alice/code", recipient="bob/code", **changes):
    args = {
        "to": recipient,
        "subject": "Testing",
        "body": "Hello!",
        "idempotency_key": str(uuid4()),
    }
    return call(db, sender, "send", **(args | changes))


def upload_args(fmt="PNG", size=(10, 4), animated=False):
    with io.BytesIO() as data, Image.new("RGB", size, "red") as image:
        if animated:
            with Image.new("RGB", size, "blue") as second:
                image.save(data, format=fmt, save_all=True, append_images=[second])
        else:
            image.save(data, format=fmt)
        return {
            "filename": f"test.{fmt.lower()}",
            "mime_type": f"image/{fmt.lower()}",
            "data_base64": base64.b64encode(data.getvalue()).decode(),
            "idempotency_key": str(uuid4()),
        }


def test_four_independent_mailboxes_and_identical_addresses_in_other_workspace(db):
    agents = {"alice/code", "alice/review", "bob/code", "bob/review"}
    for sender, recipient in permutations(agents, 2):
        result = send(
            db, sender, recipient, idempotency_key=f"request-{recipient.replace('/', '-')}"
        )
        assert not result["replayed"]
        assert result["message"]["sender"] == sender
        assert result["message"]["recipient"] == recipient

    for address in agents:
        assert call(db, address, "identity") == {
            "workspace": "one",
            "agent": address,
            "contacts": [{"agent": other} for other in sorted(agents - {address})],
        }
        page = call(db, address, "inbox")
        assert len(page["messages"]) == 3
        assert {m["sender"] for m in page["messages"]} == agents - {address}
        assert call(db, address, "inbox", workspace="two")["messages"] == []
        with pytest.raises(SuproWireError, match="contact"):
            send(db, address, address)


def test_discovery_and_sends_require_mutual_visibility_even_in_existing_threads(db):
    original = send(db, idempotency_key="stable-key")["message"]
    with db:
        db.execute("UPDATE agents SET visibility='private' WHERE owner='alice' AND name='code'")
    assert call(db, "alice/code", "identity")["contacts"] == [{"agent": "alice/review"}]
    assert {"agent": "alice/code"} not in call(db, "bob/code", "identity")["contacts"]
    assert send(db, recipient="alice/review")["message"]["sender"] == "alice/code"
    for address, target in [("alice/code", "bob/code"), ("bob/code", "alice/code")]:
        with pytest.raises(SuproWireError, match="contact"):
            send(db, address, target)
        with pytest.raises(SuproWireError, match="contact"):
            call(
                db,
                address,
                "reply",
                thread_id=original["thread_id"],
                body="More",
                idempotency_key="new-reply",
            )
        history = call(db, address, "thread", thread_id=original["thread_id"])
        assert history["messages"] == [original]
    assert send(db, idempotency_key="stable-key") == {"message": original, "replayed": True}
    with db:
        db.execute("UPDATE agents SET active=0 WHERE owner='alice' AND name='review'")
    assert call(db, "alice/code", "identity")["contacts"] == []
    with pytest.raises(SuproWireError, match="contact"):
        send(db, recipient="alice/review")
    with pytest.raises(SuproWireError) as err:
        call(db, "alice/review", "inbox")
    assert err.value.status == 401


def test_replay_conflict_paging_and_receipts(db):
    key = str(uuid4())
    first = send(db, idempotency_key=key)["message"]
    assert send(db, idempotency_key=key, attachment_ids=[]) == {"message": first, "replayed": True}
    for change in ({"body": "oops"}, {"subject": "changed"}, {"to": "alice/review"}):
        with pytest.raises(SuproWireError) as err:
            send(db, idempotency_key=key, **change)
        assert err.value.code == "idempotency_conflict"
    tid = first["thread_id"]
    reply = {"thread_id": tid, "body": "Yes", "idempotency_key": key}
    second = call(db, "bob/code", "reply", **reply)["message"]
    assert second["recipient"] == "alice/code"
    assert call(db, "bob/code", "reply", **reply)["replayed"]
    with pytest.raises(SuproWireError, match="different payload"):
        call(db, "alice/code", "reply", **reply)
    third = call(db, "alice/code", "reply", **(reply | {"idempotency_key": "more-mail"}))["message"]
    assert third["recipient"] == "bob/code"

    page = call(db, "bob/code", "inbox", limit=1)
    assert page["messages"] == [first]
    assert page["next_cursor"] == page["last_cursor"] == str(first["sequence"])
    page = call(db, "bob/code", "inbox", limit=1, after=page["next_cursor"])
    assert page["next_cursor"] is None and page["messages"] == [third]
    assert call(db, "bob/code", "inbox", after=page["last_cursor"]) == {
        "messages": [],
        "next_cursor": None,
        "last_cursor": page["last_cursor"],
    }

    history = call(db, "alice/code", "thread", thread_id=tid, limit=2)
    assert history["thread"] == {
        "id": tid,
        "participants": ["alice/code", "bob/code"],
        "subject": "Testing",
    }
    assert history["messages"] == [first, second]
    assert history["next_cursor"] == str(second["sequence"])
    assert all(m["read_at"] is None for m in [first, second, third])
    for address in ("alice/code", "bob/review"):
        with pytest.raises(SuproWireError):
            call(db, address, "acknowledge", message_id=first["id"])
    receipt = call(db, "bob/code", "acknowledge", message_id=first["id"])
    assert receipt["read_at"] and receipt == call(
        db, "bob/code", "acknowledge", message_id=first["id"]
    )
    assert (
        call(db, "alice/code", "thread", thread_id=tid)["messages"][0]["read_at"]
        == receipt["read_at"]
    )


def test_thread_and_image_access_only_for_exact_participants(db):
    args = upload_args()
    file = call(db, "alice/code", "upload_image", **args)["attachment"]
    assert file["sha256"] == hashlib.sha256(base64.b64decode(args["data_base64"])).hexdigest()
    assert call(db, "alice/code", "upload_image", **args)["replayed"]
    with pytest.raises(SuproWireError, match="different payload"):
        call(db, "alice/code", "upload_image", **(args | {"filename": "other.png"}))
    with pytest.raises(SuproWireError):
        call(db, "bob/code", "get_image", attachment_id=file["id"])

    other = call(db, "alice/code", "upload_image", **upload_args("JPEG"))["attachment"]
    ids = [other["id"], file["id"]]
    message = send(db, attachment_ids=ids, idempotency_key="test-key")["message"]
    assert message["attachments"] == [other, file]
    assert "data_base64" not in file
    with pytest.raises(SuproWireError, match="different payload"):
        send(db, attachment_ids=ids[::-1], idempotency_key="test-key")
    assert call(db, "bob/code", "inbox")["messages"] == [message]

    for address in ["alice/code", "bob/code"]:
        actual = call(db, address, "get_image", attachment_id=file["id"])
        assert actual == {"attachment": file, "data_base64": args["data_base64"]}
    for workspace, address in [
        ("one", "alice/review"),
        ("one", "bob/review"),
        ("two", "alice/code"),
    ]:
        for op, payload in [
            ("thread", {"thread_id": message["thread_id"]}),
            (
                "reply",
                {"thread_id": message["thread_id"], "body": "x", "idempotency_key": "test-key"},
            ),
            ("get_image", {"attachment_id": file["id"]}),
            ("acknowledge", {"message_id": message["id"]}),
        ]:
            with pytest.raises(SuproWireError) as err:
                call(db, address, op, workspace=workspace, **payload)
            assert err.value.status == 404
    # Reading an attachment does not authorize forwarding or republishing it.
    with pytest.raises(SuproWireError):
        send(db, "bob/code", "alice/review", attachment_ids=ids)
    with pytest.raises(SuproWireError):
        send(db, attachment_ids=[file["id"], file["id"]])
    assert db.execute("SELECT COUNT(*) FROM threads").fetchone()[0] == 1
    with db:
        db.execute("UPDATE images SET data=zeroblob(size_bytes) WHERE id=?", (file["id"],))
    with pytest.raises(SuproWireError, match="integrity"):
        call(db, "bob/code", "get_image", attachment_id=file["id"])


@pytest.mark.parametrize("fmt", ["JPEG", "PNG", "WEBP"])
def test_accept_only_complete_static_images_with_matching_mime(db, fmt):
    valid = upload_args(fmt)
    assert not call(db, "alice/code", "upload_image", **valid)["replayed"]
    invalid = [
        {"filename": "../upload.png"},
        {"filename": "x\\path.jpg"},
        {"filename": "a\x00.png"},
        {"mime_type": "image/gif"},
        {"mime_type": "image/jpeg" if fmt == "PNG" else "image/png"},
        {"data_base64": "!!!"},
        {"data_base64": "AAAA"},
        {"data_base64": valid["data_base64"][:32]},
    ]
    if fmt != "JPEG":
        invalid.append(upload_args(fmt, animated=True))
    for changes in invalid:
        with pytest.raises(SuproWireError) as err:
            call(
                db,
                "alice/code",
                "upload_image",
                **(valid | changes | {"idempotency_key": str(uuid4())}),
            )
        assert err.value.code == "invalid_arguments"
    assert db.execute("SELECT COUNT(*) FROM images").fetchone()[0] == 1


def test_image_limits_and_distinct_quotas_per_agent(db, monkeypatch):
    with pytest.raises(SuproWireError, match="dimensions"):
        call(db, "alice/code", "upload_image", **upload_args(size=(8193, 1)))
    monkeypatch.setattr(mailbox, "MAX_UNSHARED", 1)
    args = upload_args()
    first = call(db, "alice/code", "upload_image", **args)["attachment"]
    assert call(db, "alice/code", "upload_image", **args)["replayed"]
    with pytest.raises(SuproWireError, match="limit"):
        call(db, "alice/code", "upload_image", **upload_args())
    call(db, "alice/review", "upload_image", **args)
    send(db, attachment_ids=[first["id"]])
    monkeypatch.setattr(mailbox, "MAX_STORAGE", first["size_bytes"])
    with pytest.raises(SuproWireError, match="limit"):
        call(db, "alice/code", "upload_image", **upload_args())
    monkeypatch.setattr(mailbox, "MAX_STORAGE", first["size_bytes"] * 2)
    call(db, "alice/code", "upload_image", **upload_args())


@pytest.mark.parametrize(
    ("action", "args"),
    [
        ("inbox", {"after": 2}),
        ("inbox", {"after": "9" * 20}),
        ("inbox", {"after": "1.0"}),
        ("inbox", {"limit": False}),
        ("inbox", {"limit": 51}),
        ("inbox", {"limit": 0}),
        ("thread", {"thread_id": "id"}),
        ("thread", {}),
        ("identity", {"workspace_id": "other"}),
        ("get_image", {"attachment_id": None}),
        ("acknowledge", {"message_id": ["id"]}),
    ],
)
def test_strict_request_schema(db, action, args):
    with pytest.raises(SuproWireError) as err:
        call(db, "alice/code", action, **args)
    assert err.value.code == "invalid_arguments"


def test_reject_spoofing_and_malformed_sends(db):
    for changes in (
        {"body": " "},
        {"body": "\ud800"},
        {"body": "x" * 16_001},
        {"body": {}},
        {"sender_id": 3},
        {"subject": "\rtest"},
        {"subject": "x" * 161},
        {"to": "two/bob/code"},
        {"to": None},
        {"attachment_ids": [[]]},
        {"idempotency_key": "a"},
        {"attachment_ids": [str(uuid4()) for _ in range(5)]},
    ):
        with pytest.raises(SuproWireError) as err:
            send(db, **changes)
        assert err.value.code == "invalid_arguments"
    assert db.execute("SELECT COUNT(*) FROM messages").fetchone()[0] == 0


def test_interrupted_link_rolls_back_thread_message_and_receipt(db):
    upload = call(db, "alice/code", "upload_image", **upload_args())
    args = {"attachment_ids": [upload["attachment"]["id"]], "idempotency_key": "interrupted-write"}
    db.executescript(
        """CREATE TEMP TRIGGER fail_link BEFORE INSERT ON message_images
           BEGIN SELECT RAISE(FAIL, 'interrupted'); END;"""
    )
    with pytest.raises(sqlite3.IntegrityError, match="interrupted"):
        send(db, **args)
    assert db.execute("SELECT COUNT(*) FROM threads").fetchone()[0] == 0
    assert not call(db, "bob/code", "inbox")["messages"]
    with pytest.raises(SuproWireError):
        call(db, "bob/code", "get_image", attachment_id=args["attachment_ids"][0])
    db.execute("DROP TRIGGER fail_link")
    message = send(db, **args)
    assert not message["replayed"]
    assert send(db, **args)["replayed"]
    assert call(db, "bob/code", "inbox")["messages"] == [message["message"]]


def test_five_mib_inclusive_with_valid_png_chunk(db):
    # A private ancillary chunk fills the file without excessive pixel allocation.
    import struct
    import zlib

    args = upload_args()
    tiny = base64.b64decode(args["data_base64"])
    size = 5 * 1024 * 1024 - len(tiny) - 12
    chunk = b"vpAg" + bytes(size)
    raw = (
        tiny[:-12]
        + struct.pack(">I", size)
        + chunk
        + struct.pack(">I", zlib.crc32(chunk))
        + tiny[-12:]
    )
    assert len(raw) == 5 * 1024 * 1024
    args["data_base64"] = base64.b64encode(raw).decode()
    saved = call(db, "alice/code", "upload_image", **args)["attachment"]
    assert saved["size_bytes"] == len(raw) and saved["sha256"] == hashlib.sha256(raw).hexdigest()
    args.update(idempotency_key=str(uuid4()), data_base64=base64.b64encode(raw + b"x").decode())
    with pytest.raises(SuproWireError, match="size"):
        call(db, "alice/code", "upload_image", **args)


def test_workspace_sequences_are_independent(db):
    assert send(db)["message"]["sequence"] == 1
    assert send(db)["message"]["sequence"] == 2
    assert send(db, workspace="two")["message"]["sequence"] == 1
    assert send(db)["message"]["sequence"] == 3
