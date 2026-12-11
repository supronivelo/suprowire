"""Async JSON and event client. A profile identifies exactly one service and principal."""

import asyncio
import hashlib
import ipaddress
import json
import os
import re
import secrets
import stat
import tempfile
from collections.abc import AsyncIterator
from pathlib import Path
from urllib.parse import urlsplit

import aiohttp

MAX_RESPONSE = 8 * 1024 * 1024
TOKEN = re.compile(r"[A-Za-z0-9_-]{43}")
NAME = re.compile(r"[a-z][a-z0-9_-]{0,31}")


class ClientError(Exception):
    """Report a protocol or local error without including credentials."""

    def __init__(self, code: str, message: str, status: int | None = None):
        super().__init__(message)
        self.code = code
        self.status = status


def normalize_url(value: str) -> str:
    """Only send credentials to an exact HTTPS origin or an HTTP loopback address."""
    invalid = ClientError("invalid_url", "Use an HTTPS origin or an HTTP loopback origin.")
    if not isinstance(value, str) or not re.fullmatch(
        r"https?://(?:[a-zA-Z0-9._-]+|\[[a-fA-F0-9:]+\])(?::[0-9]+)?/?", value
    ):
        raise invalid
    try:
        parts = urlsplit(value)
        if parts.port == 0:
            raise invalid
    except ValueError:
        raise invalid from None
    if not parts.hostname or parts.hostname.startswith(".") or ".." in parts.hostname:
        raise invalid
    if parts.scheme == "http" and parts.hostname != "localhost":
        try:
            if not ipaddress.ip_address(parts.hostname).is_loopback:
                raise invalid
        except ValueError:
            raise invalid from None
    return value.rstrip("/").lower()


def _read_private(path: Path) -> dict:
    try:
        flags = os.O_RDONLY | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0)
        if path.is_symlink():
            raise ClientError("unsafe_profile", "Refusing a symbolic link as a profile.")
        with os.fdopen(os.open(path, flags), "rb") as stream:
            info = os.fstat(stream.fileno())
            if not stat.S_ISREG(info.st_mode) or info.st_size > 8192:
                raise ClientError("invalid_profile", "Expected a small regular profile file.")
            if os.name == "posix" and (info.st_uid != os.getuid() or info.st_mode & 0o077):
                raise ClientError("unsafe_profile", "Profile must be yours with mode 0600 or 0400.")
            record = json.loads(stream.read(8193))
        if (
            not isinstance(record, dict)
            or not isinstance(record.get("token"), str)
            or not TOKEN.fullmatch(record["token"])
        ):
            raise ValueError
        record["url"] = normalize_url(record.get("url"))
        return record
    except (OSError, ValueError, RecursionError):
        raise ClientError("invalid_profile", "Cannot read a valid private profile.") from None


def _write_new(path: Path, record: dict) -> None:
    """Publish a complete file exclusively, even if concurrent commands target the same path."""
    fd, temp = tempfile.mkstemp(dir=path.parent, prefix=".suprowire-")
    try:
        with os.fdopen(fd, "wb") as stream:
            stream.write(json.dumps(record).encode() + b"\n")
            stream.flush()
            os.fsync(stream.fileno())
        os.link(temp, path)
        if os.name == "posix":
            directory = os.open(path.parent, os.O_RDONLY | os.O_DIRECTORY)
            try:
                os.fsync(directory)
            finally:
                os.close(directory)
    finally:
        os.unlink(temp)


async def _reject_redirect(*_args):
    # ws_connect follows HTTP redirects internally. Refuse them before another request is made.
    raise ClientError("redirect", "SuproWire redirects are disabled.")


