# ADR-0008: Policies are data

**Date:** 2026-12-22
**Status:** Accepted

## Context

The compliance checks of version 1 were code. One of them passed on `ip ssh version 1`, because it looked for the
words and not for the setting, and nobody outside the code could see that. Teams also need their own rules.

## Decision

A rule is JSON: which devices and ports it is for, what must be true of the configuration, why it matters, how
severe a deviation is, and the commands that fix it. The checks work on the parsed configuration (lines inside
sections, numbers, all, any, not), never on raw text. Packs of rules can be copied, edited and tried against the
stored configurations in the interface, and checked against files with `prism check`.

A check has four outcomes: it holds, it does not, it does not apply, or it is unknown because the configuration was
not read. Unknown never counts as passed.

A fix is a template with named values of the site. It becomes a normal plan with everything that belongs to it, so
applying a policy is a change like any other. Fixes with commands that cannot be undone are refused when a pack is
saved.

## Consequences

- Reviewing a policy does not need a programmer.
- Every result can explain itself: which part of the rule, which line, what was expected.
- The check language is small on purpose. What it cannot say, such as comparisons between devices, needs a new
  kind of check in the core.
