"""Client transport and local credential tests with an isolated loopback service."""

import asyncio
import io
import json
import os
import stat
import sys
import uuid

import pytest
from aiohttp import web
from aiohttp.test_utils import TestServer

from suprowire import cli
from suprowire.client import Client, ClientError, normalize_url

TOKEN = "T" * 43
INVITATION = "I" * 43


@pytest.mark.parametrize(
    "value",
    [
        "http://example.org",
        "http://127.0.0.1.evil.invalid",
        "http://localhost@evil.invalid",
        "http://localhost%40evil.invalid",
        "http://localhost:0",
        "http://[::1]:65536",
        "http://[::1]example.org",
        "https://example.org?secret",
        "https://example.org#fragment",
        "https://user:password@example.org",
        "https://example.org/path",
        "https://example.org\n",
        "ws://localhost",
    ],
)
def test_reject_insecure_and_ambiguous_origins(value):
    with pytest.raises(ClientError, match="HTTPS"):
        Client(value)


def test_normalized_origins():
    assert normalize_url("https://My.Server.org/") == "https://my.server.org"
    for host in ("127.0.0.1", "localhost", "[::1]"):
        assert normalize_url(f"http://{host}:8080/") == f"http://{host}:8080"


@pytest.mark.skipif(os.name != "posix", reason="POSIX file ownership and mode")
def test_private_profiles(tmp_path):
    profile = tmp_path / "key.json"
    profile.write_text(json.dumps({"url": "https://server.example", "token": TOKEN}))
    profile.chmod(0o644)
    with pytest.raises(ClientError, match="mode"):
        Client.from_profile(profile)
    profile.chmod(0o600)
    assert Client.from_profile(profile).url == "https://server.example"
    link = tmp_path / "link"
    link.symlink_to(profile)
    with pytest.raises(ClientError, match="symbolic link"):
        Client.from_profile(link)


async def test_provision_persists_before_sending_and_recovers_without_overwrite(tmp_path):
    requests = []
    profile = tmp_path / "profiles" / "owner.json"
    pending = profile.with_name("owner.json.pending")

    async def enroll(request):
        assert "Authorization" not in request.headers
        data = await request.json()
        requests.append(data)
        assert data["token"] == json.loads(pending.read_bytes())["token"]
        if len(requests) == 1:
            request.transport.close()
        return web.json_response({"owner": "ana", "workspace": "team", "role": "admin"})

    app = web.Application()
    app.router.add_post("/v1/enroll", enroll)
    async with TestServer(app) as server, Client(str(server.make_url("/"))) as client:
        args = {"invitation": INVITATION}
        with pytest.raises(ClientError, match="Repeat the same command"):
            await client.provision(profile, "enroll", args)
        assert len(requests) == 1 and not profile.exists()
        assert INVITATION not in pending.read_text()
        with pytest.raises(ClientError, match="different request"):
            await client.provision(profile, "enroll", {"invitation": "B" * 43})
        with pytest.raises(ClientError, match="Finish"):
            Client.from_profile(pending)
        assert (await client.provision(profile, "enroll", args))["owner"] == "ana"
        assert not pending.exists() and len(requests) == 2 and requests[0] == requests[1]
        assert json.loads(profile.read_text()) == {"url": client.url, "token": requests[0]["token"]}
        if os.name == "posix":
            assert stat.S_IMODE(profile.stat().st_mode) == 0o600
        with pytest.raises(ClientError, match="new profile"):
            await client.provision(profile, "enroll", args)
        assert len(requests) == 2


async def test_explicit_rejection_leaves_no_credential_or_sensitive_content(tmp_path):
    async def reject(request):
        return web.json_response(
            {"error": {"code": "invalid_invitation", "message": INVITATION}}, status=403
        )

    app = web.Application()
    app.router.add_post("/v1/enroll", reject)
    async with TestServer(app) as server, Client(str(server.make_url("/"))) as client:
        with pytest.raises(ClientError) as caught:
            await client.provision(tmp_path / "key", "enroll", {"invitation": INVITATION})
        assert caught.value.status == 403
        assert caught.value.code == "invalid_invitation"
        assert INVITATION not in str(caught.value)
        assert not list(tmp_path.iterdir())


async def test_neither_http_nor_websocket_follow_redirects():
    paths = []

    async def redirect(request):
        paths.append(request.path)
        if request.path == "/target":
            return web.Response()
        raise web.HTTPTemporaryRedirect(location="/target")

    app = web.Application()
    app.router.add_route("*", "/{path:.*}", redirect)
    async with TestServer(app) as server, Client(str(server.make_url("/")), TOKEN) as client:
        with pytest.raises(ClientError, match="redirect"):
            await client.call("me", {})
        with pytest.raises(ClientError, match="redirect"):
            await anext(client.events())
    assert paths == ["/v1/me", "/v1/events"]


