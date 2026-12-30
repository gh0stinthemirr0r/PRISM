# How PRISM changes a switch

Every change takes the same path, whether it takes back a hundred idle ports, fixes a policy rule, restores an old
configuration or sends commands somebody typed. There is no shortcut and no second way.

```text
 plan ──► rehearse ──► approve ──► carry out ──► verify ──► keep
   │                                  │             │
   │ blocked: says why                └── failed ───┴──► put back ──► stop the rest
   └ nothing to do: says so
```

## 1. Plan

A plan is worked out from what somebody wants and from the last configuration that was read. For every switch it
contains the exact commands, the difference they make, the way back, the effect on policy rules, and the risk with
its reasons. Making a plan sends nothing.

Ports are protected by guards. A port is left out, or needs a person to decide, if for example it is an uplink, has
a neighbor, draws power, carries an authenticated session, was in use recently, is excepted, has a protected word
in its description, or if PRISM knows too little about it. Every port that was left out is listed with the reason.

A plan is refused when

- it would take away the address, the last uplink, the default route or the VTY access that PRISM itself uses,
  because then nothing could undo it from here,
- it contains commands that cannot be undone or that PRISM does not know, or whose meaning is ambiguous
  ([ADR-0004](adr/ADR-0004-typed-commands-are-read.md)),
- a command removes more than it names, such as `no feature` or `no vrf definition`,
- nobody could check the result, because the switch shows it in another form or not at all: a password as it was
  typed, or `snmp-server user` on IOS,
- the configuration was read too long ago, or not at all,
- a value for a fix is missing.

Once made, a plan never changes. Its hash covers all of it.

## 2. Rehearse

PRISM builds a copy of each switch from its stored configuration, sends the commands to it over SSH, compares the
result with what the plan promises, sends the way back, and checks that nothing is left over. This finds commands
that a switch refuses and ways back that do not lead back. It says nothing about hardware or traffic.

Rehearsing is optional and never touches a real switch.

## 3. Approve

An approval is a signature over the plan's hash. It expires, after 24 hours unless you choose otherwise.

For real switches, two things are needed:

- **Somebody else agrees.** The approver has a name and a passphrase or key of their own and cannot be the author.
  They can sign on another computer, with a key PRISM never sees: `prism approve` shows them the plan and prints a
  code to paste back.
- **Changes to real switches are switched on.** They are off by default. Switching them on needs a reason and ends
  by itself after at most three days (*Settings → Changes to real switches*).

A plan can have a window. Outside it nothing starts, and switches that have not started when it closes are left
alone.

Plans that only touch the simulated network can be approved by their author.

## 4. Carry out

One switch goes first, alone. If it is verified, a tenth of the others follow, then the rest, a few at a time. The
first failure stops everything that has not started. *Stop* does the same. A switch that has started is always
finished, one way or the other.

On each switch:

1. **Sign in.** The host key must be the known one.
2. **Check.** Everything is read again and the plan is worked out once more. If the result differs in anything, the
   approval was for a different situation, and nothing is sent. If the switch is already the way the plan wants it,
   nothing is sent either. The configuration is stored as a version.
3. **Configure.** Line by line. After each one PRISM checks that it was accepted and that the switch is in the mode
   the line needs. If the switch asks a question, PRISM does not answer it, and the change is put back. There is one
   exception: taking back a user that the plan itself has added.
4. **Verify.** PRISM signs in again, which proves that people still can. The new configuration must be exactly what
   the plan promised, the ports must be in the promised state, and uplinks that had a link must still have one.
5. **Save** the configuration on the switch, if the settings say so.

### What counts as the same

A switch rarely shows a line the way it was typed. It leaves out defaults, sorts lists, writes numbers and names in
its own way, and in VTP server mode keeps the VLANs out of the configuration. PRISM knows these differences and
compares what the lines mean ([ADR-0011](adr/ADR-0011-configurations-are-compared-by-meaning.md)). A line that it
does not know is compared as text. If the switch writes such a line differently, the change is put back although it
worked. The outcome names the line. Please report it.

## 5. If something goes wrong

The switch is put back over the session that is still open, which matters when the change is what stops new ones.
If that session is gone, PRISM signs in again and tries twice more. Only what the plan touched is put back.

| Outcome of a switch | Meaning |
| --- | --- |
| Changed and verified | Confirmed over a new session |
| Refused, nothing sent | The check before the change found a reason |
| Put back | Something went wrong, and it is as it was before |
| Needs a person | It could not be put back. The page shows what happened and the commands that take it back |

Changes that somebody else made in the meantime are not undone. They are mentioned in the outcome.

If PRISM or the computer stops in the middle of a change, the plan is marked as interrupted at the next start, and
switches that had started are listed as unknown. *Undo* works for those too.

## 6. Undo

*Undo* makes a new plan that restores what the change replaced. It is checked, approved and verified like any
other. Restoring a stored version of a configuration, or some of its sections, works the same way.

## Evidence

*Save signed evidence* writes a file with the plan, the approval, every step on every switch, and the entries of
the audit log that belong to it. `prism verify` checks its signatures and hashes on any computer. Passwords and
keys are masked in it.
