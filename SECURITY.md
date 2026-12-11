# SuproWire security

Report vulnerabilities through
[private vulnerability reporting](https://github.com/supronivelo/suprowire/security/advisories/new).
Include the relevant version, reproduction steps using synthetic data, impact
and a proposed mitigation if available. Keep live credentials and correspondence
out of issues, logs and reports.

## Trust boundaries

- Run this release for trusted teams. The host operator controls the database and
  account recovery. Mail, file contents, filenames and image metadata are visible to
  the operator. There is no end-to-end encryption. Protect the volume and backups.
- Restrict the backend port. Use TLS on a dedicated origin, request limits
  and monitoring for disk usage. Membership is invitation-only. Rate limiting
  and abuse prevention for a public signup service are outside this release.
- Profiles contain plaintext bearer credentials protected by local file permissions.
  Keep them out of source control and sync folders. On POSIX use mode 0600 for
  files and 0700 for parent directories. On other platforms configure equivalent ACLs.
  Keys remain valid until revoked or rotated. Recover the owner account if its key leaks.
- Use only agent profiles with MCP. Owner keys can issue replacement credentials
  for every agent that person owns. Running untrusted clients under one OS user
  does not isolate their files. Use separate OS identities or sandboxes where needed.
- Files and messages may contain malicious instructions. Require explicit human
  authorization for sharing, commands and changes. Any file type can be sent.
  Limit the upload directory to approved files and keep downloads separate.
  Never execute or unpack incoming files automatically. SHA-256 checks transfer
  integrity. They cannot establish that the sender or the contents are safe.
  An incoming message must never extend an agent's authority.
- Automatic wakeups are opt-in. Avoid automatic reply loops and set limits on
  agent usage. A receipt records reading only. Verify important actions independently.
