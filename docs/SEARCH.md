# Searching

The same search works in the lists of ports and devices, in schedules, in changes ("Where") and in saved views.
The question mark beside the search shows the fields and values of your version, and suggestions appear while you
type.

| You type | It finds |
| --- | --- |
| `kitchen` | the word anywhere: name, description, address, neighbor and so on |
| `"meeting room 4"` | the exact words |
| `status:not-connected` | one field with one value |
| `site:HQ,Plant*` | either value; `*` stands for anything |
| `idle>90` | a number that is larger; also `>=`, `<`, `<=`, `!=` |
| `-role:uplink` or `not role:uplink` | everything else |
| `a b` | both |
| `a OR b`, `(a OR b) c` | either, and grouping |
| `idle:unknown` | nothing is known about it |
| `voice:none` | known, and there is none |

*Unknown* and *none* are different on purpose. A port that was never read is not an idle port.

## Useful searches

| Search | Why |
| --- | --- |
| `status:not-connected idle>90 reclaim:ready` | ports that can be taken back today |
| `reclaim:review` | idle ports where a person should decide; the port says why |
| `status:err-disabled` | ports the switch has shut |
| `identity:non-compliant role:access` | desks without 802.1X |
| `rule:bpdu-guard` | ports that fail one rule |
| `watts>0 status:not-connected` | power without a link |
| `mac:00:1a:2b` | where a device is plugged in |
| `free<5 role:access` (devices) | switches that are nearly full |
| `data:failing,failed` (devices) | switches PRISM could not read |

## Fields of ports

| Field | Meaning | Values |
| --- | --- | --- |
| `device` | Hostname of the switch | |
| `site`, `address`, `os`, `model`, `tag` | Of the switch | `os`: `ios` `ios-xe` `nx-os` |
| `port` | Interface name, short or long | |
| `description` | Port description | |
| `status` | Link state | `connected` `not-connected` `admin-down` `err-disabled` |
| `role` | What the port is used for | `access` `access-voice` `access-point` `uplink` `trunk` `channel-member` `port-channel` `routed` `svi` `loopback` `tunnel` `management` `internal` `unconfigured` |
| `vlan`, `voice` | Access or native VLAN, voice VLAN | |
| `speed` | In Mb/s | |
| `idle` | Days without a link | |
| `reclaim` | Whether it can be taken back | `ready` `review` `waiting` `blocked` `parked` `not-applicable` |
| `guard` | What speaks against taking it back | `neighbor` `poe` `session` `stp-root` `exception` `keyword` `vlan` `recent-mac` `no-evidence` `coverage` `stale` |
| `identity` | 802.1X and MAB | `compliant` `partial` `non-compliant` `not-applicable` |
| `rule` | A policy rule it fails | |
| `issue`, `severity` | A problem on the port, and the worst one | `critical` `high` `medium` `low` `info` |
| `neighbor` | What is connected | |
| `mac`, `macs` | An address learned there, and how many | |
| `watts` | Power drawn | |
| `errors`, `util` | Errors, and the busiest direction in % of its speed | |
| `channel` | Port channel it belongs to | |

## Fields of devices

| Field | Meaning | Values |
| --- | --- | --- |
| `device`, `address`, `site`, `role`, `os`, `model`, `version`, `serial`, `tag`, `source` | What it is and where it came from | |
| `data` | How current its data is | `current` `stale` `failing` `failed` `never` |
| `score` | Policy score, 0 to 100 | |
| `ports`, `free`, `reclaimable` | Edge ports, those without a link, those ready to be taken back | |
| `uptime` | Days since the last reload | |
| `security` | Strength of the SSH session | `quantum-safe` `modern` `weak` |
| `vlan` | A VLAN it carries | |
