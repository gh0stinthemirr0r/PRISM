# ADR-0006: One vault, signed approvals and a signed log

**Date:** 2026-12-29
**Status:** Accepted. Supersedes [ADR-0002](ADR-0002-local-governance-store-and-attestations.md).

## Context

PRISM runs on one engineer's computer and holds credentials for a whole network. It has no server that could
enforce roles. So it must say honestly what it can prove and what it cannot.

## Decision

**Vault.** A random root key encrypts everything sensitive: credentials, stored configurations, plans,
recordings and signing keys. The root key is wrapped with a device key from the operating system's credential
store and, if a passphrase is set, with a key derived from it by Argon2id. Without the device key or the
passphrase nothing can be read, and PRISM offers to start over rather than pretending. There is no plain-text
fallback.

**Plans.** A plan never changes after it was made. Its hash covers every command, the way back, the state it was
made against, the targets and who asked for it.

**Approvals.** An approval is an Ed25519 signature over that hash with an expiry. For real switches the approver
must be somebody other than the author, and changes to real switches are off until somebody turns them on, with a
reason, for at most three days. An approver either signs on the same computer with a passphrase of their own, or on
another computer with `prism approve` and a key that PRISM never sees. Plans that only touch the simulated network
may be approved by their author.

**Audit log.** Every entry carries the hash of the previous one and a signature. A sealed marker names the newest
entry, so cutting entries off the end is noticed too. An evidence file contains the plan, its approval, what
happened and the log entries, and `prism verify` checks it without a database or a network.

## Consequences

- On one computer PRISM cannot prove that requester and approver are different people: whoever knows both
  passphrases can play both parts. Approval codes signed elsewhere give real separation. The interface and the
  documentation say so.
- Someone who controls the unlocked vault could rewrite the log and sign it again. Exported evidence that left the
  computer in time is the protection against that.
- Losing the key loses the secrets. Devices, ports, policies, exceptions and the log survive.
- The capability attestations of version 1 are gone. The checks before a change, made against the device itself,
  took their place.
