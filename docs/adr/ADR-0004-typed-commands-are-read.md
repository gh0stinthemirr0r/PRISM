# ADR-0004: Typed commands are read before they are planned

**Date:** 2026-12-29
**Status:** Accepted. Replaces one point of [ADR-0001](ADR-0001-safe-network-change-lifecycle.md).

## Context

ADR-0001 rejected plans with free SSH commands, because they could not be validated or rolled back. But network
engineers do need commands that no form foresees, and without a governed way they use a terminal, where nothing is
reviewed, verified or recorded.

The danger is not typing itself. It is that a command line means different things in different places. `sp 100`
may be *speed* or *spanning-tree*. `description X` below a class map that does not know descriptions belongs to
the section around it, or to none. A switch takes a command for itself when a section never opened.

## Decision

A plan accepts typed commands only after PRISM has read them the way a switch would:

- Short forms are written out. If a word could mean two things, the plan asks instead of guessing.
- Every section is entered and left explicitly, ranges are taken apart, and every line has exactly one place.
- What PRISM does not know for certain is asked about, not sent. What cannot be undone is refused.
- The result is the text the approver sees and signs. It is also exactly what is sent.

While the change runs, PRISM compares the mode the switch is in after each line with the mode the line needs. If a
line lands somewhere else, the change stops and is put back.

Commands take the same path as every other change: rehearsal, approval, one switch first, verification over a new
session, and a computed way back.

## Consequences

- The reader has to know the grammar of the commands it accepts. That is a list which grows, and an unknown
  section is refused rather than passed through.
- The reader is tested against a second, independently written grammar in the simulated switch, with random
  scripts. Both must agree on where each line lands.
- The terminal stays what it is: a direct line to a switch, recorded, with a warning before several lines or
  dangerous ones are pasted. It is not a way around the change process for people who should use that.

## Alternatives considered

- **Send what was typed, and compare the configuration afterwards:** rejected. By then a wrong line has already
  worked.
- **Only allow templates:** rejected, because everything else would keep happening outside PRISM.
