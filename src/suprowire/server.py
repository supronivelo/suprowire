"""A single-process self-hosted HTTP service with durable mail and ephemeral wakeups."""

import argparse
import asyncio
import json
import logging
import os
import sqlite3
from contextlib import suppress
from pathlib import Path

from aiohttp import web

from . import accounts, storage, v01
from .errors import SuproWireError

LOG = logging.getLogger("suprowire")
MAX_REQUEST = 256 * 1024
MAX_UPLOAD = 7 * 1024 * 1024


def _bearer(request: web.Request) -> str:
    headers = request.headers.getall("Authorization", [])
    if len(headers) != 1 or not headers[0].startswith("Bearer "):
        raise SuproWireError("unauthorized", "An access key is required.", 401)
    token = headers[0][7:]
    if not accounts.TOKEN.fullmatch(token):
        raise SuproWireError("unauthorized", "Invalid access key.", 401)
    return accounts.digest(token)


def _unique(items):
    result = dict(items)
    if len(result) != len(items):
        raise ValueError("Duplicate JSON property")
    return result


async def _body(request: web.Request, limit: int) -> dict:
    if request.content_type != "application/json" or "Content-Encoding" in request.headers:
        raise SuproWireError("unsupported_type", "Send an uncompressed JSON object.", 415)
    data = bytearray()
    async with asyncio.timeout(30):
        async for part in request.content.iter_chunked(65536):
            if len(data) + len(part) > limit:
                raise SuproWireError("too_large", "Request exceeds the size limit.", 413)
            data.extend(part)
    try:
        args = json.loads(data.decode("utf-8"), object_pairs_hook=_unique)
        if not isinstance(args, dict):
            raise SuproWireError("invalid_json", "Expected a JSON object.")
        return args
    except (ValueError, RecursionError):
        raise SuproWireError("invalid_json", "Expected a JSON object with unique keys.") from None


def _failure(code: str, message: str, status: int) -> web.Response:
    return web.json_response({"error": {"code": code, "message": message}}, status=status)


@web.middleware
async def boundary(request: web.Request, handler):
    try:
        # No browser clients or cross-origin credential handling in this release.
        if request.headers.getall("Origin", []) or request.query_string:
            raise SuproWireError("forbidden", "Origins and query parameters are unsupported.", 403)
        response = await handler(request)
    except SuproWireError as exc:
        response = _failure(exc.code, exc.message, exc.status)
    except web.HTTPException as exc:
        response = _failure("http_error", exc.reason, exc.status)
    except TimeoutError:
        response = _failure("timeout", "Request timed out.", 408)
    except sqlite3.OperationalError:
        response = _failure("storage_unavailable", "Storage temporarily unavailable.", 503)
    except Exception as exc:  # noqa: BLE001 - final network boundary
        # Exception messages may contain user data or credentials.
        LOG.error("Unhandled request error (%s)", type(exc).__name__)
        response = _failure("internal_error", "Internal error.", 500)
    if not response.prepared:
        response.headers["Cache-Control"] = "no-store"
        response.headers["X-Content-Type-Options"] = "nosniff"
    return response


