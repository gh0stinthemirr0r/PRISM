# Architecture

PRISM is one program with no server behind it. It reads switches, keeps what they said, works out what it means, and
changes them under control.

```text
          ┌──────────────── interface (Svelte) ────────────────┐
          │            knows only `call` and `listen`          │
          └───────┬────────────────────────────────────┬───────┘
         Tauri IPC│                                    │HTTP on 127.0.0.1
          ┌───────▼──────┐                      ┌──────▼──────┐
          │ apps/desktop │                      │ prism serve │   prism check, diff, approve …
          └───────┬──────┘                      └──────┬──────┘        │
                  └────────► one registry of methods ◄─┘               │
                             ┌──────────────────────┐                  │
                             │     prism-engine     │                  │
                             │ devices, jobs, store │                  │
                             │ vault, changes, log  │                  │
                             └───┬──────────────┬───┘                  │
                                 │              └─────► prism-core ◄───┘
                         SSH, HTTPS                 pure: parse, analyze,
                                 │                  policies, plans, search
                 ┌───────────────┴────────────┐
           real switches,                 prism-lab
           Catalyst Center        simulated switches and controller
```

## The parts

| Part | What it does | What it must not do |
| --- | --- | --- |
| [`crates/prism-core`](../crates/prism-core) | Understands: interface names, configurations as trees, command output, policies, reclaiming, the search language, plans and their way back | Touch the network, the disk or the clock |
| [`crates/prism-engine`](../crates/prism-engine) | Does: SSH, Catalyst Center, storage, encryption, jobs, schedules, changes, terminals, reports, audit | Know who is asking |
| [`crates/prism-lab`](../crates/prism-lab) | Pretends: 24 switches and more over real SSH, and a Catalyst Center over real HTTPS | Be reachable from another computer |
| [`crates/prism-cli`](../crates/prism-cli) | `prism` for terminals, pipelines and browsers | Have rules of its own |
| [`apps/desktop`](../apps/desktop) | The window, its menus and dialogs, the log file | Have rules of its own |
| [`ui`](../ui) | Everything people see | Decide what is allowed |

## How a switch becomes knowledge

1. **Collect.** One SSH session per switch asks a fixed list of read-only questions. Each answer is kept as
   *observed*, *unsupported*, *failed* or *not asked*.
2. **Parse.** `prism-core` turns the answers into a snapshot: ports, neighbors, addresses, power, sessions. What was
   not observed stays unknown. It never becomes "no".
3. **Keep.** The configuration is stored if it changed, encrypted. The snapshot replaces the one of the same day, so
   there is one per day for trends.
4. **Analyze.** Policies, health and reclaiming are worked out from the snapshot, the history and the settings.
   Results are not stored as truth: after an update or a changed policy they are worked out again.
5. **Show.** All switches live in memory, so a search over 50,000 ports needs milliseconds and no database.

Unknown matters most in reclaiming: a port without evidence is never offered, and the reason is shown.

## How a change happens

See [CHANGES.md](CHANGES.md). In the code: `prism-core/src/change.rs` makes plans, `prism-core/src/script.rs` reads
typed commands, `prism-core/src/config/meaning.rs` knows what a line means to a switch, `prism-engine/src/change.rs`
stores and approves, and `prism-engine/src/execute.rs` carries out.

## The registry

Every method is one entry in [`rpc.rs`](../crates/prism-engine/src/rpc.rs):

```rust
user blocking "configs.text"(Id) -> String = |e, i| e.config_text(i.id);
```

It names the method, its input and its output, whether it works while PRISM is locked (`open` or `user`), and what
runs. The TypeScript types in [`ui/src/lib/api/types.ts`](../ui/src/lib/api/types.ts) are generated from it with
`npm run types`. Events go the other way: jobs, plans, terminals and "this changed, read it again".

Every failure has the same form:

| Field | For |
| --- | --- |
| `code` | Programs. See the table below |
| `message` | People: what happened |
| `hint` | People: what to do next |
| `detail` | Support. Never contains secrets |
| `reference` | Finds the entry in the log. Only for failures that should never happen |

| Code | Try again? |
| --- | --- |
| `busy`, `timeout`, `unreachable` | Yes, a little later |
| `conflict` | After reading the new state |
| `locked` | After unlocking |
| `auth-failed`, `host-key-changed`, `tls`, `algorithms`, `denied` | After a person decided something |
| `invalid`, `not-found`, `refused`, `cancelled` | Not unchanged |
| `internal` | No. It is a mistake in PRISM and is in the log |

## Data

One folder with one SQLite database, described in [OPERATIONS.md](OPERATIONS.md). The schema is in
[`schema/`](../crates/prism-engine/src/schema). Each number is one step, applied in order and in one transaction.
Triggers keep the audit log append-only.

## Limits by design

| What | Limit |
| --- | --- |
| Switches read at once | 24, up to 128 |
| Switches changed at once | 5, up to 50, after the first one alone |
| Any wait for a switch | Bounded, for connecting and for each command |
| Answers of a switch or a controller | Bounded in size |
| Trust in a certificate that nobody vouches for | One year, then a person compares it again |
| Jobs kept | The last 500 |
| PRISM per data folder | One. A second one says so, and waits or ends |

## Decisions

Why things are the way they are is written down in [`adr/`](adr).
