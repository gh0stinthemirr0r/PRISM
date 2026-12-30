# Security model

What PRISM protects, against whom, and where its protection ends. The algorithms are listed in
[CRYPTOGRAPHY.md](CRYPTOGRAPHY.md); how a change is controlled is in [CHANGES.md](CHANGES.md).

## What is worth protecting

- The passwords PRISM signs in with, and everything secret inside configurations.
- The switches: nobody should be able to use PRISM to change one without the agreed procedure.
- The record of who did what.

## What PRISM treats as untrusted

Everything that does not come from its own engine: what switches and controllers answer, configuration files, device
lists, policy packs, approval codes, evidence files, and every request from its own interface.

## Defenses

| Threat | Defense |
| --- | --- |
| Someone copies the data folder | Passwords, configurations, plans and terminal recordings are encrypted. The key is wrapped by a second key in the credential store of the operating system, and by a passphrase if one is set |
| Someone finds a backup | The whole file is encrypted, and opens only with its passphrase, which costs 64 MiB and three passes for every guess. An edited or shortened file is refused |
| Someone sits down at the unlocked computer | Lock by hand or after idle time. While PRISM is locked, the engine answers nothing but how to unlock it. Wrong passphrases make it wait longer and longer |
| A false switch or a man in the middle | SSH host keys are remembered. A changed key stops the connection until a person has compared it. Certificates of controllers are checked against the authorities of the computer, one given authority, or one fingerprint. The fingerprint counts for a year. Then a person has to compare it again. There is no "accept anything" |
| Weak encryption on the way | Modern algorithms are tried first, post-quantum ones where the other side knows them. Outdated ones need a decision for each device. The result of every session is shown |
| A dangerous or mistaken change | One procedure for every change, and no way around it in the engine: [CHANGES.md](CHANGES.md) |
| A wrong password locks the account everywhere | Until a switch has accepted a login, at most three try it at a time. After three rejections the job stops using it, and schedules leave it alone until somebody has changed it or it works again |
| One person alone changes the network | Real switches need the signature of somebody else, over exactly this plan |
| Somebody edits the audit log | Entries are chained and signed, and the newest one is marked in a sealed record. *Audit → Check* finds edits, gaps and a cut-off end |
| A hostile answer from a switch | Answers are parsed by code without `unsafe`, with limits on size and time. They are shown as text, never as HTML |
| A hostile web page | The desktop window only shows its own pages, and its content policy allows no foreign script, frame or connection. `prism serve` listens on this computer only, answers only to its own host name, and wants a token in a header that other sites cannot send |
| Secrets in exports, reports and logs | Passwords, keys and communities are masked wherever a configuration or a command is shown, compared, searched, reported or exported. There is no way to unmask them. Every export is written to the audit log |

The page in the desktop window can call five commands: ask the engine, listen to it, and save an export, save a
backup or restore one, each through the system's own dialog. It never learns a path and cannot read files, start
programs or reach the network. Links open in the browser, and only `http` and `https`.

PRISM connects to the switches and controllers you name, and to nobody else. It sends no telemetry and does not look
for updates. When a controller's certificate is checked against the authorities of the computer, the operating system
may ask the issuer whether it was revoked.

## Where the protection ends

- **Someone who controls your account controls PRISM.** They can read the memory of the running program and use the
  credential store as you. Set a passphrase: then a copy of your profile is not enough.
- **While PRISM is locked, its key stays in memory**, so that schedules can finish. Closing PRISM removes it.
- **On one computer, PRISM cannot prove that two names are two people.** Approvals are only as separate as the keys
  are. For real separation the approver signs on a computer of their own with `prism approve`.
- **Someone who has the vault can write a new history**, because the key that signs the log is derived from it. Keep
  signed evidence files somewhere else if that matters to you.
- **Not encrypted in the data folder:** names, addresses, inventory, facts about ports, findings, the titles of plans,
  the audit log and saved reports. Use disk encryption.
- **A terminal shows what the switch sends.** Recordings are encrypted, but they are not masked: if somebody ran
  `show running-config`, an exported recording contains the passwords in it.
- **Losing the key loses the data, unless there is a [backup](OPERATIONS.md#backups).** If the entry in the credential
  store or the passphrase is gone, nobody can read the encrypted parts any more. *Start over* keeps the inventory and
  asks for the passwords again.

## Reporting a problem

See [SECURITY.md](../SECURITY.md).
