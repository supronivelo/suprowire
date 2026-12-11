"""Integration tests against a local instance with a fresh on-disk database."""

import asyncio
import base64
import hashlib
import io
import json
import secrets
import sqlite3
from contextlib import aclosing
from pathlib import Path

import aiohttp
import pytest
from aiohttp.test_utils import TestServer
from PIL import Image

from suprowire import accounts, storage
from suprowire.client import Client, ClientError
from suprowire.errors import SuproWireError
from suprowire.server import MAX_REQUEST, create_app


def key():
    return secrets.token_urlsafe(32)


def create_owner(path: Path, workspace="alpha", owner="alice"):
    with storage.transaction(path) as db:
        return accounts.invite(db, workspace, owner, mode="bootstrap")["invitation"]


@pytest.fixture
async def service(tmp_path):
    path = tmp_path / "db.sqlite"
    async with TestServer(create_app(path)) as server:
        yield str(server.make_url("/")), path


async def enrolled(url, path, workspace="alpha"):
    invitation = create_owner(path, workspace)
    token = key()
    async with Client(url) as anonymous:
        await anonymous.call("enroll", {"invitation": invitation, "token": token})
    return token


async def register(owner, name, visibility="private"):
    token = key()
    await owner.call("register", {"name": name, "visibility": visibility, "token": token})
    return token


async def denied(client, action, args, status=401):
    with pytest.raises(ClientError) as failure:
        await client.call(action, args)
    assert failure.value.status == status


async def test_bootstrap_invites_and_replay(service):
    url, path = service
    invitation = create_owner(path)
    with pytest.raises(SuproWireError, match="already exists"):
        create_owner(path, owner="other")
    token = key()
    payload = {"invitation": invitation, "token": token}
    async with Client(url) as anonymous:
        result = await anonymous.call("enroll", payload)
        assert result == {"workspace": "alpha", "owner": "alice", "role": "admin"}
        assert await anonymous.call("enroll", payload) == result
        await denied(anonymous, "enroll", dict(payload, token=key()), 403)
    async with Client(url, token) as admin:
        await denied(admin, "suprowire_inbox", {})
        await denied(admin, "invite", {"owner": "Bob@alpha"}, 400)
        invite = await admin.call("invite", {"owner": "bob"})
        await denied(admin, "invite", {"owner": "bob"}, 409)
        member = key()
        async with Client(url) as anonymous:
            await anonymous.call("enroll", {"invitation": invite["invitation"], "token": member})
        async with Client(url, member) as bob:
            await denied(bob, "invite", {"owner": "eve"}, 403)
            await denied(bob, "register", {"name": "new", "token": member}, 409)
            assert (await bob.call("me", {}))["role"] == "member"
        await denied(admin, "invite", {"owner": "bob"}, 409)
        pending = await admin.call("invite", {"owner": "eve"})
        with storage.transaction(path) as db:
            db.execute("UPDATE owners SET expires=0 WHERE owner='eve'")
        await denied(admin, "enroll", {"invitation": pending["invitation"], "token": key()}, 403)
        assert (await admin.call("invite", {"owner": "eve"})) != pending

    _assert_no_secrets(path, (invitation, token, member, invite["invitation"]))


def _assert_no_secrets(path, secrets_to_check):
    for suffix in ("", "-wal"):
        file = Path(str(path) + suffix)
        if file.exists():
            data = file.read_bytes()
            for secret in secrets_to_check:
                assert secret.encode() not in data


async def test_workspace_isolation_and_key_rotation(service):
    url, path = service
    alice = await enrolled(url, path)
    other = await enrolled(url, path, "another")
    async with Client(url, alice) as admin, Client(url, other) as second:
        first = await register(admin, "code", "workspace")
        await register(second, "code", "workspace")
        await register(second, "foreign", "workspace")
        await register(admin, "review")
        async with Client(url, first) as code:
            identity = await code.call("suprowire_identity", {})
            assert identity["contacts"] == [{"agent": "alice/review"}]
            await denied(code, "agents", {})
            await denied(code, "register", {"name": "spoof", "token": key()})
            await denied(code, "suprowire_identity", {"owner": "alice"}, 400)
            await denied(admin, "register", {"name": "code", "token": key()}, 409)
            assert len((await admin.call("agents", {}))["agents"]) == 2
            rotated = key()
            payload = {"name": "code", "token": rotated}
            result = await admin.call("rotate", payload)
            assert await admin.call("rotate", payload) == result
            await denied(code, "suprowire_identity", {})
            await denied(admin, "rotate", {"name": "code", "token": first}, 409)
        async with Client(url, rotated) as current:
            assert (await current.call("me", {}))["agent"] == "alice/code"
            await admin.call("revoke", {"name": "code"})
            await denied(current, "me", {})
            await denied(admin, "rotate", payload, 409)
            await admin.call("rotate", {"name": "code", "token": key()})
            await denied(current, "me", {})


