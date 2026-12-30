# ADR-0001: Safe network change lifecycle

**Date:** 2026-07-15  
**Status:** Accepted. Carried out in full by version 2; [ADR-0004](ADR-0004-typed-commands-are-read.md) replaces the
rejection of typed commands.

## Context

PRISM already contains Catalyst analysis and remediation code and is expanding
across Cisco controllers and direct-device transports. Allowing each feature to
mutate independently would duplicate authorization, retry, evidence, and
rollback logic and make partial failures unsafe.

## Decision

All write-capable providers and direct-device adapters will use one governed
change lifecycle: draft, resolve, precheck, deterministic plan/diff, approval,
bounded execution, independent verification, rollback/remediation, and immutable
evidence.

The first implementation is a dry-run-only Rust planner. It validates target
scope, derives a target-order-independent SHA-256 plan hash and idempotency key,
classifies risk/blast radius, selects candidate transports, emits structured
prechecks, and records verification/rollback requirements. It always returns
`executionAllowed: false`. Mutating plans remain blocked until authenticated
operation capability and provider-specific rollback evidence exist.

## Consequences

- Provider/device features gain a common safety contract and UI representation.
- Idempotency and evidence can be centralized instead of reimplemented.
- Mutation delivery is slower initially because authentication, approval,
  persistence, and verification are mandatory dependencies.
- A discovered open API/SSH port is never treated as proof that a requested
  operation is authorized or supported.

## Alternatives considered

- **Direct execution from existing feature pages:** rejected because safety and
  evidence behavior would remain inconsistent.
- **Expose arbitrary SSH command plans:** rejected because it expands the Tauri
  trust boundary and makes validation/rollback unreliable.
- **Wait for the complete workflow engine:** rejected because a deterministic
  non-mutating planner provides useful risk/scope feedback now and establishes
  the contract incrementally.

## Security impact

The planner accepts only typed operation kinds and discovered profiles; it does
not accept arbitrary commands or credentials. Validation errors use a stable
code and correlation identifier. Plan output contains endpoint identity and may
be operationally sensitive, so durable storage/export requires encryption,
retention, and redaction controls before implementation.

## Operational impact

No network state changes. Operators can generate reproducible dry-runs and see
why a plan is blocked. Future execution must persist idempotency scope, approvals,
checkpoints, sanitized evidence, and stop conditions.

## Rollback plan

Remove the planner command/UI while leaving discovery operational. No device or
database migration rollback is required because this tranche is stateless and
non-mutating.
