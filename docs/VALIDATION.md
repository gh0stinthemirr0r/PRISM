# Validation

What was checked, how fast PRISM is, what nobody has tried yet, and how to begin on real switches.

**The most important sentence first:** PRISM has never talked to a real Cisco switch or a real Catalyst Center. All of
this was done against simulated ones, on one computer with Windows 11. The [pipeline](../.github/workflows/quality.yml)
repeats it on a clean computer of GitHub, except for the planted faults and what was done by hand.

## What was checked

On 2026-12-29, with version 2.0.1:

| What | Result |
| --- | --- |
| Rust tests: core, simulated network, engine, command line, desktop app | 279 passed |
| Unit tests of the interface | 49 passed |
| Browser tests: what people do, and every page in both themes and two widths | 75 passed |
| Faults planted in the safety rules | 83 of 83 noticed |
| Clippy, `rustfmt`, `svelte-check`, ESLint, Prettier | No warning |
| Licenses and known vulnerabilities, `cargo deny` and `npm audit` | None found |

- **Planted faults.** One rule at a time was switched off on purpose, for example "an approval expires" or "the first
  failure stops the rest". If no test had failed, the test would have been missing. This says more than a number for
  coverage. [`tools/faults.txt`](../tools/faults.txt) lists them.
- **Generated configurations.** From any configuration to any other, the commands that PRISM writes arrive there, and
  the way back leads back. This was tried with 4,000 random cases for each such rule.
- **Browser tests** fail on every error in the console, on what an accessibility check ([axe](https://github.com/dequelabs/axe-core))
  finds, and on anything that is cut off or covers something else.
- **By hand, in the desktop app:** reading switches, a terminal, both themes, saving an export and a backup through the
  dialogs of Windows, restoring one, first with a wrong passphrase, progress and the call for attention in the taskbar,
  and closing the window with a terminal open and in the middle of a simulated change.

[DEVELOPMENT.md](DEVELOPMENT.md#before-you-hand-something-over) has the commands to repeat this, also the one for the
[planted faults](DEVELOPMENT.md#tests).

## How fast it is

Measured with `prism bench --devices 500`, three times, on an Intel Core i9-14900HX with 64 GB, while other programs
used most of the processor. The numbers are the middle values of each run, from the best run to the worst.

| What | Time |
| --- | --- |
| Read 500 switches with 45,876 ports over SSH, 64 at once | 6.5 to 6.9 s |
| Work out everything again, for example after a policy was changed | 0.87 to 0.98 s |
| Search the text of every configuration | 0.43 to 0.45 s |
| Overview | 30 to 32 ms |
| All ports, sorted by idle time | 43 to 50 ms |
| All ports, with a search | 10 to 12 ms |
| Find a MAC address | 38 to 40 ms |
| Choose the ports for a change | 2.4 ms |

Twice the size takes 2 to 2.5 times as long. With 1,000 switches and 92,755 ports, measured twice, reading took 14 s,
working everything out again 2.1 to 2.5 s, the overview about 80 ms, the sorted ports about 0.1 s, and a search in them
25 ms.

Reading says how much PRISM can take in, not how long your network will need. The simulated switches answer at once
and are on the same computer. A real one often thinks for seconds, mostly about `show running-config`.

## What PRISM believes without having seen it

If something does not work on a real switch, it is probably one of these.

| What | Where it comes from |
| --- | --- |
| Which lines a switch leaves out because they are defaults, how it spells the others, and what `no` takes along | Knowledge of IOS, IOS XE and NX-OS, written down in [`meaning.rs`](../crates/prism-core/src/config/meaning.rs) |
| The form of the answers to `show` commands | The same. The simulator imitates IOS 15.2, IOS XE 16.12 and 17.9, and NX-OS 9.3 |
| VLANs are not in the configuration of a VTP server or client | [Cisco](https://www.cisco.com/c/en/us/support/docs/switches/catalyst-2940-series-switches/109304-manage-vlandat.html) |
| Many switches allow one channel in each SSH connection | Reports from users of [libssh](https://archive.libssh.org/libssh/2021-11/0000002.html) and in the [Cisco community](https://community.cisco.com/t5/switching/ssh-multiplexing-on-ios-xe/td-p/2741513) |
| Switches turn down a key exchange with groups above 4096 bits | Patches for OpenSSH in [Fedora](https://src.fedoraproject.org/rpms/openssh/blob/f25/f/openssh-6.6.1p1-cisco-dh-keys.patch) and [OpenSSH itself](https://fuchsia.googlesource.com/third_party/openssh-portable/+/upstream/master/compat.c) |
| Long names are shortened in the prompt | [Cisco community](https://community.cisco.com/t5/other-network-architecture-subjects/maximum-length-hostname/m-p/529330/highlight/true). The exact lengths are from memory |
| `no username` asks for a confirmation | [Cisco community](https://community.cisco.com/t5/switching/remove-router-username-config/m-p/2859461), since IOS 15.2 |
| The answers of Catalyst Center, its pages of 500 and its limits | Its public description of the interface |

PRISM is built so that a wrong belief does little harm. What it cannot read stays *unknown* and is never taken for
"no". A change is compared with what the switch shows afterwards, and put back if there is a difference it cannot
explain. So the likely mistake is a change that is put back although it worked.

## What nobody has tried

- Real switches, a real Catalyst Center, and their speed and their moods.
- More than 24 simulated switches for longer than a few hours, or real schedules over weeks.
- macOS and Linux.
- Installing with the `.msi`. It was only unpacked, and the programs in it started. The setup installs PRISM, brings
  version 2.0.0 up to date and uninstalls it, but nobody has tried it on another computer than the one that built it.
- A screen reader. The automatic checks and the keyboard were tried.
- A review by another person.

The [exceptions](STANDARDS-COMPLIANCE.md#exceptions) say what follows from this, and when each of them ends.

## Beginning on real switches

1. **Only read, and only a few.** Take three to five switches that differ: an old IOS, an IOS XE, a Nexus. Changing real
   switches is off anyway. [OPERATIONS.md](OPERATIONS.md#what-the-account-on-the-switches-needs) says what the account
   needs.
2. **Compare.** Open each switch in PRISM and on the console. Do the ports, their states, VLANs, neighbors and the
   version agree? Is something *unknown* that the switch does show? Then PRISM does not understand that answer yet.
   Please report it with the version of the software and the text of the answer, without secrets.
3. **Let it read every night.** PRISM knows how long a port has been idle only from the first time it has read it,
   unless the switch says so itself. After *A port counts as unused after* in the settings, 90 days at first, the
   list for taking back means something. Look at it with somebody who knows the buildings.
4. **Change one port on a switch that does not matter.** Keep the console open. Rehearse, have it approved, carry it
   out, and read the outcome. Look at the port on the console. Then undo it and look again.
5. **Do the same with every platform and main version you have**, and with each kind of change you want to use:
   taking back, settings, fixes for policies, typed commands.
6. **Then a few ports in a maintenance window**, and only then more. One switch goes first, a tenth follows, then the
   rest. Leave it that way.

Write down what you found, at least the platform, the version and the kind of change, and add it here. That closes
[EX-004](STANDARDS-COMPLIANCE.md#ex-004-prism-has-never-talked-to-a-real-switch-or-controller).
