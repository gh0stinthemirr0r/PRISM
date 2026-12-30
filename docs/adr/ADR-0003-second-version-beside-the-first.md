# ADR-0003: A second version, built beside the first

**Date:** 2026-12-22
**Status:** Accepted

## Context

Version 1 grew feature by feature. Its analysis, its pages and its SSH code each kept their own idea of what a
port is. Running its code against recorded device output showed defects that came from that structure rather than
from single mistakes:

- A port without any evidence scored 100 and was offered for shutdown, because missing data counted as "idle".
- The configuration of a port was looked up under a name that the store never used, so most ports on Gigabit
  switches had no configuration in the 802.1X report.
- Everything after the last interface of a configuration was read as part of that interface.
- Shutting ports down sent one long string, checked nothing, and reported success.

Repairing these one by one would have kept the structure that produced them.

## Decision

Rewrite PRISM at the root of the repository and keep the first version unchanged in `v1/`, for reference only.
Nothing in version 2 imports from it, builds it or opens its data.

The new version is built in layers that only know the ones below:

1. `prism-core`: everything PRISM knows about networks, without any input or output.
2. `prism-engine`: storage, secrets, connections, jobs and changes.
3. `prism-lab`: a simulated network that is reached over real SSH and HTTPS.
4. `prism-cli` and `apps/desktop`: two thin hosts of the same engine.
5. `ui`: one interface for both, which only knows the engine's typed methods.

Two rules hold everywhere. *Unknown is not the same as no*: a fact that was not read stays unknown, and every
conclusion carries its reasons. *Nothing is claimed that does not work*: a page only shows what the engine can do.

The technology stays: Rust, Tauri 2, Svelte. It was not the problem, and the team knows it.

## Consequences

- Version 1 data is not migrated. Its credentials are encrypted with its own key, and its analysis results are
  the part that was wrong. Switches are added again from Catalyst Center or from a list.
- The two can be installed side by side. They have different identifiers and different data folders.
- `v1/` can be deleted once nobody needs to look something up. Nothing depends on it. The owner decided so on
  2026-12-29, before version 2 was published. So version 1 is not part of this repository.

## Alternatives considered

- **Repair version 1 in place:** rejected, because evidence, names and change execution would have needed new
  foundations under pages that kept running on the old ones.
- **A new repository:** rejected, because history, issues and links belong to one product.