class Client:
    def __init__(self, url: str, token: str | None = None):
        self.url = normalize_url(url)
        if token is not None and (not isinstance(token, str) or not TOKEN.fullmatch(token)):
            raise ClientError("invalid_profile", "Invalid profile credential.")
        self._token = token
        self._http: aiohttp.ClientSession | None = None

    @classmethod
    def from_profile(cls, path: str | Path):
        profile = _read_private(Path(path).expanduser())
        if "pending" in profile:
            raise ClientError("pending", "Finish creating the profile before using it.")
        return cls(profile["url"], profile["token"])

    async def __aenter__(self):
        if self._http is not None:
            raise RuntimeError("Client is already open.")
        trace = aiohttp.TraceConfig()
        trace.on_request_redirect.append(_reject_redirect)
        self._http = aiohttp.ClientSession(
            cookie_jar=aiohttp.DummyCookieJar(),
            timeout=aiohttp.ClientTimeout(total=45, connect=10),
            trace_configs=[trace],
            auto_decompress=False,
            headers={"Accept-Encoding": "identity"},
        )
        return self

    async def __aexit__(self, *_args):
        if self._http is not None:
            await self._http.close()
            self._http = None

    def _headers(self) -> dict:
        if not self._token:
            raise ClientError("unauthorized", "Select a profile for this action.")
        return {"Authorization": f"Bearer {self._token}"}

    async def call(self, action: str, arguments: dict) -> dict:
        if not self._http:
            raise RuntimeError("Use 'async with' to open the client.")
        if not re.fullmatch(r"[a-z][a-z_]*", action):
            raise ClientError("invalid_action", "Invalid action name.")
        headers = {} if action == "enroll" else self._headers()
        status = None
        try:
            async with self._http.post(
                f"{self.url}/v1/{action}",
                json=arguments,
                headers=headers,
                allow_redirects=False,
            ) as response:
                status = response.status
                if 300 <= status < 400:
                    raise ClientError("redirect", "SuproWire redirects are disabled.", status)
                content = bytearray()
                async for chunk in response.content.iter_chunked(65536):
                    content.extend(chunk)
                    if len(content) > MAX_RESPONSE:
                        raise ClientError("bad_response", "Response exceeds the size limit.")
                payload = json.loads(content)
                if not isinstance(payload, dict):
                    raise ClientError("bad_response", "Expected a JSON object from SuproWire.")
                if 200 <= status < 300:
                    return payload
                error = payload.get("error")
                code = error.get("code") if isinstance(error, dict) else None
                if not isinstance(code, str) or not re.fullmatch("[a-z_]{1,40}", code):
                    code = "request_failed"
                raise ClientError(
                    code, f"SuproWire rejected the request ({status}, {code}).", status
                )
        except (ValueError, RecursionError):
            raise ClientError(
                "bad_response", "Invalid JSON response from SuproWire.", status
            ) from None
        except (aiohttp.ClientError, TimeoutError, OSError):
            raise ClientError("network_error", "Could not confirm the SuproWire request.") from None

    async def events(self) -> AsyncIterator[str]:
        if not self._http:
            raise RuntimeError("Use 'async with' to open the client.")
        try:
            async with self._http.ws_connect(
                f"{self.url}/v1/events", headers=self._headers(), heartbeat=30, max_msg_size=4096
            ) as ws:
                async for event in ws:
                    if event.type == aiohttp.WSMsgType.ERROR:
                        # A lost heartbeat can surface as an ERROR event instead of an exception.
                        raise ClientError("network_error", "SuproWire event stream disconnected.")
                    if event.type != aiohttp.WSMsgType.TEXT:
                        raise ClientError("bad_event", "Unexpected WebSocket frame.")
                    try:
                        data = json.loads(event.data)
                    except (ValueError, RecursionError):
                        data = None
                    if not isinstance(data, dict) or data.get("type") not in ("ready", "inbox"):
                        raise ClientError("bad_event", "Unexpected SuproWire event.")
                    yield data["type"]
        except aiohttp.WSServerHandshakeError as exc:
            raise ClientError("handshake", "WebSocket handshake failed.", exc.status) from None
        except (aiohttp.ClientError, TimeoutError, OSError):
            raise ClientError("network_error", "SuproWire event stream disconnected.") from None

    def _prepare(self, path: Path, action: str, arguments: dict):
        if action not in ("enroll", "register", "rotate") or "token" in arguments:
            raise ValueError("Invalid provisioning action.")
        path = path.expanduser()
        if path.name.endswith(".pending") or os.path.lexists(path):
            raise ClientError(
                "profile_exists", "Choose a new profile path without .pending suffix."
            )
        path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
        if os.name == "posix" and path.parent.stat().st_mode & 0o022:
            raise ClientError("unsafe_directory", "Choose a directory only you can write to.")
        request = json.dumps([self.url, self._token, action, arguments], sort_keys=True)
        fingerprint = hashlib.sha256(request.encode()).hexdigest()
        pending = path.with_name(path.name + ".pending")
        record = {"url": self.url, "token": secrets.token_urlsafe(32), "pending": fingerprint}
        created = False
        try:
            _write_new(pending, record)
            created = True
        except FileExistsError:
            record = _read_private(pending)
            if record.get("pending") != fingerprint or record["url"] != self.url:
                raise ClientError(
                    "pending", "A different request is pending at this path."
                ) from None
        return path, pending, record, created

    async def provision(self, path: Path, action: str, arguments: dict) -> dict:
        """Save the random token before sending it. A retry must reuse the same request."""
        path, pending, record, created = await asyncio.to_thread(
            self._prepare, path, action, arguments
        )
        try:
            result = await self.call(action, {**arguments, "token": record["token"]})
            # Never publish an unconfirmed key or echo an arbitrary enrollment response.
            if not isinstance(result.get("workspace"), str) or not NAME.fullmatch(
                result["workspace"]
            ):
                raise ClientError("bad_response", "SuproWire did not confirm the workspace.")
            if action == "enroll":
                if (
                    not isinstance(result.get("owner"), str)
                    or not NAME.fullmatch(result["owner"])
                    or result.get("role") not in ("admin", "member")
                ):
                    raise ClientError("bad_response", "SuproWire did not confirm the owner.")
                fields = ("workspace", "owner", "role")
            else:
                agent = result.get("agent")
                if (
                    not isinstance(agent, str)
                    or not NAME.fullmatch(agent.partition("/")[0])
                    or agent.partition("/")[2] != arguments["name"]
                    or result.get("visibility") not in ("private", "workspace")
                ):
                    raise ClientError("bad_response", "SuproWire did not confirm the agent.")
                fields = ("workspace", "agent", "visibility")
        except ClientError as error:
            if (
                created
                and error.code != "bad_response"
                and error.status in (400, 401, 403, 404, 409, 422)
            ):
                await asyncio.to_thread(pending.unlink, missing_ok=True)
                raise
            raise ClientError(
                error.code,
                f"{error} Repeat the same command with the same profile to recover.",
                error.status,
            ) from None
        await asyncio.to_thread(_write_new, path, {"url": self.url, "token": record["token"]})
        await asyncio.to_thread(pending.unlink, missing_ok=True)
        return {key: result[key] for key in fields}