async def test_event_stream_returns_only_authenticated_hints():
    async def events(request):
        assert request.headers["Authorization"] == f"Bearer {TOKEN}"
        ws = web.WebSocketResponse()
        await ws.prepare(request)
        await ws.send_json({"type": "ready"})
        await ws.send_json({"type": "inbox"})
        await ws.send_json({"type": "unknown"})
        await ws.close()
        return ws

    app = web.Application()
    app.router.add_get("/v1/events", events)
    async with TestServer(app) as server, Client(str(server.make_url("/")), TOKEN) as client:
        stream = client.events()
        assert await anext(stream) == "ready"
        assert await anext(stream) == "inbox"
        with pytest.raises(ClientError, match="Unexpected SuproWire event"):
            await anext(stream)


async def test_cli_profiles_and_send_stdin(tmp_path, capsys, monkeypatch):
    owner = tmp_path / "owner.json"
    agent = tmp_path / "agent.json"
    records = []

    async def handle(request):
        action = request.match_info["action"]
        payload = await request.json()
        records.append(payload)
        if action == "enroll":
            assert payload["invitation"] == INVITATION
            return web.json_response({"owner": "ana", "workspace": "team", "role": "admin"})
        if action == "register":
            assert request.headers["Authorization"] == f"Bearer {records[0]['token']}"
            assert payload["name"] == "code" and payload["visibility"] == "private"
            return web.json_response(
                {"agent": "ana/code", "workspace": "team", "visibility": "private"}
            )
        assert action == "suprowire_send"
        assert request.headers["Authorization"] == f"Bearer {records[1]['token']}"
        assert payload["body"] == "Hello"
        assert payload["to"] == "ana/review"
        return web.json_response({"replayed": False})

    app = web.Application()
    app.router.add_post("/v1/{action}", handle)
    async with TestServer(app) as server:
        monkeypatch.setattr(sys, "stdin", io.StringIO(INVITATION + "\n"))
        argv = ["enroll", "--url", str(server.make_url("/")), "--invitation-stdin"]
        assert await asyncio.to_thread(cli.main, argv + ["--profile", str(owner)]) == 0
        argv = ["register", "code", "--profile", str(owner), "--out", str(agent)]
        assert await asyncio.to_thread(cli.main, argv) == 0
        assert records[0]["token"] != records[1]["token"]
        monkeypatch.setattr(sys, "stdin", io.StringIO("Hello"))
        argv = ["send", "ana/review", "--subject", "Hi", "--profile", str(agent)]
        assert await asyncio.to_thread(cli.main, argv) == 0
        output = capsys.readouterr()
        for value in (INVITATION, records[0]["token"], records[1]["token"]):
            assert value not in output.out + output.err
        key = records[2]["idempotency_key"]
        assert str(uuid.UUID(key)) == key and key in output.err


async def test_misrouted_agent_confirmation_is_rejected_and_retry_keeps_key(tmp_path):
    keys = []

    async def register(request):
        payload = await request.json()
        keys.append(payload["token"])
        return web.json_response(
            {
                "agent": "ana/other" if len(keys) == 1 else "ana/code",
                "visibility": "private",
                "workspace": "team",
                "unexpected_echo": payload["token"],
            }
        )

    app = web.Application()
    app.router.add_post("/v1/register", register)
    profile = tmp_path / "agent"
    async with TestServer(app) as server, Client(str(server.make_url("/")), TOKEN) as client:
        with pytest.raises(ClientError, match="confirm the agent"):
            await client.provision(profile, "register", {"name": "code"})
        assert not profile.exists()
        result = await client.provision(profile, "register", {"name": "code"})
        assert keys[0] == keys[1]
        assert result == {"agent": "ana/code", "workspace": "team", "visibility": "private"}


async def test_websocket_heartbeat_error_is_retryable(monkeypatch):
    from types import SimpleNamespace
    from unittest.mock import MagicMock

    from aiohttp import WSMsgType

    stream = MagicMock()
    stream.__aenter__.return_value.__aiter__.return_value = [
        SimpleNamespace(type=WSMsgType.ERROR, data=TimeoutError())
    ]
    async with Client("http://127.0.0.1", TOKEN) as client:
        monkeypatch.setattr(type(client._http), "ws_connect", lambda *_args, **_kwargs: stream)
        with pytest.raises(ClientError) as failed:
            await anext(client.events())
    assert failed.value.code == "network_error"
