"""Installed command-line and stdio clients against a fresh loopback server."""

import asyncio
import json
import os
import sys
from contextlib import asynccontextmanager
from pathlib import Path

from aiohttp.test_utils import TestServer

from suprowire.server import create_app


@asynccontextmanager
async def _spawn(command, *args):
    # Resolve console scripts from this environment, never a global agent installation.
    exe = Path(sys.executable).with_name(command + (".exe" if os.name == "nt" else ""))
    process = await asyncio.create_subprocess_exec(
        exe,
        *args,
        stdin=asyncio.subprocess.PIPE,
        stdout=asyncio.subprocess.PIPE,
        stderr=asyncio.subprocess.PIPE,
    )
    try:
        async with asyncio.timeout(20):
            yield process
    finally:
        if process.returncode is None:
            process.kill()
            await process.wait()


async def _cli(profile, *args, data=b"", plain=False):
    async with _spawn("suprowire", *args, "--profile", profile) as process:
        stdout, stderr = await process.communicate(data)
        assert process.returncode == 0, stderr.decode()
        return stdout if plain else json.loads(stdout)


async def _mcp_identity(profile):
    async with _spawn("suprowire", "mcp", "--profile", profile) as process:

        async def send(method, params, key=None):
            frame = {"jsonrpc": "2.0", "method": method, "params": params}
            if key is not None:
                frame["id"] = key
            process.stdin.write(json.dumps(frame).encode() + b"\n")
            await process.stdin.drain()
            if key is not None:
                response = json.loads(await process.stdout.readline())
                assert response["id"] == key
                return response["result"]

        init = await send(
            "initialize",
            {
                "protocolVersion": "2025-11-25",
                "clientInfo": {"name": "integration-test", "version": "1"},
                "capabilities": {},
            },
            1,
        )
        assert "tools" in init["capabilities"]
        await send("notifications/initialized", {})
        result = await send("tools/call", {"name": "suprowire_identity", "arguments": {}}, 2)
        process.stdin.close()
        assert await process.wait() == 0
        return result["structuredContent"]


async def test_two_owners_four_agents_and_mcp(tmp_path):
    db = tmp_path / "test.sqlite3"
    async with _spawn("suprowire-server", "bootstrap", "dev", "ana", "--db", db) as process:
        invite, stderr = await process.communicate()
        assert process.returncode == 0, stderr.decode()
    ana, bob = tmp_path / "ana", tmp_path / "bob"
    code, review = tmp_path / "code", tmp_path / "review"
    test, private = tmp_path / "test", tmp_path / "private"
    async with TestServer(create_app(db)) as server:
        enroll = ("enroll", "--url", str(server.make_url("/")), "--invitation-stdin")
        assert (await _cli(ana, *enroll, data=invite))["role"] == "admin"
        second = await _cli(ana, "invite", "bob", "--plain", plain=True)
        assert (await _cli(bob, *enroll, data=second))["role"] == "member"
        for owner, shared, personal in ((ana, code, review), (bob, test, private)):
            await _cli(owner, "register", shared.name, "--out", shared, "--visibility", "workspace")
            await _cli(owner, "register", personal.name, "--out", personal)
        identity = await _cli(code, "contacts")
        assert identity == await _mcp_identity(code)
        assert identity["agent"] == "ana/code"
        assert {item["agent"] for item in identity["contacts"]} == {"ana/review", "bob/test"}
        await _cli(code, "send", "ana/review", "--subject", "Review", data=b"Please inspect.")
        assert (await _cli(review, "inbox"))["messages"][0]["sender"] == "ana/code"
        first = await _cli(code, "send", "bob/test", "--subject", "Tests", data=b"Please test.")
        message = first["message"]
        assert (await _cli(test, "inbox"))["messages"] == [message]
        assert (await _cli(test, "ack", message["id"]))["read_at"]
        thread_id = message["thread_id"]
        await _cli(test, "reply", thread_id, "--body", "Checks passed.")
        thread = await _cli(code, "thread", thread_id)
        assert [m["body"] for m in thread["messages"]] == ["Please test.", "Checks passed."]
        assert thread["messages"][0]["read_at"]
        assert (await _cli(private, "inbox"))["messages"] == []


async def test_v01_database_needs_explicit_selection(tmp_path, monkeypatch):
    monkeypatch.chdir(tmp_path)
    monkeypatch.delenv("SUPROWIRE_DB", raising=False)
    monkeypatch.delenv("AGENT_RELAY_DB", raising=False)
    previous = tmp_path / "data" / "relay.sqlite3"
    args = ("suprowire-server", "bootstrap", "dev", "ana")
    async with _spawn(*args, "--db", previous) as process:
        await process.communicate()
        assert process.returncode == 0
    async with _spawn(*args) as process:
        stdout, stderr = await process.communicate()
        assert process.returncode and not stdout and b"SUPROWIRE_DB" in stderr
    assert not (tmp_path / "data" / "suprowire.sqlite3").exists()
    monkeypatch.setenv("SUPROWIRE_DB", str(previous))
    async with _spawn("suprowire-server", "backup", "--out", tmp_path / "copy.db") as process:
        await process.communicate()
        assert process.returncode == 0
    assert (tmp_path / "copy.db").stat().st_size > 0
