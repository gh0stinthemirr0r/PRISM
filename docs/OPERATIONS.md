# Operations

Installing, the data folder, backups, logs, and what to do when something does not work.

## Installing

| File | For |
| --- | --- |
| `PRISM_2.0.2_x64-setup.exe` | One person. Needs no administrator |
| `PRISM_2.0.2_x64_en-US.msi` | Distribution to many computers, for example with Intune |

Both are on the page of the [latest release](https://github.com/gh0stinthemirr0r/PRISM/releases/latest). They are not
signed yet, so Windows asks before it runs them. If *Smart App Control* is on, it refuses, and knows no exception for a
single program. PRISM uses the WebView2 that is part of Windows 11; the installer adds it where it is missing.

Two more files come with them. `SHA256SUMS.txt` tells whether an installer is complete and unchanged, as long as you
got the sum another way than the installer: `Get-FileHash PRISM_2.0.2_x64-setup.exe`. `prism.cdx.json` lists every
component PRISM is made of, in the format CycloneDX, for tools that look for known vulnerabilities. The licenses of
these components are in `THIRD-PARTY-NOTICES.txt` in the folder of the app.

To update, close PRISM and run the setup of the new version. It replaces the old one, and the data stays.

The command line program is installed too, as `bin\prism.exe` in the folder of the app. People who only approve
changes need nothing but that one file.

PRISM 2 is a program of its own. It does not read the data of version 1, and both can be installed side by side.

## Where the data is

| System | Folder |
| --- | --- |
| Windows | `%LOCALAPPDATA%\com.prism.desktop\data` |
| macOS | `~/Library/Application Support/com.prism.desktop/data` |
| Linux | `~/.local/share/com.prism.desktop/data` |

`PRISM_DATA_DIR` chooses another one. Use a local disk: SQLite and network drives do not go together.

| File | What it is |
| --- | --- |
| `prism.db`, `-wal`, `-shm` | All data. Never copy only one of them while PRISM runs |
| `prism.lock` | Says that a PRISM uses this folder |
| `prism.v1.backup.db` | A copy made before an update changed the form of the data |
| `prism-before-….db` | What was there before a restore |
| `logs/` | The log of the desktop app, two weeks |
| `web/` | Files of the web view. Nothing in it is needed |

The key that opens the data is not in the folder. It is in the credential store of the operating system, as
`PRISM` / `vault-…`.

## Backups

*Settings → This computer → Back up* writes one encrypted file with everything. It opens with a passphrase of its own
and with nothing else, so it can be kept anywhere. It is also the way to move PRISM to another computer.

Without a window, for example every night:

```powershell
$env:PRISM_BACKUP_PASSPHRASE = "…"
prism backup D:\backups\prism.prism-backup --replace
```

PRISM may be running. If it has a passphrase of its own, the task needs that too, in `PRISM_PASSPHRASE`.

| | |
| --- | --- |
| What is in it | Everything in `prism.db`, as of one moment |
| What is not | The permission to change real switches, and the logs |
| How it is checked | PRISM reads the whole file back before it says that it is saved |
| Space | Up to twice the size of `prism.db` for a moment |

### Restoring

*Settings → This computer → Restore*, or the same link on the first page of a new PRISM. On the command line, with
PRISM closed:

```powershell
prism restore D:\backups\prism.prism-backup
```

A backup that is damaged, incomplete or edited is refused before anything is touched. What was there before is moved
aside as `prism-before-….db`. Delete that file when you no longer need it. If PRISM asked for a passphrase when the
backup was made, it now asks for the passphrase of the backup.

Try a restore once in a while. This does it without touching your data, and opens the result in a browser:

```powershell
prism restore D:\backups\prism.prism-backup --data D:\try
prism serve --data D:\try
```

Afterwards delete the folder.

## Logs

The desktop app writes to `logs/prism.<date>.log`. `prism` writes to standard error. `PRISM_LOG` sets how much:
`warn`, `info`, `debug`, or for one part `prism_engine=debug`.

If something goes wrong that never should, PRISM shows a *reference*. The same reference is in the log, with the
details. Logs contain names and addresses of switches, but no passwords and no configurations.

What people do is in the audit log, not here: *Audit*.

## When something does not work

| What you see | What it means and what to do |
| --- | --- |
| PRISM is open elsewhere | Another PRISM uses the same data, perhaps `prism serve` in a terminal. Close it there |
| The key to your data is missing | The folder came from another computer or account. Restore a backup, or start over |
| This data was written by a newer version | Install the latest version. An older one never touches newer data |
| This device's identity has changed | The switch was replaced or has a new key, or somebody is in between. Compare the fingerprint on the console, then accept it on the device page |
| Catalyst Center's certificate is not trusted, or the trust in it has ended | It has a new certificate, or somebody is in between, or a year has passed since a person last compared it. *Sources → Look at the certificate* shows it. Compare it with the one Catalyst Center shows |
| This device only offers SSH algorithms that PRISM is set to refuse | An old switch. Allow outdated algorithms for this device, and plan an update |
| The running configuration could not be read | The account may not read it. It needs privilege 15 or a role that allows `show running-config` |
| A port that should be offered for reclaiming is not | The port says why. Often PRISM has not known it long enough: idle time counts from the first time it was read |
| Not tried, because 3 switches rejected this login | The password is probably wrong. PRISM stopped before the account is locked. Correct the credential, then read again. Schedules leave it alone until then |
| The device asks "…", and PRISM does not answer that | A command wants a confirmation. Nothing after it was sent. Use the terminal, or another command |
| A change was put back although it worked | The switch shows a line in a way that PRISM does not know. The outcome names it. Report it with the version of the software |
| A schedule did not run | PRISM has to be open and unlocked. *Catch up* runs it at the next start |
| Reading is slow | Raise *Switches read at once* in the settings. Slow switches usually wait for their own CPU |

## What the account on the switches needs

To read: privilege 15, or a role that may run `show` commands including `show running-config`. To change: also
`configure terminal` and what the change contains, `write memory`, and an enable secret if the account does not start
in privileged mode.

Reading takes one VTY line of the switch, and none stays in use afterwards. A change takes two: it is verified over a
second session while the first is still open. Every open terminal takes one more. Many Cisco switches allow a single
channel in each SSH connection, so PRISM never shares one.

## Performance

Measure it on your computer with `prism bench`. The numbers from development are in [VALIDATION.md](VALIDATION.md).

## Removing PRISM

Uninstalling leaves the data. To remove that too, delete `com.prism.desktop` in `%LOCALAPPDATA%` and in `%APPDATA%`,
and the entries `vault-….PRISM` in the Windows Credential Manager.