async def test_events_replay_isolation_and_concurrent_writes(service):
    url, path = service
    async with Client(url, await enrolled(url, path)) as admin:
        a = await register(admin, "code")
        b = await register(admin, "review")
        c = await register(admin, "docs")
        async with Client(url, a) as alice, Client(url, b) as bob, Client(url, c) as charlie:
            async with aclosing(bob.events()) as events, aclosing(charlie.events()) as other:
                assert await anext(events) == await anext(other) == "ready"
                async with aclosing(bob.events()) as duplicate:
                    with pytest.raises(ClientError) as conflict:
                        await anext(duplicate)
                    assert conflict.value.status == 409
                request = {
                    "to": "alice/review",
                    "body": "hello",
                    "subject": "changes",
                    "idempotency_key": key(),
                }
                sent = await asyncio.gather(
                    *(alice.call("suprowire_send", request) for _ in range(8))
                )
                assert sum(not s["replayed"] for s in sent) == 1
                assert len({s["message"]["id"] for s in sent}) == 1
                assert await asyncio.wait_for(anext(events), 2) == "inbox"
                messages = (await bob.call("suprowire_inbox", {}))["messages"]
                assert len(messages) == 1
                await denied(
                    charlie, "suprowire_thread", {"thread_id": messages[0]["thread_id"]}, 404
                )
                await denied(
                    charlie, "suprowire_acknowledge", {"message_id": messages[0]["id"]}, 404
                )
                await denied(alice, "suprowire_send", dict(request, body="something else"), 409)
                await admin.call("revoke", {"name": "review"})
                with pytest.raises(StopAsyncIteration):
                    await asyncio.wait_for(anext(events), 3)
                with pytest.raises(TimeoutError):
                    await asyncio.wait_for(anext(other), 0.1)
            async with aclosing(bob.events()) as rejected:
                with pytest.raises(ClientError) as unauthorized:
                    await anext(rejected)
                assert unauthorized.value.status == 401


async def test_disable_and_recovery(service):
    url, path = service
    admin_token = await enrolled(url, path)
    async with Client(url, admin_token) as owner:
        token = await register(owner, "test")
        with storage.transaction(path) as db:
            accounts.revoke_owner(db, "alpha", "alice")
        await denied(owner, "me", {})
        async with Client(url, token) as agent:
            await denied(agent, "suprowire_identity", {})
            with storage.transaction(path) as db:
                reset = accounts.invite(db, "alpha", "alice", mode="recover")
            fresh = key()
            async with Client(url) as guest:
                await guest.call("enroll", {"invitation": reset["invitation"], "token": fresh})
            async with Client(url, fresh) as recovered:
                assert (await recovered.call("me", {}))["role"] == "admin"
                assert not (await recovered.call("agents", {}))["agents"][0]["active"]
                await recovered.call("rotate", {"name": "test", "token": key()})
            await denied(owner, "me", {})
            await denied(agent, "suprowire_identity", {})


async def test_request_boundaries(service):
    url, path = service
    auth = {
        "Authorization": "Bearer " + await enrolled(url, path),
        "Content-Type": "application/json",
    }
    async with aiohttp.ClientSession(base_url=url) as http:
        async with http.get("/health") as response:
            assert response.status == 200
            assert await response.json() == {"service": "suprowire", "status": "ok", "api": 1}
        for route, data, headers, status in [
            ("me", b"{}", {}, 401),
            ("me", b"[]", auth, 400),
            ("me", b"{", auth, 400),
            ("me", b'{"x":true,"x":false}', auth, 400),
            ("me", b"{}", dict(auth, Origin="https://invalid.example"), 403),
            ("me?secret=yes", b"{}", auth, 403),
            ("me", b"{}", dict(auth, **{"Content-Type": "text/plain"}), 415),
            ("me", b" " * (MAX_REQUEST + 1), auth, 413),
            ("missing", b"{}", auth, 404),
        ]:
            async with http.post("/v1/" + route, data=data, headers=headers) as response:
                assert response.status == status
                assert response.headers["Cache-Control"] == "no-store"
                assert (await response.json())["error"]["code"]


def test_reopen_and_reject_unrelated_database(tmp_path):
    path = tmp_path / "suprowire.db"
    storage.initialize(path)
    create_owner(path)
    storage.initialize(path)
    with storage.connection(path) as db:
        assert db.execute("SELECT COUNT(*) FROM owners").fetchone()[0] == 1
        assert db.execute("PRAGMA foreign_key_check").fetchall() == []
    unrelated = tmp_path / "unrelated.db"
    with sqlite3.connect(unrelated) as other:
        other.execute("CREATE TABLE unrelated(a)")
    other.close()
    unrelated.chmod(0o600)
    with pytest.raises(SuproWireError, match="Unrecognized"):
        storage.initialize(unrelated)


