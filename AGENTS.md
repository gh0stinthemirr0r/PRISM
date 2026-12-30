# PRISM engineering operating contract

All human and AI-assisted engineering in this repository must follow
[`docs/ENGINEERING_STANDARDS.md`](docs/ENGINEERING_STANDARDS.md) and the evidence and exceptions in
[`docs/STANDARDS-COMPLIANCE.md`](docs/STANDARDS-COMPLIANCE.md).

Before changing code:

1. Read the standards, relevant architecture and security documents, recent [ADRs](docs/adr), and the most recent
   relevant [workbook](docs/workbook) entry.
2. Inspect existing boundaries and preserve public contracts unless a change is explicitly intended and documented.
3. Prefer the smallest coherent, reversible implementation.

For every change:

- Treat Tauri IPC, vendor APIs, SSH/NETCONF/RESTCONF, filesystem access, and imported data as untrusted boundaries.
- Validate input, bound concurrency, set timeouts, return structured errors, redact secrets, and add tests at the
  appropriate layer.
- Never enable network mutation without a plan/diff, idempotency semantics, authorization, prechecks, approval policy,
  bounded execution, independent verification, audit evidence, and rollback or compensating action.
- Keep credentials in the OS credential store or encrypted vault. Never commit, log, display, or place secrets in
  workbook entries.
- Assess cryptographic agility and PQC fallback for security-sensitive changes.
- Run applicable format, lint, typecheck, test, and build gates before handoff. They are listed in
  [`docs/DEVELOPMENT.md`](docs/DEVELOPMENT.md).
- Update the active workbook entry with actions, decisions, validation, risks, and continuation status.

Deviations from a MUST requirement require an ADR or a clearly owned exception in
[`docs/STANDARDS-COMPLIANCE.md`](docs/STANDARDS-COMPLIANCE.md) with a review trigger and remediation path.

## Good to know

- Nothing needs a real switch. After `npm run build`, `npm run serve` starts PRISM with a simulated network that
  speaks real SSH.
- The domain logic is in `crates/prism-core` and has no input or output. Rules never live in the interface.
- After changing a method or a type of the engine, run `npm run types`.
