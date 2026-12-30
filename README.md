# PRISM

[![Checks](https://github.com/gh0stinthemirr0r/PRISM/actions/workflows/quality.yml/badge.svg?branch=main)](https://github.com/gh0stinthemirr0r/PRISM/actions/workflows/quality.yml)
[![Release](https://img.shields.io/github/v/release/gh0stinthemirr0r/PRISM)](https://github.com/gh0stinthemirr0r/PRISM/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)

PRISM looks after Cisco switches from your own computer. It reads them, says what is wrong with them and why, finds
ports that nobody uses, and carries out changes that are planned, rehearsed, approved and verified, with a way back.

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/images/overview-light.png">
  <img alt="The overview: every port of every switch as a small square, colored by status, beside a list of what needs attention" src="docs/images/overview.png">
</picture>

There is no server, no account and no telemetry. PRISM talks to your switches and, if you have one, to your Catalyst
Center, and to nothing else.

> [!IMPORTANT]
> **PRISM has not been tried on real Cisco hardware yet.** All tests run against a simulated network. Changing real
> switches is off until you turn it on. Please read
> [Before you use it on real switches](#before-you-use-it-on-real-switches) first.

## Install

PRISM runs on Windows 11 with a 64-bit Intel or AMD processor. Download one of these files from the
[latest release](https://github.com/gh0stinthemirr0r/PRISM/releases/latest):

| File | For |
| --- | --- |
| `PRISM_2.0.2_x64-setup.exe` | One person. Needs no administrator |
| `PRISM_2.0.2_x64_en-US.msi` | Distribution to many computers, for example with Intune |

The installers are not signed, so Windows warns before it runs them, and refuses if *Smart App Control* is on. First
make sure that you have the file from the release. This has to print the same sum as `SHA256SUMS.txt` there:

```powershell
Get-FileHash PRISM_2.0.2_x64-setup.exe
```

To update later, close PRISM and run the new setup. Your data stays.

The first page of PRISM offers three ways to begin:

- **Try it on a simulated network.** PRISM brings 24 Catalyst and Nexus switches and a Catalyst Center along. They
  answer over real SSH and HTTPS, so you can try everything, break things and undo them.
- **Connect Catalyst Center.** It takes over the inventory and keeps it up to date.
- **Add switches yourself.** Type an address, or paste a list or a CSV file.

Where the data is, how to back it up, and what to do when something does not work is in
[Operations](docs/OPERATIONS.md).

## What it does

| What | How |
| --- | --- |
| **See everything** | All ports on one wall, colored by status, problems, idle time, 802.1X, power, speed, load or VLAN. A map from CDP and LLDP. How full each site is, and when it will be 90% full |
| **Find anything** | One search for ports and devices: `site:HQ idle>90 reclaim:ready`, a MAC address, a neighbor, a description. The same search feeds changes, schedules and reports ([Searching](docs/SEARCH.md)) |
| **Take back ports** | Edge ports that nobody has used for months, with the evidence for each. A port that PRISM knows too little about is never offered |
| **Check policy** | 50 rules in five packs: 802.1X, exposure, hardening, access layer, time and logging. Rules are data, so you can add your own. Exceptions need a reason and an end date ([Policy packs](docs/POLICY-PACKS.md)) |
| **Keep configurations** | Every version, encrypted. Compared by section, searched across all switches, restored in whole or in part |
| **Change switches** | Taking back ports, fixing rules, restoring, port settings or your own commands, always along the same path ([Changes](docs/CHANGES.md)) |
| **Work by hand** | SSH and serial terminals in tabs, with your own commands at hand, a warning before you paste something dangerous, and encrypted recordings if you want them |
| **Let it run** | Scheduled reading, synchronizing and reports, as Excel, CSV, JSON, HTML or text |
| **Prove it** | A signed audit log, and evidence files that anybody can check with one command |
| **Use it in a pipeline** | `prism check` finds policy violations in configuration files and speaks SARIF ([Command line](docs/COMMAND-LINE.md)) |

## What it looks like

These pictures show the simulated network. PRISM also has a light theme.

<table>
  <tr>
    <td width="50%" valign="top">
      <img alt="Ports: a search and the 195 ports it finds, with status, role, VLAN, idle time and 802.1X" src="docs/images/ports.png">
      <strong>Ports.</strong> One search finds every port at a site that nobody has used for 90 days.
    </td>
    <td width="50%" valign="top">
      <img alt="Topology: switches as boxes, grouped by site, with the links between them" src="docs/images/topology.png">
      <strong>Topology.</strong> Drawn from what the switches say about their neighbors. It also shows where one link is
      all there is.
    </td>
  </tr>
  <tr>
    <td valign="top">
      <img alt="Reclaim: unused ports by site, how long they have been idle, and why the others are left alone" src="docs/images/reclaim.png">
      <strong>Reclaim.</strong> What can be taken back, what a person should look at, and why the rest is left alone.
    </td>
    <td valign="top">
      <img alt="Capacity: how full each site is, how fast that grows, and when it will be 90 percent full" src="docs/images/capacity.png">
      <strong>Capacity.</strong> How full each site is, how fast that grows, and when it will be 90% full.
    </td>
  </tr>
  <tr>
    <td valign="top">
      <img alt="Compliance: failing rules, worst first, with the reason, the fix and the switches that fail for one of them" src="docs/images/compliance.png">
      <strong>Compliance.</strong> What fails, why it matters, where, and how PRISM would fix it.
    </td>
    <td valign="top">
      <img alt="One switch: what changed in its configuration since the version before. The web server was turned on and an SNMP community was added" src="docs/images/configuration.png">
      <strong>Configurations.</strong> Somebody has turned on the web server and added an SNMP community. Secrets stay hidden.
    </td>
  </tr>
  <tr>
    <td valign="top">
      <img alt="Terminal: a list of switches beside an SSH session, with interfaces and problems in color" src="docs/images/terminal.png">
      <strong>Terminal.</strong> SSH without looking for the address or typing the password.
    </td>
    <td valign="top">
      <img alt="Audit: who did what and when, newest first" src="docs/images/audit.png">
      <strong>Audit.</strong> Who did what. Every entry is signed and tied to the one before it.
    </td>
  </tr>
</table>

## How a change happens

![A plan: its steps from planned to verified, the switches it changes one after the other, and the exact difference on each](docs/images/change.png)

1. **Plan.** Exact commands for every switch, the way back, the risk and its reasons. Nothing is sent.
2. **Rehearse.** The commands and the way back run on simulated copies of your switches.
3. **Approve.** Somebody else signs exactly this plan. They can do that on another computer.
4. **Carry out.** One switch first, then a few, then the rest. Before each one PRISM checks that nothing has changed
   since.
5. **Verify.** PRISM signs in again and reads the result. If it is not what the plan promised, the switch is put back
   and the others are left alone.

PRISM refuses what cannot be undone, and what would lock it out. The details are in [Changes](docs/CHANGES.md).

## On the command line

The installers also bring `prism.exe`, in the folder `bin` of the app. It uses the same engine and the same rules.

```powershell
prism check configs --fail-on medium         # find policy violations in configuration files
prism diff before.cfg after.cfg --commands   # what turns one configuration into the other
prism approve plan.json --key my-key.json    # sign a plan on another computer
prism verify plan.json                       # check the evidence of a change
prism backup D:\backups\prism.prism-backup   # everything in one encrypted file
```

[Command line](docs/COMMAND-LINE.md) explains all of them, with their exit codes.

## Security

- **Encrypted at rest.** Passwords, configurations, plans and recordings. The key is wrapped by the credential store of
  Windows, and by a passphrase if you set one.
- **Nobody is trusted blindly.** Certificates are checked, and host keys are remembered. If one changes, PRISM stops
  until a person has compared it.
- **Two people for real switches.** The author of a plan cannot approve it, and an approval counts for one plan only.
  To be sure that they are two, the approver signs on a computer of their own.
- **Secrets stay hidden** wherever a configuration is shown, compared, searched, reported or exported.
- **Modern encryption first.** SSH and TLS offer hybrids with ML-KEM before anything else. Every session shows what the
  other side agreed to.

The [security model](docs/SECURITY-MODEL.md) says what PRISM protects, against whom, and where that ends. Please report
problems [privately](SECURITY.md).

## Before you use it on real switches

- **Nobody has tried PRISM on real Cisco hardware yet.** What was checked, what was not, and how to begin carefully is
  in [Validation](docs/VALIDATION.md#beginning-on-real-switches).
- **Changing real switches is switched off** until you switch it on. Then it lasts at most three days. To read them,
  PRISM only uses `show` commands, besides setting up its own session.
- **It knows IOS, IOS XE and NX-OS switches**, over SSH. What the account on them needs is in
  [Operations](docs/OPERATIONS.md#what-the-account-on-the-switches-needs).
- **Schedules run only while PRISM is open.** There is no service in the background.
- **PRISM does not update itself.** Look at the releases from time to time.
- **It was only tried on Windows 11.** The code is meant to run on macOS and Linux too, but nobody has built it there.

## How it is built

```text
                ┌─► apps/desktop ─┐                          ┌─► your switches,
 ui ────────────┤   in a window   ├─► prism-engine ──────────┤   Catalyst Center
 the interface  └─► prism-cli ────┘   storage, vault, jobs,  └─► prism-lab,
                    in a browser      changes, audit log         the simulated network
                                              │
                                              ▼
                                      prism-core
                                      parsing, policies, plans, search
```

The engine talks to the simulated network exactly as it talks to yours: over SSH and HTTPS.

| Folder | What is in it |
| --- | --- |
| [`crates/`](crates) | The core, the engine, the simulated network and the command line, in Rust |
| [`ui/`](ui) | The interface, in Svelte |
| [`apps/desktop/`](apps/desktop) | The desktop app, with Tauri |
| [`e2e/`](e2e) | Tests in a browser |
| [`tools/`](tools) | Planted faults, which test the tests |
| [`docs/`](docs) | Documentation, decisions and the workbook |

Two rules hold everywhere. *Unknown is not the same as no*: what a switch did not say stays unknown, and is never taken
as proof. *Nothing is claimed that does not work*: a page only shows what the engine can do.

279 Rust tests, 49 tests of the interface and 75 tests in a browser check that. For each of 83 safety rules, a test
notices when it is switched off. On a fast laptop, PRISM reads 500 simulated switches with 45,876 ports in 7 seconds.
[Validation](docs/VALIDATION.md) has the details, and what nobody has tried.

## Build it yourself

You need Rust, Node.js 22.17 or later, and the C++ build tools of Visual Studio. You do not need a switch.

```powershell
npm install
npm run build
npm run serve
```

This starts PRISM with the simulated network. Open the address that it prints. Nothing is kept when you stop it.
`npm run desktop` starts the desktop app, and `npm run bundle` makes the installers.
[Development](docs/DEVELOPMENT.md) has the rest.

## Documentation

| If you want to | Read |
| --- | --- |
| install PRISM, back it up, or solve a problem | [Operations](docs/OPERATIONS.md) |
| know what happens before, while and after a switch is changed | [Changes](docs/CHANGES.md) |
| look for ports or devices, or choose them for a change | [Searching](docs/SEARCH.md) |
| write rules of your own | [Policy packs](docs/POLICY-PACKS.md) |
| check configurations in a pipeline, or approve changes elsewhere | [Command line](docs/COMMAND-LINE.md) |
| know what was tested, and begin on real switches | [Validation](docs/VALIDATION.md) |
| know what is protected and how | [Security model](docs/SECURITY-MODEL.md), [Cryptography](docs/CRYPTOGRAPHY.md) |
| work on PRISM | [Development](docs/DEVELOPMENT.md), [Architecture](docs/ARCHITECTURE.md), [Contributing](CONTRIBUTING.md) |

[docs/README.md](docs/README.md) lists everything, also the decisions behind the design.

## License

[MIT](LICENSE). The licenses of the components that PRISM contains are installed with it, in
`THIRD-PARTY-NOTICES.txt`.

PRISM is not made, supported or endorsed by Cisco. Cisco, Catalyst, IOS and Nexus are trademarks of Cisco Systems, Inc.
or its affiliates.
