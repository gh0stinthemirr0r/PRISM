# Compliance with the engineering standards

**Assessed:** 2026-12-29, version 2.0.1. **Against:** the [engineering standards](ENGINEERING_STANDARDS.md) of PRISM.

*Compliant* means that everything the standards ask for is there and was checked. *Partial* means that a real control
exists and something is missing, which is named. Whatever is missing against a MUST has an [exception](#exceptions)
with an owner and an end.

## Matrix

| Area | State | Evidence | What is left |
| --- | --- | --- | --- |
| Standards and contract for AI | Compliant | [`AGENTS.md`](../AGENTS.md), [ENGINEERING_STANDARDS.md](ENGINEERING_STANDARDS.md), `.editorconfig`, `.gitattributes` | EX-008 |
| Decisions and workbook | Compliant | [Eleven decision records](README.md#decisions), one [workbook](workbook) entry for each piece of work | EX-009: nobody else has reviewed it |
| Typed contracts, checked input | Compliant | The types of the interface are generated from the engine, and the pipeline fails if they are out of date. The engine parses and bounds every input itself. Strict TypeScript | – |
| Quality of the interface | Compliant | `svelte-check`, ESLint and Prettier without a single warning, unit tests, browser tests | – |
| Quality of the Rust code | Compliant | No `unsafe` in any crate, Clippy with warnings as errors, `rustfmt`, a pinned compiler | – |
| Least privilege of the desktop app | Compliant | One capability: five commands of its own, text to and from the clipboard, links with `http` and `https`. No shell, no file access, no developer tools. The content policy allows only the app's own scripts | Styles may be inline, because the terminal and the charts set them |
| Time limits, bounded work, retries | Compliant | Every wait is bounded. 24 switches at once by default, at most 128. Every job can be stopped. Requests to Catalyst Center are tried five times at most, with growing random pauses and respect for `Retry-After`. Three rejected logins stop a job | – |
| Structured errors | Partial | Fifteen fixed codes that say whether trying again makes sense, a message, a next step. Mistakes in PRISM have a reference that is also in the log | EX-010 |
| Safe procedure for changes | Compliant | [CHANGES.md](CHANGES.md): plan with difference and way back, risk, approval by somebody else, check right before, one switch first, verification over a second session, put back, signed evidence. The tests notice every [fault that was planted](../tools/faults.txt) in it ([VALIDATION.md](VALIDATION.md)) | EX-004: never done on a real switch |
| Idempotency | Compliant | A plan runs once. If a switch already is the way the plan wants it, nothing is sent. A run that was cut off is found at the next start, and its switches count as unknown | – |
| Secrets | Compliant | Encrypted vault, key in the credential store of the operating system, optional passphrase. A test searches the stored files for passwords. Masked in everything that is shown, exported or logged | The data key cannot be replaced without starting over |
| Identity of controllers and switches | Compliant | Certificates are checked against the computer, one authority, or one fingerprint that a person confirms every year. Each decision is in the audit log. Host keys of switches are remembered | – |
| Observability | Partial | Log with levels, kept for two weeks. Every job has an outcome for each switch. Audit log. References from the screen to the log | No metrics, no traces, no package for support. PRISM runs on one desktop and has nobody to send them to |
| Depth of tests | Partial | Unit tests, properties over generated configurations, the real engine against a simulated network over SSH and HTTPS, the built program, a browser with accessibility checks, planted faults | EX-004, EX-006 |
| Supply chain | Partial | Lock files. Actions pinned to a commit. Licenses, origins and known vulnerabilities checked for both languages, also every week. A CycloneDX list of components and the texts of their licenses come with every build. GitHub looks for secrets in everything that is pushed | EX-005, EX-007 |
| Cryptography and agility | Compliant | [CRYPTOGRAPHY.md](CRYPTOGRAPHY.md): an inventory, a version in everything that is encrypted or signed, hybrids with ML-KEM offered for SSH and TLS | EX-002 |
| Backup and restore | Compliant | One encrypted file, read back before it counts. Damaged, shortened and edited ones are refused. A restore can be tried without touching the data ([OPERATIONS.md](OPERATIONS.md#backups)). An update copies the data before it changes their form | – |
| Release | Partial | Optimized, without debug information, checksums, installers for one person and for many computers | EX-005 |

## Exceptions

The owner of all of them is the maintainer of PRISM.

### EX-002: Switches and controllers are not ready for quantum computers

- **Impact:** Somebody who records management traffic today may be able to read it later. Host keys and certificates
  could be forged one day.
- **Meanwhile:** PRISM offers hybrids with ML-KEM first and shows for every session what was agreed. Management
  traffic belongs in a network of its own.
- **Look again when:** Cisco announces ML-KEM or ML-DSA for IOS XE, NX-OS or Catalyst Center, or on 2027-12-29.
- **Ends when:** The platforms in use agree on hybrids, seen in *Devices* with `security:quantum-safe`.

### EX-004: PRISM has never talked to a real switch or controller

- **Impact:** What it knows about the output of `show` commands, about defaults and about the way a switch writes a
  line can be wrong in places. The simulated switches share a part of that knowledge, so they cannot find it.
- **Meanwhile:** What PRISM cannot read stays unknown. A change is compared on the switch itself, and put back if
  anything differs. Changes to real switches are off until somebody turns them on.
  [VALIDATION.md](VALIDATION.md#beginning-on-real-switches) describes how to begin.
- **Look again when:** A platform or a new main version of its software is added.
- **Ends when:** For every platform in use, a switch was read, changed and put back, and the results are in
  VALIDATION.md.

### EX-005: Installers are not signed, and PRISM does not update itself

- **Impact:** Windows warns, and nobody can tell from the file who made it. Corrections arrive only when somebody
  installs them.
- **Meanwhile:** Checksums, and the list of components for tools that look for vulnerabilities. The owner decided on
  2026-12-29 to publish 2.0.0 without a signature, and 2.0.1 on the same day. There is no certificate yet. The releases
  and the README say so.
- **Look again when:** The next version is released.
- **Ends when:** The pipeline builds, signs and attests the installers, and an update is checked against a key
  before it is installed.

### EX-006: Only Windows was tried

- **Impact:** The code knows the folders and credential stores of macOS and Linux, but nobody has built or started it
  there.
- **Meanwhile:** Installers are made for Windows only.
- **Look again when:** Somebody needs another system.
- **Ends when:** The pipeline runs all tests there, and the desktop app was used there by hand.

### EX-007: `main` accepts what the pipeline has not checked

- **Impact:** The pipeline ran on GitHub for the first time on 2026-12-29, and passed. But it runs after a push to
  `main`, and nothing stops one that breaks something.
- **Meanwhile:** The commands in [DEVELOPMENT.md](DEVELOPMENT.md#before-you-hand-something-over) before every change.
- **Look again when:** A second person works on PRISM.
- **Ends when:** `main` accepts only what has passed.

### EX-008: The source files of the standards were not at hand

- **Impact:** The rules were taken over from version 1. Whether the two files still have the recorded hashes was not
  checked.
- **Meanwhile:** [ENGINEERING_STANDARDS.md](ENGINEERING_STANDARDS.md) counts.
- **Look again when:** The files are available.
- **Ends when:** The hashes were compared, and differences were taken over.

### EX-009: Nobody else has reviewed version 2

- **Impact:** Design, code and tests come from one author, an AI that worked for the maintainer. A wrong assumption can
  be in all three.
- **Meanwhile:** Decision records, properties instead of examples, planted faults, and this file.
- **Look again when:** Before the first change to a switch that matters.
- **Ends when:** Somebody who knows Cisco networks has reviewed `change.rs`, `script.rs` and `config/meaning.rs` in
  `prism-core` and `execute.rs` in `prism-engine`, and somebody who knows security has reviewed `vault.rs`,
  `audit.rs` and `rpc.rs`.

### EX-010: Expected refusals have no identifier

- **Impact:** The standards want one on every error. PRISM gives one only to mistakes of its own, because only those
  leave something in the log that it could lead to.
- **Meanwhile:** A refusal explains itself where it happens. Jobs and plans have numbers, and their outcomes are kept.
- **Look again when:** Somebody other than the user has to look into refusals.
- **Ends when:** Every error has one, or the rule says that this is enough.

### Closed

| | |
| --- | --- |
| EX-001, warnings were not treated as errors | Closed on 2026-12-29. There are none, and the checks fail with the first |
| EX-003, the layout of a Word document was not inspected | Closed on 2026-12-29. Taken up by EX-008 |
| EX-011, the compiler was not pinned | Closed on 2026-12-29. `rust-toolchain.toml` names the one that built 2.0.0, and Dependabot raises it |
