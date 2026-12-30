# The command line

`prism` does without a window what makes sense without one. It uses the same engine and the same rules as the app.

| Command | Purpose |
| --- | --- |
| [`prism check`](#check-configurations-in-a-pipeline) | Check configuration files against policy |
| [`prism diff`](#compare-two-configurations) | Compare two configurations by section |
| [`prism key`, `prism approve`](#approve-on-another-computer) | Approve a plan with a key of your own |
| [`prism verify`](#check-evidence) | Check an evidence file |
| [`prism backup`, `prism restore`](#back-up-and-restore) | Everything in one encrypted file, and back |
| [`prism serve`](#prism-in-a-browser) | PRISM in a browser on this computer |
| [`prism lab`](#the-simulated-network) | The simulated network on its own |
| [`prism bench`](#measure) | Measure how fast PRISM is here |

`PRISM_LOG=info` (or `debug`) shows what happens in between. It goes to standard error.

## Check configurations in a pipeline

```powershell
prism check configs
prism check configs --policy site-standards.json --fail-on medium
prism check configs --format sarif > prism.sarif
```

Folders are searched for `.cfg`, `.conf`, `.config`, `.txt`, `.ios` and `.nxos` files. Secrets are masked in every
format. `sarif` is what GitHub and others read as code scanning results.

| Exit code | Meaning |
| --- | --- |
| 0 | Nothing at or above `--fail-on` (default `high`) |
| 1 | Something is |
| 2 | The files or the policy could not be read |

## Compare two configurations

```powershell
prism diff before.cfg after.cfg
prism diff before.cfg after.cfg --commands
```

The comparison knows sections and ignores order where the switch does. `--commands` prints what turns the first into
the second. As with `diff`, the exit code is 0 if they are the same, 1 if they differ, and 2 if they could not be
read.

## Approve on another computer

The approver makes a key once, protected with a passphrase, and gives its *public* part to whoever runs PRISM. It is
entered under *Settings → Approvers*.

```powershell
prism key my-key.json
```

For each change they get the plan as a file, look at it, and sign:

```powershell
prism approve prism-plan-12-evidence.json --key my-key.json --hours 8
```

This shows every command and prints a code that is pasted into PRISM. The code is only valid for this plan, as it
is, and only until it expires.

## Check evidence

```powershell
prism verify prism-plan-12-evidence.json
```

Checks the hash of the plan, the signature of the approval and the signatures of the log entries. Needs no database,
no network and no secret. The exit code is 0 only if everything is right, and 2 if the file is not evidence at all.

## Back up and restore

```powershell
$env:PRISM_BACKUP_PASSPHRASE = "…"
prism backup D:\backups\prism.prism-backup --replace
prism restore D:\backups\prism.prism-backup
```

Without the variable, `prism` asks. A backup can be made while PRISM runs. If PRISM has a passphrase of its own, that
one is asked for too, or read from `PRISM_PASSPHRASE`. An existing file is only overwritten with `--replace`. For a
restore PRISM has to be closed. `--data` names another data folder. More in [Operations](OPERATIONS.md#backups).

## PRISM in a browser

```powershell
prism serve
```

Prints an address with a token. Only this computer can reach it, and only pages that know the token get answers.
It uses the same data as the desktop app, so one of them can run at a time. `--throwaway --lab` starts with an empty
folder and the simulated network, and keeps nothing.

The token is new each time. `PRISM_TOKEN`, with at least 8 characters, sets one that stays. If you built PRISM
yourself, name the folder of the interface: `--ui ui/build`.

To use a PRISM on another computer, such as a jump server, forward the port and open the printed address:

```powershell
ssh -L 7420:127.0.0.1:7420 jump-server
```

## The simulated network

```powershell
prism lab --extra 100
```

Starts 24 simulated switches and a Catalyst Center, and more if asked, and prints their addresses and logins. Any
SSH client can connect to them.

## Measure

```powershell
prism bench --devices 500
```

Reads, analyzes and searches a simulated network of that size and prints how long each part took.
