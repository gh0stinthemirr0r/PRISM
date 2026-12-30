# Security

## Reporting a problem

Please report it privately with
[GitHub's form](https://github.com/gh0stinthemirr0r/PRISM/security/advisories/new) and not in a public issue.

Say what you found, how to reproduce it, and what somebody could do with it. Do not include real configurations or
passwords: the simulated network (`prism lab`) is enough for almost everything.

## What counts

Above all:

- a way to change a switch without a plan, an approval or a check
- a change that PRISM reports as verified although it is not
- passwords, keys or communities in logs, exports, reports or on the screen
- encrypted data that can be read without its key
- an edited audit log, evidence file, approval or backup that PRISM accepts
- anything that a switch, a controller, a file or a web page can make PRISM do

How PRISM protects itself, and where that ends, is written down in
[docs/SECURITY-MODEL.md](docs/SECURITY-MODEL.md).

## Versions

Only the latest version gets fixes. Version 1 gets none. It does not check certificates or host keys and should not be
used any more.
