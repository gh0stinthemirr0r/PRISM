# ADR-0005: A simulated network that is reached for real

**Date:** 2026-12-22
**Status:** Accepted

## Context

The engineering standards ask for behavior that can be tested without live Cisco equipment, and forbid changing a
network whose rollback path has never been tried. Mocks at the level of function calls test that the code calls
itself. They would have missed most of the defects of version 1, which were about what devices really answer.

## Decision

`prism-lab` simulates 24 Catalyst and Nexus switches and a Catalyst Center. PRISM reaches them through real SSH
and HTTPS on the loopback address, with the same client code, algorithms, timeouts and prompts as in production.
The switches keep a configuration, accept and refuse commands, renumber, save, and can be broken on purpose: one
rejects the login, one needs an enable password, one ignores a command, one only speaks outdated SSH, one is off.

The same simulation serves four purposes:

- **Tests:** the engine's integration tests run whole changes, failures and put-backs against it.
- **Rehearsal:** before approval, a plan runs on copies of its switches that are built from their stored
  configurations, forwards and backwards.
- **Demonstration:** PRISM can be tried without a network.
- **Development:** the interface is built against a full estate.

Its command grammar is written independently of the one PRISM reads with ([ADR-0004](ADR-0004-typed-commands-are-read.md)).

## Consequences

- A test failure usually means a real defect in how PRISM talks to devices.
- The simulation is an approximation. It knows the commands PRISM needs, not all of IOS. A passed rehearsal says
  "the commands are accepted and can be taken back", not "the hardware will behave".
- Only the addresses where the simulated switches listen while they run count as simulated. Nothing a user can
  enter makes a real switch look like a simulated one, which matters because simulated plans have easier rules.
- Results against real hardware are still needed before a first rollout. See [Validation](../VALIDATION.md).
