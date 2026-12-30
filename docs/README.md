# Documentation

## Using PRISM

| Document | Read it when |
| --- | --- |
| [Operations](OPERATIONS.md) | you install PRISM, back it up, move it, or something does not work |
| [Changes](CHANGES.md) | you want to know what happens before, while and after a switch is changed |
| [Searching](SEARCH.md) | you look for ports or devices, or choose what a change or a schedule applies to |
| [Policy packs](POLICY-PACKS.md) | you want rules of your own |
| [Command line](COMMAND-LINE.md) | you check configurations in a pipeline, approve changes, or use PRISM in a browser |

## Trusting PRISM

| Document | Answers |
| --- | --- |
| [Validation](VALIDATION.md) | What was tested, how fast it is, what nobody has tried yet, and how to begin on real switches |
| [Security model](SECURITY-MODEL.md) | What PRISM protects, against whom, and where that ends |
| [Cryptography](CRYPTOGRAPHY.md) | Which algorithms are used where, and what quantum computers mean for them |
| [Standards](STANDARDS-COMPLIANCE.md) | How far PRISM fulfills its engineering standards, and which exceptions are open |

## Working on PRISM

| Document | Contains |
| --- | --- |
| [Development](DEVELOPMENT.md) | Building, testing, adding things |
| [Architecture](ARCHITECTURE.md) | The parts, how they talk to each other, and their limits |
| [Engineering standards](ENGINEERING_STANDARDS.md) | The rules for every change to PRISM |
| [Workbook](workbook) | What was done when, what was found, and what is left |

### Decisions

| | |
| --- | --- |
| [0001](adr/ADR-0001-safe-network-change-lifecycle.md) | Safe network change lifecycle |
| [0002](adr/ADR-0002-local-governance-store-and-attestations.md) | Local governance store and authenticated attestations. Superseded by 0006 |
| [0003](adr/ADR-0003-second-version-beside-the-first.md) | A second version, built beside the first |
| [0004](adr/ADR-0004-typed-commands-are-read.md) | Typed commands are read before they are planned |
| [0005](adr/ADR-0005-a-network-to-test-against.md) | A simulated network that is reached for real |
| [0006](adr/ADR-0006-vault-approvals-and-audit.md) | One vault, signed approvals and a signed log |
| [0007](adr/ADR-0007-one-registry-for-every-host.md) | One registry of methods for every host |
| [0008](adr/ADR-0008-policies-are-data.md) | Policies are data |
| [0009](adr/ADR-0009-backups-open-with-a-passphrase.md) | A backup is one encrypted file that opens with a passphrase |
| [0010](adr/ADR-0010-switches-are-reached-over-ssh.md) | Switches are reached over SSH, controllers over their API |
| [0011](adr/ADR-0011-configurations-are-compared-by-meaning.md) | Configurations are compared by what they mean |
