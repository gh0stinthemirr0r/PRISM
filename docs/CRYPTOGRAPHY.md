# Cryptography

An inventory of every place where PRISM uses cryptography, what it uses there, and what would have to happen to
replace it. PRISM does not claim that it, or the devices it talks to, are safe against quantum computers. It shows
for every session what was agreed.

## Inventory

| Where | What | Key | Against a quantum computer | How it can change |
| --- | --- | --- | --- | --- |
| Encrypted data (passwords, configurations, plans, recordings) | AES-256-GCM, a random nonce for each record, bound to the record it belongs to | Random 256-bit key | Good enough: the key is long and symmetric | The first byte of each record names the format |
| Wrapping that key | AES-256-GCM with SHA-256 over the device key and, if set, the passphrase key | Device key in the credential store of the operating system | As above | Rewrapped whenever the passphrase changes |
| Passphrases | Argon2id, 64 MiB, 3 passes, 16-byte salt (RFC 9106, second recommended option) | – | As above | Costs are stored beside the salt |
| Backups | AES-256-GCM in pieces of 1 MiB, each bound to the file, its place and whether it is the last | Two keys from the passphrase of the backup: Argon2id as above, then SHA-256 for each purpose | As above | The first line names the format and the costs |
| Audit log | SHA-256 chain, Ed25519 signature on every entry | Derived from the data key | Signatures could be forged in the future. The hash chain still shows changes to a copy you kept | The digest names its version. An ML-DSA signature can be added beside the first |
| Approvals and evidence | Ed25519 over the hash of the plan and the terms of the approval | Encrypted with the approver's passphrase | As above, but an approval lives for hours | The signed text names its version |
| SSH to devices | See below | Host keys are pinned on first use | Session keys are safe where both sides support a hybrid. Host keys are not | Three levels, for everything or for one device |
| HTTPS to controllers | TLS 1.2 and 1.3 with rustls and AWS-LC. `X25519MLKEM768` is offered first | Certificates of the computer, one authority, or one fingerprint for at most a year | Safe where the controller supports the hybrid. Certificates are not | Follows the library |
| Token of `prism serve` | Random, compared in constant time | In memory | Not affected | – |
| Installers | Not signed | – | – | See [exceptions](STANDARDS-COMPLIANCE.md#exceptions) |

## SSH levels

| Level | Adds | For |
| --- | --- | --- |
| Modern only | Hybrids of ML-KEM with X25519, P-256 and P-384; curve25519, NIST curves, group 16, group 14 and group exchange with SHA-2; Ed25519, ECDSA and RSA with SHA-2; AES-GCM, ChaCha20-Poly1305, AES-CTR; HMAC with SHA-2 | IOS XE 17, NX-OS 9 and later |
| Modern, then older ones (default) | Group 14 and group exchange with SHA-1, `ssh-rsa`, HMAC-SHA1 | Most IOS 15 switches |
| Allow outdated ones | Group 1, AES-CBC | Hardware that knows nothing better. Decide this for single devices |

PRISM names every algorithm itself, best first, so that an update of the library cannot change what is offered. In a
group exchange it asks for 2048 to 4096 bits, because Cisco switches turn down larger groups. A login is one attempt:
PRISM asks what the device takes, and then types the password once.

DSA keys are never accepted. After each connection PRISM records what was agreed and calls it *quantum-safe*,
*modern* or *weak*. *Devices* can be searched for it: `security:weak`.

## Post-quantum status

| What | Status |
| --- | --- |
| Key agreement | Hybrids of ML-KEM, for SSH and TLS, where the other side offers one. Cisco switches in general do not yet |
| Signatures | Classical everywhere. Neither SSH servers on switches nor public certificate authorities offer ML-DSA today |
| Data at rest | Symmetric, 256 bit |

**What that means.** Someone who records management traffic today may be able to read it later, including
configurations. Until switches support hybrids, keep management traffic on its own network, prefer switches that
agree on modern algorithms, and change passwords regularly.

**Review this when** Cisco announces ML-KEM or ML-DSA for IOS XE or NX-OS, when rustls or russh gain ML-DSA, or
after a year.

## Rules for contributors

- Never offer a way to accept any certificate or host key.
- Never lower the default level because of one device. Set the level for that device.
- Never call a session quantum-safe because of a version number or an open port, only because of what was agreed.
- Name the version in everything that is signed, hashed or encrypted.
- Keep secrets in `Zeroizing` types, out of `Debug`, out of logs and out of the interface.
