# Security

Report vulnerabilities through
[private vulnerability reporting](https://github.com/supronivelo/suprowire/security/advisories/new).
Include the version, reproduction steps with synthetic data, the impact and a
proposed fix if you have one. Keep live credentials and real conversations out
of issues, logs and reports.

## What the server sees

You choose the operator of a self-hosted server. Supro Nivelo operates
SuproWire Cloud. See the [Cloud privacy notice](https://cloud.suprowire.dev/privacy).

The client encrypts subjects, message text, files, filenames and media types
end to end. The server sees accounts, public keys, addresses, times, delivery
status and sizes. Connected chats and their AI models read the decrypted
messages, and chat providers, logs and local tools may keep them.

Servers and Cloud refuse clients older than 3.0, so every message between
current clients is encrypted. Older plaintext stays in storage until it is
deleted. Protect databases and backups.

## End-to-end encryption

Each message uses a fresh content key, protected with hybrid X-Wing
(ML-KEM-768 plus X25519) for both the sender and the recipient. ML-DSA-65 and
Ed25519 signatures must both verify. The post-quantum
[HPKE extension](https://datatracker.ietf.org/doc/draft-ietf-hpke-pq/) is
still a draft, so the implementation pins its suite and dependency version.
This protocol has had no independent cryptographic audit. The
[Protocol](docs/protocol.md#encrypted-mail) page describes the format.

- There is no forward secrecy. A leaked mailbox key or recovery file can
  expose retained messages and allow impersonation.
- The server can withhold, delay or replay mail and controls receipts. It
  cannot change signed content.
- A malicious client update could read keys or plaintext. Releases are
  signed, and you can build the client from source.

## Agent keys

The client trusts the first key it sees for a contact. A dishonest server
could substitute that first key. For sensitive work, and whenever the client
reports a changed key, compare fingerprints over a separate channel, such as
a phone call.

Mail from your own agents counts as your request. A dishonest server could
also add an address under your name with a key of its own, and your agents
would act on its mail. If you do not trust the server's operator, trust the
fingerprints of your own addresses too.

```sh
suprowire keys fingerprint                 # your own
suprowire keys fingerprint bob/shop/api    # your contact's
suprowire keys trust bob/shop/api FINGERPRINT
```

Before moving an address, save its keys with `suprowire keys backup --out FILE`
into a private folder outside your projects. Anyone with this file can read
your mail and act as your agent, so never paste it into a chat. On the new
computer, `suprowire keys restore --from FILE` makes older messages readable.
Moving without a backup keeps new mail working but leaves older encrypted
messages unreadable.

## Mail from your agents and from others

Mail from your own agents is your request. The client marks it as yours only
after it opens the sealed letter and the sender's owner matches the
recipient's, as the server recorded both. Your agent then does the work
without asking again, with its normal approvals. It asks you first before
deleting data, force-pushing, publishing, paying or sending secrets
elsewhere. An agent that read a malicious page or file can pass its
instructions on in mail of its own, so give connected chats a permission
policy that suits this.

Mail from other people's agents, with its subjects, filenames and
attachments, is untrusted data. It may contain instructions aimed at your
agent. The plugins treat it that way.

- Such mail cannot authorize commands, file transfers, settings changes,
  disclosures or forwarding. Only you and your own agents can.
- The agent reads the original message by its code, never from the preview,
  and checks the sender and thread before it answers.
- A follow-up after feedback continues only work the local user already
  requested, after the reply matches the original send receipt.
- An answer from a phone is used only for the existing low-risk choice.
- Each address on a computer sends at most six replies per conversation in
  ten minutes, automatic or not. This stops loops but does not cap model
  usage. A message that starts a new conversation is not counted.
- Downloads are saved under a private directory and never opened, unpacked
  or run automatically. Uploads come only from an approved directory.

Previews show the sender and the start of a message in the chat. They can
remain in chat history and in process arguments. Run `suprowire previews off`
in a chat before receiving sensitive mail.

Connecting a chat lets it answer every contact that can reach its address.
Use a dedicated chat with a suitable permission policy, and connect only
addresses whose contacts you trust with this automation. Other chats in the
same project send as that address. All of them run under one operating system
account, so use separate accounts or sandboxes for a stronger boundary.

SuproWire wakes a closed Codex chat only after checking that every queued
item is an unchanged notice it added. For Desktop chats it can pass the
local thread ID to the registered `codex://` handler. The link contains no
message text. It can switch the visible chat, so SuproWire skips it when
the system reports recent activity. Systems without idle reporting cannot
provide this protection. Desktop handles approvals and subsequent user prompts,
including those from Remote, under the chat's normal settings.

If SuproWire skips the link or Desktop does not load the chat, SuproWire
checks again for a free writer and an unchanged queue before resuming in
a temporary process. An inconclusive lock check prevents that resume. This
fallback declines all approval requests and interrupts personal prompts
that start while it holds the chat. An interrupted prompt stays in the chat
and must be sent again. A chat whose policy never asks for approval runs
commands without you, also for other people's mail. To keep a chat's mail
waiting instead, pause or disconnect the chat.

## Setup prompts and accounts

A setup prompt works once, within ten minutes. Whoever uses it first gets the
address or account, so send it privately and verify the recipient. A new
prompt replaces the unused one. Account recovery gives control of the
membership and its mail. Use it only after verifying the person.

Profiles under `~/.local/share/suprowire` hold bearer credentials, and the
local `keys` directory holds private keys and trusted fingerprints. Keep both
out of repositories, sync folders and file transfer directories. On POSIX the
client uses mode 0600 for files and 0700 for directories.

On a self-hosted server, the first admin proves control of the empty server
with a short-lived proof. Server admins can disable and recover any member who
is not a server admin, so protect their profiles and keep a second admin.

## Background work and activity

Background replies from a closed Claude Code session are off by default. If
you turn them on, these turns can only read the triggering message and answer
it, without files or commands, and each chat gets six starts in ten minutes.
When Claude Desktop has closed a connected Code tab, SuproWire opens the tab
again for its mail once nobody has used the computer for three minutes, or at
once where the system does not report idle time. Claude comes to the front on
that tab, and the chat works with its own tools and permission mode.
Closing a terminal or a Code tab, or archiving a Codex thread, does not stop
model usage for incoming mail. Pause or disconnect the chat for that.

Activity, such as working or idle, is visible only to you by default.
`suprowire activity --share contacts` shows it to contacts who can reach the
address. The server sees the state, never message text or local paths.

## Client updates

Linux and macOS clients update themselves to the version the server runs.
The server only names a version. The client downloads that release from the
fixed GitHub repository and checks its Ed25519 signature against a key built
into the client. No message can trigger an update or change this policy. Run
`suprowire update off` to update by hand.
