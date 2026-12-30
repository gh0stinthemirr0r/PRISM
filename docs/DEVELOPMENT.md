# Development

## What you need

- Rust, in the version that [`rust-toolchain.toml`](../rust-toolchain.toml) names. `rustup` installs it by itself.
- Node.js 22.17 or later.
- For the desktop app on Windows: the C++ build tools of Visual Studio and WebView2, which Windows 11 has. On Linux
  and macOS, see the [Tauri prerequisites](https://tauri.app/start/prerequisites/).

```powershell
npm install
```

You do not need a switch. The simulated network speaks real SSH and HTTPS.

## Working on it

| Command | What it does |
| --- | --- |
| `npm run serve` | The engine with the simulated network, at the address it prints. Needs `npm run build` first. Keeps nothing |
| `npm run dev` | The interface with live reload, on port 7421. It talks to an engine on port 7420 |
| `npm run desktop` | The desktop app with live reload |
| `npm run build` | The finished interface, in `ui/build` |
| `npm run bundle` | The installers, their checksums and the list of components, in `target/release/bundle` |

For the interface, the quickest way is two terminals:

```powershell
$env:PRISM_TOKEN = "prism-dev"; cargo run -p prism-cli -- serve --lab --throwaway
```

```powershell
npm run dev
```

Then open `http://localhost:7421`. The development server adds the token.

## Before you hand something over

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -q -p prism-cli -- types ui/src/lib/api/types.ts --check
npm run check
npm run lint
npm run test
npm run build
npm run e2e
cargo deny --workspace check
```

The last one checks licenses, known vulnerabilities and where components come from. It needs
[cargo-deny](https://embarkstudios.github.io/cargo-deny/).

The desktop app is part of the workspace, but not of a plain `cargo build` or `cargo test`, because it contains the
finished interface. `--workspace` includes it and needs `npm run build` first.

[CI](../.github/workflows/quality.yml) runs all of this for every pull request.

## Tests

| Where | What | How |
| --- | --- | --- |
| `crates/prism-core` | Parsing, policies, plans, search | Unit tests, and properties over generated configurations, for example: from any configuration to any other, the commands that PRISM writes arrive there |
| `crates/prism-lab` | The simulated switches | Unit tests, and the same properties on a switch that executes commands one by one |
| `crates/prism-engine/tests` | Everything that talks, stores or decides | The real engine against the simulated network |
| `crates/prism-cli/tests` | Exit codes, output, no secrets | The built program |
| `ui/src/**/*.test.ts` | Logic of the interface | Vitest |
| `e2e/tests` | What people do, and every page in both themes: accessible, with nothing cut off | Playwright with Edge, against `prism serve`. `PRISM_BROWSER=chrome` uses Chrome |

What the tests cannot show is in [VALIDATION.md](VALIDATION.md).

**Planted faults** test the tests. This switches off one safety rule after the other, on a copy of the code, and looks
whether a test notices:

```powershell
npm run faults
npm run faults -- approval backup
```

The second line tries only the faults with one of these words in their name. All of them take a few minutes.
[`tools/faults.txt`](../tools/faults.txt) lists them, and says what goes wrong without each rule. Run it after you have
changed how PRISM plans, approves, carries out or protects something, because CI does not. If you add a rule that
protects somebody, add its fault. If one no longer fits the code, the tool says so: correct its lines.

The simulated switches can misbehave on purpose. Each has a fault or none: refuses the login, needs an enable
password, may not read its configuration, ignores some commands without saying so, or only knows old SSH. If you add
something that talks to a switch, add the way it can go wrong.

They execute a line with the same code that plans it, and take from it which lines are defaults. So they cannot find a
mistake in what PRISM believes about a line. How they *spell* a line is written separately, in
[`show.rs`](../crates/prism-lab/src/show.rs). Keep it that way.

## Adding something

**A method of the engine.** Write the function, add one line to the registry in
[`rpc.rs`](../crates/prism-engine/src/rpc.rs), and run `npm run types`. Use `open` only for what a locked PRISM may
answer.

**A policy rule.** Add it to a pack in [`crates/prism-core/policies`](../crates/prism-core/policies). Name why it
matters. Add a passing and a failing configuration to the tests.

**A command that PRISM understands.** Typed commands are read by [`script.rs`](../crates/prism-core/src/script.rs).
What it does not know, it refuses. Add the way back together with the command, never later.

**A line that a switch shows differently.** The tables in
[`config/meaning.rs`](../crates/prism-core/src/config/meaning.rs) say which words name a setting, how it is taken
away and what is a default. Add a test with a similar line that means something else.

**A table or a column.** Add a new file to [`schema/`](../crates/prism-engine/src/schema) and to the list in
[`store.rs`](../crates/prism-engine/src/store.rs). Never edit one that was released.

**A decision that is hard to reverse.** Write it down in [`docs/adr`](adr), with what you decided against.

## Releasing

1. Raise the version in `Cargo.toml` and in the four `package.json` files. `cargo check --workspace` and `npm install`
   carry it into the lock files. The [README](../README.md) and [OPERATIONS.md](OPERATIONS.md) name the installers with
   it.
2. Run [everything above](#before-you-hand-something-over) and the planted faults. Write into
   [VALIDATION.md](VALIDATION.md) what was checked.
3. `npm run bundle`. Install the last release, then the new setup over it. Start PRISM, look at its version, and
   uninstall it.
4. Push, and wait for the checks on GitHub.
5. Create the release, with a tag like `v2.0.0`. Add the installers, `SHA256SUMS.txt` and `prism.cdx.json` from
   `target/release/bundle`. Say what is new, what does not work, and whether the installers are signed.

## Style

- Names say what something is. Comments say why, not what.
- Errors tell people what happened and what to do next. No blame, no jargon, no exclamation marks.
- One word for one thing, everywhere: PRISM *reads* switches, *takes back* ports, *carries out* a change.
- American spelling.
- Color means a state or a value. It never stands alone: there is always a word or a shape with it.
- Interface text shows nothing that does not work.
