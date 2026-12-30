# Policy packs

A pack is a JSON file with rules. PRISM brings five packs with 50 rules. They can be switched off, their severity
can be changed, and they can be copied into packs of your own, which can be edited in the interface under
*Compliance → Packs* or as files.

![The page Compliance: on the left the rules that fail, worst first. One is open, with why it matters, what it looks for, how PRISM fixes it, and the switches where it fails](images/compliance.png)

| Pack | Rules | About |
| --- | --- | --- |
| Access layer protection | 10 | Loops, rogue DHCP servers, VLAN hopping |
| Device hardening | 12 | SSH, VTY lines, passwords, banners |
| Exposure | 8 | Services and communities that should not be reachable |
| Identity access | 9 | 802.1X and MAB with Cisco ISE |
| Time and telemetry | 10 | NTP, logging, SNMPv3 |

## A pack

```json
{
  "id": "site-standards",
  "name": "Site standards",
  "version": "1.0",
  "description": "What we agreed on in the network team.",
  "rules": [
    {
      "id": "desk-voice-vlan",
      "title": "Desk ports have a voice VLAN",
      "severity": "medium",
      "scope": "port",
      "os": ["ios", "ios-xe"],
      "roles": ["access"],
      "when": { "kind": "matches", "pattern": "^switchport access vlan 1\\d\\d$" },
      "check": { "kind": "matches", "pattern": "^switchport voice vlan \\d+$", "label": "switchport voice vlan <id>" },
      "rationale": "Phones are handed out without a ticket.",
      "fix": ["switchport voice vlan {{voice_vlan}}"],
      "references": ["NET-STD-014"]
    }
  ]
}
```

| Part of a rule | Meaning |
| --- | --- |
| `id` | Lower-case letters, digits and hyphens. It names the rule everywhere, also in `rule:` searches |
| `severity` | `critical` `high` `medium` `low` `info` |
| `scope` | `device`: checked once per switch. `port`: checked on ports that are not shut down |
| `os` | `ios`, `ios-xe`, `nx-os`. Empty: all |
| `roles` | Only ports of these kinds: `access` `access-voice` `access-point` `unconfigured` `uplink` `trunk` `port-channel` `channel-member` `routed` `svi` `loopback` `tunnel` `management` `internal`. Empty: every edge port, which is `access`, `access-voice` and `unconfigured` |
| `when` | A check that must hold first. Where it does not, the rule does not apply |
| `check` | What must be true |
| `rationale` | Why it matters. People who have to fix it read this |
| `fix` | Commands that make it true. `{{name}}` is a value of the site, entered under *Settings → Values for fixes* |

## Checks

Checks look at the configuration as a tree, never at raw text. A port rule sees the lines of that port. A device
rule sees the lines outside every section, and `sections` looks inside.

| Kind | Holds when | Example |
| --- | --- | --- |
| `line` | exactly this line is there | `{ "kind": "line", "line": "switchport mode access" }` |
| `matches` | at least `min` lines match (1 if left out) | `{ "kind": "matches", "pattern": "^ntp server ", "min": 2 }` |
| `absent` | no line matches | `{ "kind": "absent", "pattern": "^ip http server$" }` |
| `number` | the number after `prefix` lies between `min` and `max` | `{ "kind": "number", "prefix": "exec-timeout", "max": 15, "default": 10 }` |
| `all`, `any` | all or one of `checks` hold | |
| `not` | `check` does not hold | |
| `sections` | `check` holds in every section whose first line matches `header` | `{ "kind": "sections", "header": "^line vty", "check": { … } }` |

Patterns are regular expressions without look-around, so no pattern can hang PRISM. `label` says in words what a
pattern looks for, and is shown instead of it.

A device leaves most defaults out of its configuration. `default` in a `number` check is the value that counts where
no line sets one. Without it, a missing line fails the rule.

There are four outcomes. A rule *holds*, *fails*, *does not apply*, or is *unknown* because the configuration was
not read. Unknown is never counted as passed.

## Fixes

A fix becomes an ordinary plan: worked out against the configuration of each switch, rehearsed, approved, verified
and reversible. When a pack is saved, PRISM reads the fix the way a switch would and refuses commands that cannot
be undone or that it does not know.

The names of the site values used by the built-in packs are `banner_text`, `clock_timezone`, `identity_policy`,
`ntp_server`, `snmp_contact` and `syslog_host`. Other names appear in the settings as soon as a rule uses them.

## Trying a rule

*Try it* in the editor runs an unsaved rule against every stored configuration and shows where it would fail.
Outside the app, the same rules run on files:

```powershell
prism check configs --policy site-standards.json --fail-on high
```

See [the command line](COMMAND-LINE.md) for output that code scanning understands.
