# ADR-0002: Local governance store and authenticated attestations

**Date:** 2026-07-15  
**Status:** Accepted for version 1. Superseded in version 2 by [ADR-0006](ADR-0006-vault-approvals-and-audit.md).

## Context

The stateless planner could calculate risk but could not prove capability,
prevent idempotency collisions across operational domains, retain approvals, or
detect evidence tampering. Browser-originated claims are not sufficient proof
that a Cisco operation is authenticated or authorized.

## Decision

Use bundled SQLite behind Rust repositories for local governance state. Scope
idempotency by provider, environment, tenant, OS principal, operation, and key.
Allow only authenticated Rust provider adapters to create expiring capability
attestations. Enforce requester/approver separation and append canonical,
secret-rejecting, SHA-256-chained evidence in the same transaction as each
governance transition.

All change records remain non-executable. Capability and approval records are
necessary but not sufficient: rollback, bounded execution, independent
verification, and stronger identity/evidence anchoring remain blockers.

## Consequences

- Restart-safe plans and exact replays are available now.
- Browser code can list capability truth but cannot manufacture it.
- A bundled SQLite dependency increases binary size but avoids unmanaged host
  DLL/version drift and keeps the desktop deployment self-contained.
- Hash chaining detects modification within a retained chain but does not stop a
  privileged local user from replacing the full database.

## Rollback

Remove the control-plane commands and module, then archive the SQLite file. No
Cisco state changes are involved. Credential migration is one-way at the record
format level; recovery requires the OS-backed key and the separately documented
runbook rather than restoring plaintext behavior.
