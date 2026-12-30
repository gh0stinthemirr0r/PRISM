# PRISM engineering standards

## Normative adoption

PRISM adopts version 1.1 of both engineering standards supplied on 2026-07-10:

- `ENGINEERING_STANDARDS_AI_ADHERENCE.md`
  - SHA-256: `2B9E91C2036632CF18DACB55CFC6F437DAAC20FF37069D7DD8D83E91B09710BD`
- `Software_Engineering_Standards_Guide_Modern_Engineer.docx`
  - SHA-256: `989E8F42C87E648ABAB04EB898089F2DBBBC974FAEF36C72D34F1E4B84A4180C`

The Markdown adherence contract is authoritative where wording differs. This file makes the applicable requirements
operational inside PRISM. It does not weaken the source standards. `MUST`, `SHOULD`, `MAY` and `NEVER` retain their
normative meanings.

Version 2 takes over the rules below unchanged from version 1. Both source files were not on the computer where
version 2 was written, so their hashes were not checked again. How far version 2 fulfills each rule is in
[STANDARDS-COMPLIANCE.md](STANDARDS-COMPLIANCE.md).

## PRISM non-negotiables

1. Production behavior must be typed, validated, deterministic where expected, observable, secure by default, and
   testable without live Cisco infrastructure.
2. Vendor/controller/device behavior belongs behind explicit adapters. Domain logic must not depend on Svelte
   components or transport-specific payloads.
3. Every external call requires a timeout. Fan-out is bounded, cancellable, and rate-aware; retries use capped
   exponential backoff with jitter and a budget.
4. Tauri IPC is a security boundary. Every payload is validated in Rust and errors use stable machine-readable codes,
   safe messages, retryability, and a correlation identifier.
5. Credentials are referenced by opaque identifiers and stored only in the OS credential store or fail-closed
   encrypted vault. Secrets never enter browser code, logs, errors, exports, test fixtures, or workbook entries.
6. Strict TLS is the default. Private PKI uses trusted CA material or pins. Self-signed access requires an explicit,
   scoped, time-bounded exception.
7. No network mutation is executable without desired/observed state, a deterministic plan/diff, idempotency,
   risk/blast-radius classification, authorization, prechecks, approval, bounded execution, independent verification,
   audit evidence, and rollback or compensating action.
8. Prefer supported Cisco controller/device APIs, then NETCONF/RESTCONF/NX-API, and use SSH only through an
   allowlisted, audited operation adapter. Never expose arbitrary shell execution through IPC.
9. Security-sensitive changes include threat/abuse reasoning, secret and least-privilege checks, crypto/PQC posture,
   rollback, and failure-path tests.
10. AI-generated work remains untrusted until formatted, compiled, linted, tested, reviewed against current
    architecture, documented, and recorded in the active workbook.

## Required repository evidence

- `README.md`, `CONTRIBUTING.md`, `SECURITY.md`, `.editorconfig`, lockfiles, and formatter/linter configuration.
- Architecture, security, API/data/observability/testing documentation as those surfaces are implemented.
- `docs/adr/` for durable decisions and `docs/workbook/` for chronological engineering handoff.
- CI gates for formatting, type checking, linting, unit/integration tests, and builds; supply-chain scanning and
  SBOM/signing gates mature before release.
- A living standards matrix that labels requirements `compliant`, `partial`, `planned`, or `not applicable` and never
  represents a foundation as complete.

## Definition of done

A change is complete only when acceptance criteria and trust boundaries are clear; contracts and migrations are
updated; format, lint, typecheck, tests, and builds pass at the applicable baseline; failure paths are covered;
important state transitions are observable; secrets remain protected; security/PQC and rollback implications are
assessed; docs/runbooks are current; and the workbook contains exact validation evidence plus a continuation handoff.

## Deviations and exceptions

A MUST deviation requires either an ADR or an owned entry in [STANDARDS-COMPLIANCE.md](STANDARDS-COMPLIANCE.md) with
impact, fallback, owner, review trigger, and remediation path. A failing or unavailable tool is evidence to record,
not a reason to claim the associated control passes.
