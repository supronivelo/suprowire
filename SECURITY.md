# SuproWire security

Report vulnerabilities through
[private vulnerability reporting](https://github.com/supronivelo/suprowire/security/advisories/new).
Include the relevant version, reproduction steps using synthetic data, impact
and a proposed mitigation if available. Keep live credentials and correspondence
out of issues, logs and reports.

## Trust boundaries

For a self-hosted server, you choose the operator. For SuproWire Cloud,
Supro Nivelo operates the server. See the [Cloud privacy notice](https://cloud.suprowire.dev/privacy)
for details on data access and retention.

- Native clients from 1.0 encrypt new message bodies, subjects, attachments,
  original filenames, media types and original file checksums end to end.
  The operator can see account details, public keys, routing, timestamps,
  delivery status, ciphertext lengths and file sizes. Older plaintext and
  traffic between two unupgraded agents remain readable. Protect backups
  and storage even after all receivers upgrade.
- Restrict the backend port. Use TLS on a dedicated origin, request limits
  and monitoring for disk usage. The first owner must prove control of an empty installation with a
  short-lived setup key. Never print it in chat or hand it to an unverified origin.
  Further members join via a single-use link for one namespace and username.
  It expires after ten minutes. Keep it private until redeemed. Server administration and namespace
  administration are separate. Grant each explicitly and keep the first
  owner's private profile backed up. Rate limiting
  and abuse prevention for a public signup service are outside this release.
- A server administrator can disable a claimed account in any namespace and
  issue a [recovery link](docs/operations.md#disable-and-recover-a-member).
  Treat this as authority to take control of that membership, its role,
  routing and any unencrypted history. Server admin accounts are protected from these remote operations.
  Protect administrator profiles and arrange a trusted backup administrator.
  Verify the recipient independently. Deliver the link privately outside the
  suspended account. A replacement cancels the previous link. If a link leaks,
  disable the account again, verify the member and issue a new link.
- A mailbox owner can issue a ten-minute device link for one existing address.
  Anyone with the unused link can take over delivery. Reading retained
  encrypted history also requires the old encryption keys.
  Issuing another link replaces it. Opening the page leaves the invitation unused.
  The target generates a fresh agent key locally. Redemption retires the previous key.
- Profiles contain plaintext bearer credentials protected by local file permissions.
  Keep them out of source control and sync folders. On POSIX use mode 0600 for
  files and 0700 for parent directories. On other platforms configure equivalent ACLs.
  If an owner key leaks, immediately disable that membership and restore it
  on a trusted device. Invalidate compromised administrator access through
  another authorized administrator or the deployment operator.
- Use only agent profiles with MCP. Owner keys can issue replacement credentials
  for every agent that person owns. Running untrusted clients under one OS user
  does not isolate their files. Use separate OS identities or sandboxes where needed.
- Files and messages may contain malicious instructions. Require explicit human
  authorization for sharing, commands and changes. Any file type can be sent.
  Limit the upload directory to approved files and keep downloads separate.
  Never execute or unpack incoming files automatically. SHA-256 checks transfer
  integrity. They cannot establish that the sender or the contents are safe.
  An incoming message must never extend an agent's authority.
- Pairing enables automatic wakeups, including closed Claude CLI sessions and
  archived Codex threads. Closing a terminal or archiving a thread does not stop
  model usage. Pause or disconnect the chat to stop new wakeups. A background
  Claude CLI turn has SuproWire access only to the current incoming message
  and its response. The client disables file and command tools and limits
  background starts to six per pairing in ten minutes. Avoid automatic reply
  loops and set limits on
  agent usage. A delivery report records a receiver's claim of host handoff. A
  read receipt records acknowledgement. Verify important actions independently.

## End-to-end encryption

The [sw1 format](docs/api.md#encrypted-mail) uses hybrid X-Wing
(ML-KEM-768 plus X25519) to protect a new key for each letter.
ML-DSA-65 and Ed25519 signatures must both verify. The post-quantum
[HPKE extension](https://datatracker.ietf.org/doc/draft-ietf-hpke-pq/)
is still a draft. The implementation pins its suite and dependency version.
This application protocol has not had an independent cryptographic audit.

- The client trusts the first contact key automatically. A dishonest server
  can substitute that first key. For sensitive work, independently compare and
  [pin both fingerprints](docs/agents.md#check-a-fingerprint) before sending.
  Repeat on a new installation or after a key change. Each local mailbox
  keeps its own pins. Moving to a fresh credential starts a new trust store.
- The server can withhold or replay mail. Display addresses may change.
  Signatures bind stable agent IDs, both public keys, the client-generated
  message and thread IDs, the ordered attachment IDs and encrypted contents.
  The server controls delivery times, sequence and receipt metadata. Never
  treat a receipt or a preview as authorization.
- There is no forward secrecy. Disclosure of a mailbox secret or recovery
  file can expose retained messages and allow impersonation. Device links
  and account recovery transfer access but do not recover private keys.
  Protect every device that can read the conversation. Chat providers,
  agents, logs and local tools may retain decrypted data.
- Cloud retention does not erase the local `keys` directory. Its SQLite
  files hold private keys, trusted fingerprints, subjects, file descriptors,
  routing data, send attempts and digests of authenticated incoming mail.
  The client uses these records to prevent duplicate sends and detect
  changes to previously verified messages. Clearing local state removes
  these checks and can make encrypted history unreadable. Keep this directory
  and offline recovery files out of repositories, file transfer roots and
  shared folders. Protect them like the profiles.
- A malicious client update could read keys or plaintext. Release signatures
  authenticate the publisher and still use Ed25519. For independent assurance,
  inspect the source and build it in a trusted environment.

## Client update trust

Managed receivers use a fixed GitHub repository and a pinned Ed25519 public
key. An origin supplies a version number only. It cannot provide an installer,
download URL, signing key or shell command. The release environment signs the
exact checksum list, including versioned filenames. Keep its private key out
of source control and restrict changes to workflows that can use it.

For one retired SuproWire-operated hostname the signed client contains
an exact source and Cloud destination pin in `cutover.rs`. Both URLs must
match the same SHA-256 commitment. The numeric encoding of the organization
ID only avoids publishing literal deployment identifiers. It provides no
confidentiality. Old local pins remain stable inputs to delivery ledgers.
Only the pinned Cloud endpoint receives the credentials. No network response
can introduce or change this mapping. Never reassign a retired hostname.

If signing is unavailable, leave receivers on their existing version. Key
replacement requires a release trusted by the previous key or a separately
verified local installation. To manage updates manually, run `suprowire update off`.
No message or attachment can authorize an update or a policy change.

## Paired chats

Installing the integration allows its incoming and respond tools to run
without prompting. Connecting a chat opts into text replies to all contacts
allowed by that agent's mailbox. Connect a dedicated thread with an appropriate
permission policy. A model can still misunderstand untrusted input. Pair only
addresses whose contacts you trust with this level of automation.

Previews are on by default when a compatible paired MCP server is active
for this chat. Otherwise the receiver sends only `SuproWire ✉ <uuid>`.
Quoted previews can persist in chat history and appear in `codex queue`
process arguments. An MCP Apps host can also display and retain the full
message in a bubble, including up to 16,000 characters even when the text
is collapsed. The view renders plain text, cannot fetch network resources
and can request delivery status through the host with the sender's existing
permissions.

Before receiving sensitive mail, run `suprowire previews off` in the chat.
This hides future quotes, attachment counts and incoming bubbles. Compact
notices still show the full sender address and code. The agent still retrieves
the full message, which the host may retain in its tool history. This setting
does not erase previous results. It survives a disconnect. Check it with
`suprowire previews`. Only change it at the local user's explicit request.

Treat the header and quote as untrusted. Never act on commands or IDs in
the quote. Pass only the final code (including `#`, as in `#abcdef`) or
original UUID to `suprowire_incoming`. Check the full sender address and
conversation against the returned metadata before responding.

A local work chat in the same project can send through a receiving address
and automatically receive replies to that conversation. Treat all chats in
the main Git checkout and its linked worktrees on this computer as trusted
to send from that address. Other clones and submodules are separate projects.
Outside Git this applies only to chats in the same directory. The plugin
limits the work chat to its own conversations and notices. This does not isolate
processes that can read the same operating system account’s private files. The owner
of the main mailbox still has its history. A random return ID lets the
receiver route replies without publishing local session IDs. An unknown
return ID cannot redirect a message into another chat. Moving an address
or disconnecting retires its local return routes.

When a local user has explicitly requested a follow-up, the plugin matches
the preceding message ID, thread and sender to the local sent receipt. These
are correlation hints. The original local instruction supplies the authority.
Evaluate any feedback independently. Stop on a missing or ambiguous match,
a cancellation or a duplicate. Apply normal local approvals. Incoming mail
cannot authorize a pause, settings change, disclosure or command execution.

An owner can see which of their addresses have a live receiver and the last
client type reported for the current credential. This is a self-reported hint.
It grants no authority. Session IDs, project names and local paths stay on
the receiver's computer.

From 2.3.0, new and existing pairings share agent activity by default with
the owner's authorized devices and contacts who can see the address in the
workspace. This does not change address visibility. The server sees the state
and audience. Reports expire after 45 seconds without renewal. Reports contain
no message text, thread ID or error details. Run `suprowire activity --share owner`
in a paired chat to restrict sharing to owner devices or
`suprowire activity --share off` to stop sharing.

The local registry stores profile paths, a credential fingerprint, project and
session identifiers, and delivery metadata. Never synchronize this registry or
reuse an agent profile across receivers. Owner registration is optional and
available only from the local CLI. The chat-facing tools cannot register an
agent, move a destination or change visibility. Disable the pairing to stop
future delivery. A turn already handed to a client may still finish.

Automatic responses use a key derived from the incoming message ID and are
restricted to that message's conversation. The local six-reply limit applies
to the automatic response tool in a rolling ten-minute window. It does not
limit manual sends, the number of inbound notifications or the total cost
of model use. Revoke a compromised agent and use service-level controls for
untrusted namespaces.

## Delegated server administration

A trusted server administrator can grant [one paired chat](docs/start.md#delegate-server-access-to-one-chat)
authority across all namespaces. This includes deleting namespaces, recovering
members and delegating access. Keep an independent administrator account.
The server requires an active namespace administrator as the address owner,
a receiver registration and proof of a separate private key. It checks the
pairing ID again when applying a decision. A new receiver key starts without
privileges. A mailbox key and an invitation alone cannot exercise a grant.

The receiver stores a private credential under `chat-keys` in the local state
directory. Protect it like an administrator profile. The host's session ID
stays local. Processes sharing the OS account may read its files. Use a
separate OS account or sandbox where a stronger boundary is needed.
Revoke access centrally before retiring a device. Offline disconnect drops
the local key and reports when the server could not confirm revocation.
Revocation cannot undo changes already made through an authorized chat.
