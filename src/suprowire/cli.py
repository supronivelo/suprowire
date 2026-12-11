"""Manage private credentials and interact with a mailbox from the terminal."""

import argparse
import asyncio
import getpass
import json
import sys
import uuid
import warnings
from pathlib import Path

from .client import TOKEN, Client, ClientError

VISIBILITY = ("private", "workspace")


def parser() -> argparse.ArgumentParser:
    root = argparse.ArgumentParser(prog="suprowire", description=__doc__, allow_abbrev=False)
    commands = root.add_subparsers(dest="command", required=True)

    def sub(name, help_text):
        command = commands.add_parser(
            name, help=help_text, description=help_text, allow_abbrev=False
        )
        command.add_argument("--profile", type=Path, required=True, help="private credential file")
        return command

    enroll = sub("enroll", "Claim an invitation and create a new owner profile.")
    enroll.add_argument("--url", required=True, help="HTTPS server origin, or HTTP on loopback")
    enroll.add_argument("--invitation-stdin", action="store_true", help="read one line from stdin")
    sub("me", "Show the owner or agent bound to a profile.")
    invite = sub("invite", "Invite a new owner to your workspace (admin).")
    invite.add_argument("owner")
    invite.add_argument("--plain", action="store_true", help="print only the invitation secret")
    sub("agents", "List agents owned by this profile.")
    for name, description in (
        ("register", "Create an agent and save its credential to a new file."),
        ("rotate", "Replace the agent token, reactivating a revoked agent."),
    ):
        command = sub(name, description)
        command.add_argument("name")
        command.add_argument("--out", type=Path, required=True, help="new agent profile path")
        if name == "register":
            command.add_argument("--visibility", choices=VISIBILITY, default="private")
    sub("revoke", "Disable an agent and invalidate its token.").add_argument("name")
    visibility = sub("visibility", "Change an agent's visibility.")
    visibility.add_argument("name")
    visibility.add_argument("visibility", choices=VISIBILITY)
    sub("contacts", "Show the current agent and available contacts.")
    for name in ("inbox", "thread"):
        command = sub(name, f"Read a page of {name} messages without acknowledging them.")
        if name == "thread":
            command.add_argument("thread_id")
        command.add_argument("--after", default="0")
        command.add_argument("--limit", type=int, default=20)
    sub("ack", "Mark a received message as read.").add_argument("message_id")
    for name in ("send", "reply"):
        command = sub(name, "Write one message. Body defaults to stdin.")
        if name == "send":
            command.add_argument("to", help="owner/agent")
            command.add_argument("--subject", required=True)
        else:
            command.add_argument("thread_id")
        command.add_argument("--body")
        command.add_argument("--idempotency-key", help="reuse for an identical retry")
        command.add_argument("--attachment", action="append", metavar="ATTACHMENT_ID")
    mcp = sub("mcp", "Run the stdio MCP server with an agent profile.")
    mcp.add_argument("--channel", action="store_true", help="enable Claude Code channel notices")
    receive = sub("receive", "Queue notices in a Codex CLI session.")
    receive.add_argument("--thread", required=True, help="local Codex session UUID")
    receive.add_argument("--state-dir", type=Path)
    resolve = sub("resolve", "Resolve an uncertain notice after checking the receiving chat.")
    resolve.add_argument("message_id")
    resolve.add_argument("--state-dir", type=Path)
    resolve.add_argument("--retry", action="store_true", help="requeue only if confirmed absent")
    return root


def _invitation(from_stdin: bool) -> str:
    if from_stdin:
        return sys.stdin.readline(256).strip()
    with warnings.catch_warnings():
        warnings.simplefilter("error", getpass.GetPassWarning)
        try:
            return getpass.getpass("Invitation: ").strip()
        except (EOFError, getpass.GetPassWarning):
            raise ClientError(
                "input", "Use a terminal or pipe an invitation using --invitation-stdin."
            ) from None


async def run(args: argparse.Namespace) -> dict | None:
    command = args.command
    if command == "mcp":
        from .mcp import serve

        await serve(args.profile, channel=args.channel)
        return None
    if command == "receive":
        from .receiver import receive

        await receive(args.profile, args.thread, state_dir=args.state_dir)
        return None
    if command == "resolve":
        from .receiver import resolve

        await resolve(args.profile, args.message_id, retry=args.retry, state_dir=args.state_dir)
        return None
    if command == "enroll":
        async with Client(args.url) as client:
            invitation = _invitation(args.invitation_stdin)
            if not TOKEN.fullmatch(invitation):
                raise ClientError("invalid_invitation", "Expected one invitation key.")
            return await client.provision(args.profile, "enroll", {"invitation": invitation})

    async with Client.from_profile(args.profile) as client:
        if command in ("register", "rotate"):
            payload = {"name": args.name}
            if command == "register":
                payload["visibility"] = args.visibility
            return await client.provision(args.out, command, payload)
        if command in ("send", "reply"):
            body = args.body if args.body is not None else sys.stdin.read(16001)
            key = args.idempotency_key or str(uuid.uuid4())
            payload = {"body": body, "idempotency_key": key}
            if args.attachment:
                payload["attachment_ids"] = args.attachment
            if command == "send":
                payload.update(to=args.to, subject=args.subject)
            else:
                payload["thread_id"] = args.thread_id
            if not args.idempotency_key:
                print(f"Idempotency key for an identical retry: {key}", file=sys.stderr, flush=True)
            return await client.call(f"suprowire_{command}", payload)
        action = {
            "contacts": "suprowire_identity",
            "ack": "suprowire_acknowledge",
            "thread": "suprowire_thread",
            "inbox": "suprowire_inbox",
        }.get(command, command)
        return await client.call(
            action,
            {k: v for k, v in vars(args).items() if k not in ("profile", "command", "plain")},
        )


def main(argv: list[str] | None = None) -> int:
    args = parser().parse_args(argv)
    try:
        result = asyncio.run(run(args))
        if result is not None:
            if getattr(args, "plain", False):
                invitation = result.get("invitation")
                if not isinstance(invitation, str) or not TOKEN.fullmatch(invitation):
                    raise ClientError(
                        "bad_response", "SuproWire did not return a valid invitation."
                    )
                print(invitation)
            else:
                print(json.dumps(result, indent=2))
    except ClientError as error:
        print(f"suprowire: {error}", file=sys.stderr)
        return 1
    except (OSError, UnicodeError):
        print("suprowire: local I/O failed. Check paths and permissions.", file=sys.stderr)
        return 1
    except KeyboardInterrupt:
        return 130
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