async def test_expired_recovery_cannot_be_claimed_by_workspace_admin(service):
    url, path = service
    async with Client(url, await enrolled(url, path)) as admin:
        initial = await admin.call("invite", {"owner": "bob"})
        payload = {"invitation": initial["invitation"], "token": key()}
        async with Client(url) as anonymous:
            await anonymous.call("enroll", payload)
            with storage.transaction(path) as db:
                db.execute("UPDATE owners SET expires=0 WHERE owner='bob'")
            # Losing an enrollment response does not strand a user who saved the key.
            assert (await anonymous.call("enroll", payload))["owner"] == "bob"
            with storage.transaction(path) as db:
                accounts.invite(db, "alpha", "bob", mode="recover")
                db.execute("UPDATE owners SET expires=0 WHERE owner='bob'")
            await denied(admin, "invite", {"owner": "bob"}, 409)
            await denied(anonymous, "enroll", payload, 403)


def test_refuse_world_readable_database(tmp_path):
    import os

    if os.name != "posix":
        pytest.skip("POSIX permission bits")
    path = tmp_path / "suprowire.db"
    storage.initialize(path)
    path.chmod(0o644)
    with pytest.raises(SuproWireError, match="0600"):
        storage.initialize(path)


def test_snapshot_includes_wal_and_never_clobbers(tmp_path):
    source, dest = tmp_path / "live.db", tmp_path / "copy.db"
    storage.initialize(source)
    with storage.connection(source) as live:
        live.execute("PRAGMA wal_autocheckpoint=0")
        create_owner(source)
        storage.backup(source, dest)
        with storage.connection(dest) as snapshot:
            assert snapshot.execute("SELECT owner FROM owners").fetchone()[0] == "alice"
        create_owner(source, "beta")
        with pytest.raises(FileExistsError):
            storage.backup(source, dest)
        with storage.connection(dest) as snapshot:
            assert snapshot.execute("SELECT COUNT(*) FROM owners").fetchone()[0] == 1
        assert not list(tmp_path.glob(".suprowire-backup-*"))


async def test_v01_http_clients_and_stored_receipts(service):
    """Old and new names share authorization, image limits and a single receipt."""
    url, path = service
    async with Client(url, await enrolled(url, path)) as owner:
        await denied(owner, "relay_identity", {})
        sender = await register(owner, "code")
        recipient = await register(owner, "review")
        third = await register(owner, "qa")

    async with (
        Client(url, sender) as code,
        Client(url, recipient) as review,
        Client(url, third) as qa,
    ):
        assert await code.call("relay_identity", {}) == await code.call("suprowire_identity", {})
        with io.BytesIO() as data, Image.new("RGB", (300, 300)) as image:
            image.save(data, format="PNG", compress_level=0)
            encoded = base64.b64encode(data.getvalue()).decode()
        assert len(encoded) > MAX_REQUEST
        upload = {
            "filename": "test.png",
            "mime_type": "image/png",
            "data_base64": encoded,
            "idempotency_key": key(),
        }
        original = await code.call("relay_upload_image", upload)
        assert (await code.call("suprowire_upload_image", upload))["replayed"]
        image_id = original["attachment"]["id"]
        request = {
            "to": "alice/review",
            "subject": "Test",
            "body": "See attachment",
            "attachment_ids": [image_id],
            "idempotency_key": key(),
        }
        sent = (await code.call("relay_send", request))["message"]
        assert await code.call("suprowire_send", request) == {"message": sent, "replayed": True}
        assert (await review.call("relay_inbox", {}))["messages"] == [sent]
        attachment = {"attachment_id": image_id}
        assert (await review.call("relay_get_image", attachment))["data_base64"] == encoded
        await denied(qa, "relay_get_image", attachment, 404)
        thread = {"thread_id": sent["thread_id"]}
        await denied(qa, "relay_thread", thread, 404)
        receipt = {"message_id": sent["id"]}
        assert await review.call("relay_acknowledge", receipt) == await review.call(
            "suprowire_acknowledge", receipt
        )
        response = {**thread, "body": "Reviewed", "idempotency_key": key()}
        reply = (await review.call("suprowire_reply", response))["message"]
        assert await review.call("relay_reply", response) == {"message": reply, "replayed": True}
        assert len((await code.call("relay_thread", thread))["messages"]) == 2

    # Compare against 0.1.0's actual schema and canonical JSON, independent of the alias map.
    with storage.connection(path) as db:
        assert db.execute("PRAGMA application_id").fetchone()[0] == 0x41524C59
        assert db.execute("PRAGMA user_version").fetchone()[0] == 1
        for action, args in [("relay_send", request), ("relay_reply", response)]:
            payload = json.dumps([action, {"attachment_ids": [], **args}], sort_keys=True)
            stored = db.execute(
                "SELECT request_hash FROM messages WHERE idempotency_key=?",
                (args["idempotency_key"],),
            ).fetchone()[0]
            assert stored == hashlib.sha256(payload.encode()).hexdigest()
