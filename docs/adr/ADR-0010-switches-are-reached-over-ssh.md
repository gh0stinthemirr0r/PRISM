# ADR-0010: Switches are reached over SSH, controllers over their API

**Date:** 2026-12-29
**Status:** Accepted

## Context

The [engineering standards](../ENGINEERING_STANDARDS.md) prefer the APIs of controllers and devices, then NETCONF,
RESTCONF and NX-API, and allow SSH only through an allowlisted, audited adapter. Version 1 looked for these services
on every switch, but in the end read and changed switches over SSH as well, without such an adapter.

What PRISM promises depends on two things: it has to see the configuration *as the switch has it*, and it has to be
able to take a change back *exactly*.

## Decision

- **Inventory comes from the controller's API.** Catalyst Center is asked over HTTPS, page by page. Many of them have a
  certificate that nobody vouches for. A person can accept exactly that one after comparing it, but only for a year:
  the standards allow such an exception only with an end. PRISM asks again a month before.
- **Switches are read and changed over SSH**, through one adapter (`crates/prism-engine/src/ssh.rs`) that keeps the
  conditions the standards set:
  - *Reading* asks a fixed list of `show` commands. Nobody can add one through the interface.
  - *Changing* sends only the commands of an approved plan. PRISM has understood every one of them
    ([ADR-0004](ADR-0004-typed-commands-are-read.md)), and refuses what it does not know.
  - Both are bounded in time, size and number. The audit log has the outcome of a change for every switch. The
    commands themselves are in the plan, and the approval signs the plan's hash.
- **The terminal is for people.** It is the one place where free text reaches a switch, typed by a person who signed
  in, not by a program. When a session starts and ends is in the audit log. Settings can record what happens in it.
- *Access* on a device's page shows which management services answer, and whether they are safe. PRISM uses none of
  the others for changes.

## Why not RESTCONF or NETCONF

- **They do not reach the whole network.** Many IOS 15 switches have neither, and those are the ones with the most
  unused ports.
- **They need a service that is better off or restricted.** RESTCONF shares the web server of the switch, which was
  the way in for CVE-2023-20198. PRISM's own policies ask for it to be off or limited by source.
- **They show a model of the configuration, not the configuration.** Whatever a model leaves out would be missing
  from the comparison and from the way back, without anybody noticing.
- **Two ways to change something would need two sets of proof.** One adapter that is tested against a simulated
  network in every detail is safer than three that are half tested.

## Consequences

- PRISM depends on the text that `show` commands print. Parsing that text is a large part of `prism-core` and of its
  tests, and a new software version can break it. Then values become *unknown*, not wrong.
- One SSH session per switch while it is read. No session stays open afterwards.
- A provider for another transport can be added behind the same functions. It has to pass the same tests against the
  simulated network before it may change anything.

## Review this when

Cisco ends SSH configuration for a platform, or somebody needs a platform that only has an API, such as Meraki or
ACI.
