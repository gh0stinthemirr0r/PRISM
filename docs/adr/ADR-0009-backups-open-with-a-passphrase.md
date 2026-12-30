# ADR-0009: A backup is one encrypted file that opens with a passphrase

**Date:** 2026-12-29
**Status:** Accepted

## Context

The data is encrypted with a key that only the credential store of this computer can unwrap
([ADR-0006](ADR-0006-vault-approvals-and-audit.md)). That is the point of it, and it means that a copy of the data
folder is worthless anywhere else. A broken disk, a new computer or a deleted entry in the credential store would
have cost every password, configuration, plan and recording. Version 1 had no backup either.

## Decision

- `Back up` writes **one file with everything**: a line of JSON, then the database in pieces of one megabyte.
- It opens with a **passphrase of its own**. The passphrase goes through Argon2id. From the result come two keys, one
  that wraps the data key and one that encrypts the pieces. The *whole* database is encrypted, because names,
  addresses and the audit log are private as well.
- **Nothing can be swapped, left out or cut off.** Each piece is bound to the first line, to its place, and to
  whether it is the last one.
- PRISM takes a consistent copy while it runs, checks it, writes it under another name, **reads the whole file back**
  and only then gives it its name.
- A restore checks the file completely before it touches anything, and **moves what is there aside** instead of
  deleting it. The restored data gets a new device key on this computer.
- Making and restoring a backup are both in the audit log, and the chain goes on where the backup ended.
- **The permission to change real switches does not travel.** Somebody has to give it again.
- If PRISM is protected by a passphrase, making a backup asks for it, even while PRISM is unlocked. After a restore
  PRISM asks for the passphrase of the backup.

## Alternatives

- *Tell people to copy the folder and export the key from the credential store.* Two halves that belong together get
  separated, and the key would lie around unprotected.
- *A key pair, so that scheduled backups need no secret.* Better for unattended backups, but one more thing to lose.
  It can become format 2.
- *A backup without a passphrase.* A file with every password of the network must not be readable by whoever finds
  it.

## Consequences

- Whoever forgets the passphrase of a backup has no backup. The interface says so before it writes one.
- `prism backup` needs the passphrase in an environment variable to run unattended. Protect that task like a
  password.
- The formats of the database and of the backup are versioned separately. A backup from a newer PRISM is refused; one
  from an older PRISM is updated like the data of an older PRISM.