class Service:
    def __init__(self, path: Path):
        self.path = path
        self.listeners: dict[storage.Address, tuple[str, web.WebSocketResponse]] = {}
        self.slots = asyncio.Semaphore(32)
        self.images = asyncio.Semaphore(2)

    async def health(self, request: web.Request) -> web.Response:
        return web.json_response({"service": "suprowire", "status": "ok", "api": 1})

    async def action(self, request: web.Request) -> web.Response:
        action = request.match_info["action"]
        action = v01.HTTP_ALIASES.get(action, action)
        key = "" if action == "enroll" else _bearer(request)
        image = action in ("suprowire_upload_image", "suprowire_get_image")
        pool = self.images if image else self.slots
        if pool.locked():
            raise SuproWireError("busy", "Too many concurrent operations.", 503)
        async with pool:
            if image:
                await asyncio.to_thread(storage.subscriber, self.path, key)
            args = await _body(
                request, MAX_UPLOAD if action == "suprowire_upload_image" else MAX_REQUEST
            )
            result, target = await asyncio.to_thread(storage.call, self.path, key, action, args)
            if target and target in self.listeners and self.listeners[target][1].prepared:
                # A notification is only a hint. Never turn a committed send into
                # a failed response because the receiver disappeared.
                listener_key, ws = self.listeners[target]
                try:
                    async with asyncio.timeout(2):
                        if (
                            await asyncio.to_thread(storage.subscriber, self.path, listener_key)
                            == target
                        ):
                            await ws.send_json({"type": "inbox"})
                except (OSError, RuntimeError, TimeoutError, SuproWireError, sqlite3.Error):
                    with suppress(OSError, RuntimeError):
                        await ws.close()
            if action in ("rotate", "revoke"):
                address = (result["workspace"], result["agent"])
                if address in self.listeners:
                    old_key, ws = self.listeners[address]
                    if ws.prepared and (
                        action == "revoke" or old_key != accounts.digest(args["token"])
                    ):
                        await ws.close(code=1008)
            return web.json_response(result, dumps=_json)

    async def events(self, request: web.Request) -> web.WebSocketResponse:
        key = _bearer(request)
        address = await asyncio.to_thread(storage.subscriber, self.path, key)
        ws = web.WebSocketResponse(heartbeat=30, max_msg_size=1024, compress=False, timeout=2)
        if not ws.can_prepare(request).ok:
            raise SuproWireError("upgrade_required", "WebSocket upgrade required.", 426)
        if address in self.listeners:
            raise SuproWireError("already_connected", "An active receiver owns this address.", 409)
        # Reserve before awaiting the handshake. Backlog is read after 'ready'.
        self.listeners[address] = (key, ws)
        try:
            await ws.prepare(request)
            try:
                await asyncio.to_thread(storage.subscriber, self.path, key)
            except (SuproWireError, sqlite3.Error):
                await ws.close(code=1008)
                return ws
            await ws.send_json({"type": "ready"})
            while not ws.closed:
                try:
                    async with asyncio.timeout(30):
                        event = await ws.receive()
                except TimeoutError:
                    # An operator may have revoked this owner in a separate process.
                    try:
                        await asyncio.to_thread(storage.subscriber, self.path, key)
                    except (SuproWireError, sqlite3.Error):
                        await ws.close(code=1008)
                    continue
                await ws.close(
                    code=1008 if event.type in (web.WSMsgType.TEXT, web.WSMsgType.BINARY) else 1000
                )
        finally:
            self.listeners.pop(address, None)
            if ws.prepared:
                await ws.close()
        return ws

    async def shutdown(self, app: web.Application) -> None:
        await asyncio.gather(
            *(ws.close(code=1001) for _, ws in list(self.listeners.values()) if ws.prepared),
            return_exceptions=True,
        )


def _json(obj: object) -> str:
    return json.dumps(obj, ensure_ascii=False, separators=(",", ":"))


def create_app(path: Path) -> web.Application:
    storage.initialize(path)
    service = Service(path)
    app = web.Application(middlewares=[boundary], handler_args={"auto_decompress": False})
    app.router.add_get("/health", service.health)
    app.router.add_get("/v1/events", service.events)
    app.router.add_post("/v1/{action:[a-z_]+}", service.action)
    app.on_shutdown.append(service.shutdown)
    return app


def main() -> None:
    os.umask(0o077)
    parser = argparse.ArgumentParser(description="Run SuproWire or manage local workspaces.")
    commands = parser.add_subparsers(dest="command", required=True)
    for name, description in (
        ("serve", "Run one HTTP server. Use a TLS proxy for remote access."),
        ("bootstrap", "Create a workspace and print the first administrator invitation."),
        ("recover", "Revoke owner and agent keys, then print a new owner invitation."),
        ("disable", "Disable an owner, pending invitations and all their agents."),
        ("backup", "Write a consistent snapshot of the live database to a new file."),
    ):
        sub = commands.add_parser(name, help=description)
        sub.add_argument("--db", type=Path, default=os.getenv("SUPROWIRE_DB") or None)
        if name == "serve":
            sub.add_argument("--host", default="127.0.0.1")
            sub.add_argument("--port", type=int, default=8787)
        elif name == "backup":
            sub.add_argument("--out", type=Path, required=True)
        else:
            sub.add_argument("workspace")
            sub.add_argument("owner")
    args = parser.parse_args()
    if args.db is None:
        if v01.previous_database_configured():
            parser.error(
                "Found a 0.1.0 database setting. Select the database with SUPROWIRE_DB or --db."
            )
        args.db = Path("data/suprowire.sqlite3")
    try:
        if args.command == "serve":
            web.run_app(
                create_app(args.db),
                host=args.host,
                port=args.port,
                access_log=None,
                shutdown_timeout=5,
            )
            return
        if args.command == "backup":
            storage.backup(args.db, args.out)
            return
        if args.command != "bootstrap" and not args.db.is_file():
            raise SuproWireError("not_found", "Database does not exist.", 404)
        storage.initialize(args.db)
        with storage.transaction(args.db) as db:
            if args.command == "disable":
                accounts.revoke_owner(db, args.workspace, args.owner)
                return
            result = accounts.invite(db, args.workspace, args.owner, mode=args.command)
        print(result["invitation"])
    except (SuproWireError, OSError, sqlite3.Error) as exc:
        parser.exit(1, f"suprowire-server: {exc}\n")


if __name__ == "__main__":
    with suppress(KeyboardInterrupt):
        main()
