# ADR-0011: Configurations are compared by what they mean

**Date:** 2026-12-29
**Status:** Accepted

## Context

A change is verified by reading the configuration back and comparing it with what the plan promised. But a switch
does not keep what was typed. It leaves out defaults such as `speed auto`, writes lists and numbers in its own way,
joins several commands into one line, has two names for one setting, and lets one command take others along. With
VTP in server or client mode, IOS does not show the VLANs in the running configuration at all
([Cisco](https://www.cisco.com/c/en/us/support/docs/switches/catalyst-2940-series-switches/109304-manage-vlandat.html)).

Compared as text, a change that worked would look failed and be put back. Worse, a way back made from text can
remove what should stay: `no switchport trunk allowed vlan 10,20` is not the opposite of adding VLAN 20.

The simulated network could not show any of this. It applied and displayed lines with the same code that plans them.

## Decision

- **One place knows what a line means:** [`config/meaning.rs`](../../crates/prism-core/src/config/meaning.rs). It
  has tables for which words name a setting and which are its value, how a line is taken away, which lines only
  repeat a default, and which spellings are the same. Plans, ways back, verification and the check for changes in
  the meantime all use it. What people see is always the text of the device.
- **VLANs that the configuration leaves out come from `show vlan brief`.** If that could not be read, the last known
  ones stay. Not having seen them does not mean that they are gone.
- **What cannot be read back is not planned.** A password as it was typed, `snmp-server user` on IOS, and lines that
  are longer than a switch takes are refused, with the reason. They can be entered in a terminal.
- **The simulated switches no longer show what was typed.** They leave out defaults and VLANs and spell lines
  differently. The spellings and the VLANs are written separately from the tables, so a mistake there shows. Which
  lines are defaults comes from the same tables, so a mistake there does not.

## Consequences

- The tables grow. A line that is missing in them is compared as text, so the worst case is a change that is put
  back although it worked.
- An entry that calls two different lines equal would be worse: PRISM would keep a change that did not work. An
  entry has to be exact, and comes with a test for a similar line that means something else.
- The rules come from knowledge of IOS and NX-OS and in part from Cisco's documents. They have not been compared with
  a running switch. See [Validation](../VALIDATION.md).

## Alternatives considered

- **Compare the text and ask a person about every difference:** rejected. After the tenth harmless difference people
  confirm without reading.
- **Read `show running-config all`:** rejected. It is much longer, and lines would still not look the way they were
  typed.
- **Compare only the lines that were sent:** rejected. Then nobody learns what else the switch did.

## Review this when

A change on a real switch is put back although it worked, or a new software version writes lines differently.
