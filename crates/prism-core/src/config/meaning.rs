//! What a single line means to a device.
//!
//! Text is not enough to predict a device. For some commands it keeps one value, for others
//! as many as it is given. It leaves defaults out of its configuration, puts lists together,
//! and shows some lines differently from how they were typed. These habits are written down
//! here, so that everything else can treat a line as what it does.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use super::{Node, format_vlan_list, parse_vlan_list, starts_ci, strip_words};
use crate::model::OsFamily;

// ────────────────────────────── one value for each ───────────────────────────

/// Commands that hold one value, so a new one replaces the old one. `*` is a word that belongs
/// to the name of the setting: each user has a line of their own. `_` is one that does not.
/// `a|b` are alternatives. Where several patterns fit a line, the longest counts.
const SETTINGS: &[&str] = &[
    // interface
    "access-session control-direction|host-mode|port-control",
    "arp timeout",
    "authentication control-direction|fallback|host-mode|order|port-control|priority|violation",
    "authentication event fail|no-response",
    "authentication event server alive",
    "authentication event server dead action authorize|reinitialize",
    "authentication event server dead action authorize voice",
    "authentication timer inactivity|reauthenticate|restart|unauthorized",
    "bandwidth",
    "carrier-delay",
    "channel-group",
    "channel-protocol",
    "delay",
    "description",
    "device-tracking attach-policy",
    "dot1x max-reauth-req|max-req|pae",
    "dot1x timeout quiet-period|server-timeout|supp-timeout|tx-period",
    "duplex",
    "encapsulation",
    "flowcontrol receive|send",
    "ip access-group _ in|out",
    "ip address",
    "ip arp inspection limit",
    "ip dhcp snooping limit rate",
    "ip mtu",
    "ip ospf authentication|authentication-key|cost|dead-interval|hello-interval|network|priority",
    "ip ospf message-digest-key *",
    "ip ospf * area",
    "ip policy route-map",
    "ip tcp adjust-mss",
    "ip unnumbered",
    "ip verify source",
    "ip vrf forwarding",
    "ipv6 traffic-filter _ in|out",
    "lacp port-priority|rate",
    "load-interval",
    "mab",
    "mls qos cos|trust",
    "mls qos trust device",
    "mtu",
    "power inline",
    "power inline consumption|police|port",
    "service-policy input|output",
    "service-policy type control subscriber",
    "source template",
    "spanning-tree bpdufilter|bpduguard|cost|guard|link-type|port-priority|portfast",
    "spanning-tree port type",
    "speed",
    "standby version",
    "standby * authentication|ip|mac-address|name|preempt|priority|timers",
    "standby * track *",
    "storm-control broadcast|multicast|unicast level",
    "switchport access|voice vlan",
    "switchport mode",
    "switchport port-security aging time|type",
    "switchport port-security maximum|violation",
    "switchport port-security maximum _ vlan access|voice",
    "switchport priority extend",
    "switchport trunk allowed|native vlan",
    "switchport trunk encapsulation",
    "tunnel destination|mode|source",
    "udld port",
    "vrf forwarding|member",
    "vrrp * authentication|description|ip|preempt|priority|timers",
    // line
    "absolute-timeout",
    "access-class _ in|out",
    "accounting commands *",
    "accounting exec",
    "authorization commands *",
    "authorization exec",
    "escape-character",
    "exec-timeout",
    "history size",
    "ipv6 access-class _ in|out",
    "length",
    "login",
    "login authentication",
    "password",
    "privilege level",
    "session-limit",
    "session-timeout",
    "stopbits",
    "transport input|output|preferred",
    "width",
    // vlan, servers and routing
    "address ipv4|ipv6",
    "automate-tester username",
    "deadtime",
    "key",
    "name",
    "neighbor * *",
    "neighbor * distribute-list|filter-list|prefix-list|route-map _ in|out",
    "retransmit",
    "revision",
    "router-id",
    "state",
    "timeout",
    // the whole device
    "aaa accounting connection|dot1x|exec|identity|network|system *",
    "aaa accounting commands * *",
    "aaa accounting update",
    "aaa authentication dot1x|enable|login|ppp *",
    "aaa authorization auth-proxy|exec|network *",
    "aaa authorization commands * *",
    "aaa local authentication attempts max-fail",
    "aaa session-id",
    "alias configure|exec|interface *",
    "cdp holdtime|timer",
    "clock summer-time|timezone",
    "enable password|secret",
    "errdisable recovery interval",
    "hostname",
    "ip default-gateway",
    "ip domain name",
    "ip ftp|radius|ssh|tacacs|telnet|tftp source-interface",
    "ip ftp|radius|ssh|tacacs|telnet|tftp source-interface _ vrf *",
    "ip host *",
    "ip http access-class|authentication|max-connections|port|secure-port|secure-trustpoint",
    "ip http client source-interface",
    "ip http timeout-policy",
    "ip ssh authentication-retries|maxstartups|port|rekey|time-out|version",
    "ip ssh client|server algorithm *",
    "ip ssh dh min size",
    "lldp holdtime|reinit|timer",
    "logging buffered|console|facility|history|monitor|origin-id|source-interface|trap",
    "logging source-interface _ vrf *",
    "login block-for|delay|on-failure|on-success|quiet-mode",
    "mac address-table aging-time",
    "ntp access-group *",
    "ntp authentication-key|peer|server *",
    "ntp peer|server vrf * *",
    "ntp master|source",
    "port-channel load-balance",
    "radius-server dead-criteria|deadtime|key|retransmit|timeout",
    "service timestamps debug|log",
    "snmp-server chassis-id|contact|location|packetsize|queue-length|trap-source",
    "snmp-server engineID local",
    "snmp-server group * v1|v2c",
    "snmp-server group * v3 *",
    "snmp-server source-interface informs|traps",
    "snmp-server view * *",
    "spanning-tree mode",
    "spanning-tree mst forward-time|hello-time|max-age|max-hops",
    "spanning-tree pathcost method",
    "spanning-tree portfast bpdufilter|bpduguard|default",
    "system mtu",
    "system mtu jumbo|routing",
    "tacacs-server host *",
    "tacacs-server key|timeout",
    "udld",
    "udld message time",
    "version",
    "vtp domain|mode|password|pruning|version",
];

/// Only on IOS and IOS XE. NX-OS spreads these over several lines.
const SETTINGS_IOS: &[&str] = &["snmp-server community *", "username *"];

const SETTINGS_NXOS: &[&str] = &[
    "ip route * *",
    "snmp-server community * group|use-acl|use-ipv4acl|use-ipv6acl",
    "username * password",
];

/// Settings that a device only removes when the whole line is entered after `no`.
const REMOVED_IN_FULL: &[&str] = &[
    "aaa",
    "address",
    "authentication event",
    "automate-tester",
    "device-tracking attach-policy",
    "encapsulation",
    "ip host",
    "ip policy",
    "neighbor",
    "service-policy",
    "snmp-server view",
    "source template",
];

/// Every command here, for reading short forms.
pub(super) fn phrases() -> impl Iterator<Item = &'static str> {
    [SETTINGS, SETTINGS_IOS, DEFAULT_ON, SHOWN_EITHER_WAY].into_iter().flatten().copied()
}

type Patterns = BTreeMap<&'static str, Vec<Vec<&'static str>>>;

/// The patterns by their first word, with the alternatives written out.
fn patterns(tables: &[&'static [&'static str]]) -> Patterns {
    let mut out = Patterns::new();
    for pattern in tables.iter().copied().flatten() {
        let mut all: Vec<Vec<&'static str>> = vec![Vec::new()];
        for word in pattern.split(' ') {
            let longer = |p: &Vec<&'static str>| {
                word.split('|').map(|w| p.iter().copied().chain([w]).collect()).collect::<Vec<_>>()
            };
            all = all.iter().flat_map(longer).collect();
        }
        for p in all {
            out.entry(p[0]).or_default().push(p);
        }
    }
    out
}

static IOS: LazyLock<Patterns> = LazyLock::new(|| patterns(&[SETTINGS, SETTINGS_IOS]));
static NXOS: LazyLock<Patterns> = LazyLock::new(|| patterns(&[SETTINGS, SETTINGS_NXOS]));

/// A setting that a line gives a value.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Setting {
    /// `username ann` for Ann's line, `ip access-group in` for the inbound filter.
    pub name: String,
    /// `no` has to be followed by the whole line.
    in_full: bool,
}

/// What `line` sets, if a later line can replace it.
pub(super) fn setting(line: &str, os: OsFamily) -> Option<Setting> {
    let line = plain(line);
    let words: Vec<&str> = line.split_whitespace().collect();
    // A second address exists beside the first.
    if words.last().is_some_and(|w| w.eq_ignore_ascii_case("secondary")) {
        return None;
    }
    if os != OsFamily::NxOs && words.starts_with(&["ip", "route"]) {
        return route(&words).map(|name| Setting { name, in_full: true });
    }
    let table = if os == OsFamily::NxOs { &NXOS } else { &IOS };
    let fits = |p: &&Vec<&'static str>| {
        let same = |(p, w): (&&str, &&str)| ["*", "_"].contains(p) || p.eq_ignore_ascii_case(w);
        p.len() <= words.len() && p.iter().zip(&words).all(same)
    };
    let best = table.get(words.first()?)?.iter().filter(fits).max_by_key(|p| p.len())?;
    let name: Vec<&str> = best
        .iter()
        .zip(&words)
        .filter(|(p, _)| **p != "_")
        .map(|(p, w)| if *p == "*" { *w } else { *p })
        .collect();
    let in_full = best.contains(&"_") || REMOVED_IN_FULL.iter().any(|p| starts_word(&line, p));
    Some(Setting { name: name.join(" "), in_full })
}

fn starts_word(line: &str, prefix: &str) -> bool {
    strip_words(line, prefix).is_some()
}

fn is_address(word: &str) -> bool {
    word.parse::<std::net::Ipv4Addr>().is_ok()
}

/// A route is its destination and its next hop. What follows, such as a distance or a name,
/// belongs to it.
fn route(words: &[&str]) -> Option<String> {
    let from = if words.get(2) == Some(&"vrf") { 4 } else { 2 };
    // `plain` has made one word of address and mask.
    let hop = from + 1;
    // `Vlan10 10.0.0.1` is one next hop.
    let more = !is_address(words.get(hop)?) && words.get(hop + 1).is_some_and(|w| is_address(w));
    Some(words[..=hop + usize::from(more)].join(" "))
}

/// The command that removes `line`, or `None` when removing it would mean nothing. Inverting
/// `no shutdown` would take a port down, so a line that restates a default has no inverse.
pub(super) fn negate(line: &str, os: OsFamily) -> Option<String> {
    if is_neutral(line, os) {
        return None;
    }
    if let Some(positive) = strip_words(line, "no") {
        return Some(match listed(SHOWN_EITHER_WAY, positive) {
            true => format!("default {positive}"),
            false => positive.to_string(),
        });
    }
    if listed(SHOWN_EITHER_WAY, line) {
        return Some(format!("default {line}"));
    }
    Some(match setting(line, os) {
        // `no login` would let everyone in without a password.
        Some(s) if s.name == "login" => "default login".into(),
        // What `no` means here depends on whom you ask, so say it in full.
        Some(s) if s.name == "exec-timeout" && os == OsFamily::NxOs => "exec-timeout 0".into(),
        Some(s) if s.name == "exec-timeout" => "exec-timeout 10 0".into(),
        // `no description` is accepted everywhere; `no description <text>` is not.
        Some(s) if !s.in_full => format!("no {}", s.name),
        _ => format!("no {line}"),
    })
}

// ────────────────────────────────── defaults ─────────────────────────────────

/// On unless configured off. The device shows only the `no` form, so entering the
/// positive form returns to the default and leaves nothing behind.
const DEFAULT_ON: &[&str] = &[
    "autostate",
    "cdp advertise-v2",
    "cdp enable",
    "ip bootp server",
    "ip domain lookup",
    "ip gratuitous-arps",
    "ip igmp snooping",
    "ip proxy-arp",
    "ip redirects",
    "ip route-cache",
    "ip source-route",
    "ip unreachables",
    "keepalive",
    "lldp receive",
    "lldp transmit",
    "logging console",
    "logging event link-status",
    "logging on",
    "mop enabled",
    "mop sysid",
    "service config",
    "service dhcp",
    "service pad",
    "snmp trap link-status",
    "switchport",
    "vstack",
];

/// Shown in both forms, with a default that varies by release. Only `default …`
/// returns them to the platform's own choice.
const SHOWN_EITHER_WAY: &[&str] = &[
    "cdp run",
    "ip cef",
    "ip classless",
    "ip forward-protocol nd",
    "ip http secure-server",
    "ip http server",
    "ip subnet-zero",
    "login",
];

/// Values that a device starts with and therefore leaves out of its configuration.
const DEFAULTS: &[&str] = &[
    "arp timeout 14400",
    "authentication violation shutdown",
    "cdp holdtime 180",
    "cdp timer 60",
    "dot1x max-reauth-req 2",
    "dot1x max-req 2",
    "dot1x timeout quiet-period 60",
    "dot1x timeout supp-timeout 30",
    "dot1x timeout tx-period 30",
    "duplex auto",
    "errdisable recovery interval 300",
    "ip mtu 1500",
    "ip ssh authentication-retries 3",
    "ip ssh time-out 120",
    "keepalive 10",
    "lldp holdtime 120",
    "lldp reinit 2",
    "lldp timer 30",
    "load-interval 300",
    "logging console debugging",
    "logging facility local7",
    "logging monitor debugging",
    "logging trap informational",
    "mac address-table aging-time 300",
    "mtu 1500",
    "no ip address",
    "no shutdown",
    "power inline auto",
    "privilege level 1",
    "spanning-tree pathcost method short",
    "speed auto",
    "switchport access vlan 1",
    "switchport mode dynamic auto",
    "switchport port-security aging time 0",
    "switchport port-security aging type absolute",
    "switchport port-security maximum 1",
    "switchport port-security violation shutdown",
    "switchport trunk allowed vlan 1-4094",
    "switchport trunk native vlan 1",
    "udld message time 15",
    "vtp mode server",
];

/// The default of this one came with its new name, so the line counts as it is written.
const DEFAULTS_BY_NAME: &[&str] =
    &["access-session host-mode multi-auth", "authentication host-mode single-host"];

const DEFAULTS_IOS: &[&str] = &["exec-timeout 10 0", "length 24", "width 80"];
const DEFAULTS_NXOS: &[&str] = &["exec-timeout 0 0", "switchport mode access"];

pub(super) fn listed(table: &[&str], line: &str) -> bool {
    table.iter().any(|entry| line.eq_ignore_ascii_case(entry))
}

/// Lines that only restate a default. Whether they are displayed depends on the
/// release, so they are never evidence that two configurations differ.
pub(super) fn is_neutral(line: &str, os: OsFamily) -> bool {
    let meaning = plain(line);
    let own = if os == OsFamily::NxOs { DEFAULTS_NXOS } else { DEFAULTS_IOS };
    [DEFAULTS, DEFAULT_ON, own].iter().any(|t| listed(t, &meaning))
        || listed(DEFAULTS_BY_NAME, line)
}

// ───────────────────────────────── one spelling ──────────────────────────────

/// Two names for one setting. A release shows one of them.
const RENAMED: &[(&str, &str)] = &[
    ("authentication control-direction", "access-session control-direction"),
    ("authentication host-mode", "access-session host-mode"),
    ("authentication port-control", "access-session port-control"),
    ("ip domain-list", "ip domain list"),
    ("ip domain-lookup", "ip domain lookup"),
    ("ip domain-name", "ip domain name"),
    ("spanning-tree portfast edge", "spanning-tree portfast"),
];

/// `line` in the one spelling PRISM compares. People and releases have several. Never sent to
/// a device and never shown.
pub(super) fn plain(line: &str) -> Cow<'_, str> {
    let (first, rest) = line.split_once(' ').unwrap_or((line, ""));
    let words = || rest.split_whitespace().collect::<Vec<_>>();
    let respelled = match first {
        "no" | "default" => match plain(rest) {
            Cow::Owned(rest) => Some(format!("{first} {rest}")),
            Cow::Borrowed(_) => None,
        },
        "ip" | "ipv6" => match words()[..] {
            // NX-OS writes a prefix where IOS writes a mask.
            ["address", address, mask, ref more @ ..] => {
                prefix(address, mask).map(|p| join(&[&[first, "address", &p], more]))
            }
            ["route", "vrf", vrf, to, mask, ref more @ ..] => {
                prefix(to, mask).map(|p| join(&[&["ip route vrf", vrf, &p], more]))
            }
            ["route", to, mask, ref more @ ..] => {
                prefix(to, mask).map(|p| join(&[&["ip route", &p], more]))
            }
            ["prefix-list", name, "seq", _, ref more @ ..] => {
                Some(join(&[&[first, "prefix-list", name], more]))
            }
            _ => None,
        },
        "exec-timeout" if !rest.is_empty() && !rest.contains(' ') => Some(format!("{line} 0")),
        "clock" => match words()[..] {
            ["timezone", name, hours] => Some(format!("clock timezone {name} {hours} 0")),
            _ => None,
        },
        "logging" => match words()[..] {
            [host, ..] if is_address(host) => Some(format!("logging host {rest}")),
            ["buffered", size, "debugging"] => Some(format!("logging buffered {size}")),
            _ => None,
        },
        "snmp-server" => match words()[..] {
            ["community", name, ref more @ ..] => {
                let more = more.iter().map(|w| match w.eq_ignore_ascii_case("ro") {
                    true => "RO",
                    false if w.eq_ignore_ascii_case("rw") => "RW",
                    false => *w,
                });
                Some(join(&[&["snmp-server community", name], &more.collect::<Vec<_>>()]))
            }
            ["host", host, "traps", ref more @ ..] => {
                Some(join(&[&["snmp-server host", host], more]))
            }
            _ => None,
        },
        // The device sorts these.
        "transport" => match words()[..] {
            [way, ref protocols @ ..] if protocols.len() > 1 => {
                let mut protocols = protocols.to_vec();
                protocols.sort_unstable();
                Some(join(&[&["transport", way], &protocols]))
            }
            _ => None,
        },
        "storm-control" => {
            let exact = |w: &str| match w.parse::<f64>() {
                Ok(percent) => format!("{percent:.2}"),
                Err(_) => w.to_string(),
            };
            let all: Vec<String> = rest.split_whitespace().map(exact).collect();
            Some(format!("storm-control {}", all.join(" ")))
        }
        "switchport" => strip_words(rest, "trunk allowed vlan")
            .and_then(tidy)
            .map(|vlans| format!("switchport trunk allowed vlan {vlans}")),
        "username" => match words()[..] {
            // Everyone has this level who has no other.
            [name, "privilege", "1", ref more @ ..] => Some(join(&[&["username", name], more])),
            _ => None,
        },
        "permit" | "deny" => entry(line),
        "access-list" => {
            let (number, rest) = rest.split_once(' ').unwrap_or((rest, ""));
            entry(rest).map(|e| format!("access-list {number} {e}"))
        }
        // Entries of an access list get a number when they have none.
        _ if first.bytes().all(|b| b.is_ascii_digit())
            && ["permit ", "deny ", "remark "].iter().any(|w| rest.starts_with(w)) =>
        {
            Some(entry(rest).unwrap_or_else(|| rest.to_string()))
        }
        _ => None,
    };
    if let Some(new) = respelled {
        return Cow::Owned(new);
    }
    for head in PER_VLAN {
        if let Some(rest) = strip_words(line, head) {
            let (list, more) = rest.split_once(' ').unwrap_or((rest, ""));
            return tidy(list).map_or(Cow::Borrowed(line), |list| {
                Cow::Owned(format!("{head} {list} {more}").trim_end().to_string())
            });
        }
    }
    for (one, other) in RENAMED {
        if let Some(rest) = strip_words(line, one) {
            return Cow::Owned(format!("{other} {rest}").trim_end().to_string());
        }
    }
    Cow::Borrowed(line)
}

fn join(parts: &[&[&str]]) -> String {
    parts.concat().join(" ")
}

/// A list of VLANs the way a device writes it, if it is written in another way.
fn tidy(list: &str) -> Option<String> {
    if list.eq_ignore_ascii_case("all") {
        return Some("1-4094".into());
    }
    let mut spans: Vec<(u16, u16)> = Vec::new();
    for part in list.split(',') {
        let (from, to) = part.split_once('-').unwrap_or((part, part));
        let (from, to) = (from.parse().ok()?, to.parse().ok()?);
        spans.push((from <= to).then_some((from, to))?);
    }
    spans.sort_unstable();
    let mut out: Vec<(u16, u16)> = Vec::new();
    for (from, to) in spans {
        match out.last_mut() {
            Some((_, end)) if from <= end.saturating_add(1) => *end = to.max(*end),
            _ => out.push((from, to)),
        }
    }
    let text: Vec<String> = out
        .iter()
        .map(|(from, to)| match to - from {
            0 => from.to_string(),
            1 => format!("{from},{to}"),
            _ => format!("{from}-{to}"),
        })
        .collect();
    Some(text.join(",")).filter(|t| t != list)
}

/// `10.0.0.0` and `255.0.0.0` as `10.0.0.0/8`.
fn prefix(address: &str, mask: &str) -> Option<String> {
    let mask = u32::from(mask.parse::<std::net::Ipv4Addr>().ok()?);
    let length = mask.leading_ones();
    (is_address(address) && mask.count_ones() == length).then(|| format!("{address}/{length}"))
}

/// Names that IOS shows for port numbers in an access list, with the protocol they are for.
const PORTS: &[(&str, &str, &str)] = &[
    ("tcp", "bgp", "179"),
    ("tcp", "domain", "53"),
    ("tcp", "ftp", "21"),
    ("tcp", "ftp-data", "20"),
    ("tcp", "ident", "113"),
    ("tcp", "lpd", "515"),
    ("tcp", "msrpc", "135"),
    ("tcp", "nntp", "119"),
    ("tcp", "pop3", "110"),
    ("tcp", "smtp", "25"),
    ("tcp", "sunrpc", "111"),
    ("tcp", "tacacs", "49"),
    ("tcp", "telnet", "23"),
    ("tcp", "whois", "43"),
    ("tcp", "www", "80"),
    ("udp", "bootpc", "68"),
    ("udp", "bootps", "67"),
    ("udp", "domain", "53"),
    ("udp", "isakmp", "500"),
    ("udp", "netbios-dgm", "138"),
    ("udp", "netbios-ns", "137"),
    ("udp", "netbios-ss", "139"),
    ("udp", "non500-isakmp", "4500"),
    ("udp", "ntp", "123"),
    ("udp", "rip", "520"),
    ("udp", "snmp", "161"),
    ("udp", "snmptrap", "162"),
    ("udp", "sunrpc", "111"),
    ("udp", "syslog", "514"),
    ("udp", "tacacs", "49"),
    ("udp", "tftp", "69"),
];

/// One line of an access list, with ports as numbers.
fn entry(line: &str) -> Option<String> {
    let words: Vec<&str> = line.split_whitespace().collect();
    let [action @ ("permit" | "deny"), protocol, rest @ ..] = &words[..] else { return None };
    if *protocol == "host" {
        // A standard list shows a single host by its address.
        return Some(join(&[&[action], rest]));
    }
    let number = |w| PORTS.iter().find(|(p, name, _)| p == protocol && *name == w).map(|p| p.2);
    let rest: Vec<&str> = rest.iter().map(|w| number(*w).unwrap_or(w)).collect();
    Some(join(&[&[action, protocol], &rest]))
}

// ────────────────────────────────── lists ────────────────────────────────────

/// Commands that set something for a list of VLANs.
const PER_VLAN: [&str; 4] =
    ["ip arp inspection vlan", "ip dhcp snooping vlan", "spanning-tree mst", "spanning-tree vlan"];

/// Something set for a list of VLANs. A device keeps one line for all with the same value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PerVlan<'a> {
    head: &'static str,
    vlans: BTreeSet<u16>,
    /// `priority` in `spanning-tree vlan 10 priority 4096`.
    what: &'a str,
    value: &'a str,
}

impl<'a> PerVlan<'a> {
    pub(super) fn of(line: &'a str) -> Option<Self> {
        let head = PER_VLAN.into_iter().find(|h| starts_word(line, h))?;
        let rest =
            strip_words(line, head).filter(|r| r.starts_with(|c: char| c.is_ascii_digit()))?;
        let (list, rest) = rest.split_once(' ').unwrap_or((rest, ""));
        let (what, value) = rest.split_once(' ').unwrap_or((rest, ""));
        // `spanning-tree vlan 10` alone is a switch of its own.
        if what.is_empty() && head.starts_with("spanning-tree") {
            return None;
        }
        Some(Self { head, vlans: parse_vlan_list(list), what, value })
    }

    fn line(&self) -> String {
        let Self { head, what, value, .. } = self;
        format!("{head} {} {what} {value}", format_vlan_list(&self.vlans)).trim_end().to_string()
    }

    fn is_like(&self, other: &PerVlan) -> bool {
        self.head == other.head && self.what == other.what
    }

    /// Give these VLANs this value in `section`, or none at all.
    pub(super) fn enter(&self, section: &mut Node, on: bool) {
        let like = |n: &Node| PerVlan::of(&n.text).is_some_and(|o| o.is_like(self));
        let at = section.children.iter().position(like).unwrap_or(section.children.len());
        let mut lines: Vec<(String, BTreeSet<u16>)> = Vec::new();
        for old in section.children.iter().filter_map(|c| PerVlan::of(&c.text)) {
            if old.is_like(self) {
                lines.push((old.value.to_string(), &old.vlans - &self.vlans));
            }
        }
        if on {
            match lines.iter_mut().find(|(value, _)| value == self.value) {
                Some((_, vlans)) => vlans.extend(&self.vlans),
                None => lines.push((self.value.to_string(), self.vlans.clone())),
            }
        }
        section.children.retain(|c| !like(c));
        let lines = lines.into_iter().filter(|(_, vlans)| !vlans.is_empty());
        let line = |(value, vlans): (String, _)| {
            Node::new(PerVlan { vlans, value: &value, ..self.clone() }.line())
        };
        section.children.splice(at..at, lines.map(line));
    }

    /// The command that ends this for every VLAN that none of `lines` gives a value.
    pub(super) fn removal<'l>(&self, lines: impl Iterator<Item = &'l str>) -> Option<String> {
        let mut left = self.vlans.clone();
        for new in lines.filter_map(PerVlan::of).filter(|n| n.is_like(self)) {
            left.retain(|v| !new.vlans.contains(v));
        }
        let gone = PerVlan { vlans: left, value: "", ..self.clone() };
        (!gone.vlans.is_empty()).then(|| format!("no {}", gone.line()))
    }
}

/// A line that names several servers as one line for each.
pub(super) fn each(line: &str) -> Vec<String> {
    let words: Vec<&str> = line.split_whitespace().collect();
    let (head, servers) = match &words[..] {
        [ip @ "ip", ns @ "name-server", vrf @ "vrf", name, servers @ ..] => {
            (vec![*ip, *ns, *vrf, *name], servers)
        }
        [ip @ "ip", ns @ "name-server", servers @ ..] => (vec![*ip, *ns], servers),
        _ => return vec![line.to_string()],
    };
    if servers.len() < 2 {
        return vec![line.to_string()];
    }
    servers.iter().map(|s| join(&[&head, &[s]])).collect()
}

/// Whether a configuration shows `line` as the rest of the line before it.
pub(super) fn continues(line: &str) -> bool {
    starts_ci(line, "switchport trunk allowed vlan add ")
}

/// Some releases show a method list as a section. It is entered as one line.
pub(super) fn fold(node: &mut Node) {
    if starts_ci(&node.text, "aaa accounting ") && !node.children.is_empty() {
        for line in std::mem::take(&mut node.children) {
            node.text.push(' ');
            node.text.push_str(strip_words(&line.text, "action-type").unwrap_or(&line.text));
        }
    }
}

/// Lines longer than this are cut off or refused.
pub const LONGEST: usize = 254;

/// `command` in parts that a device accepts. Only a list of VLANs can be divided.
pub(crate) fn fitted(command: &str) -> Vec<String> {
    const PART: usize = 150;
    let text = command.trim_start();
    let list = strip_words(text, "switchport trunk allowed vlan").filter(|_| text.len() > 200);
    let Some(list) = list else { return vec![command.to_string()] };
    let (mut word, list) = match list.split_once(' ') {
        Some((word @ ("add" | "remove"), list)) => (word, list),
        Some(_) => return vec![command.to_string()],
        None => ("", list),
    };
    let lead = &command[..command.len() - text.len()];
    let mut parts: Vec<String> = Vec::new();
    for vlans in list.split(',') {
        match parts.last_mut().filter(|p| p.len() < PART) {
            Some(part) => {
                part.push(',');
                part.push_str(vlans);
            }
            None => parts.push(vlans.to_string()),
        }
    }
    let mut out = Vec::new();
    for part in parts {
        let gap = if word.is_empty() { "" } else { " " };
        out.push(format!("{lead}switchport trunk allowed vlan {word}{gap}{part}"));
        if word.is_empty() {
            word = "add";
        }
    }
    out
}

/// Whether `nodes` hold what a device makes of `line`, for commands that stand for several.
pub(crate) fn is_spread(nodes: &[Node], line: &str) -> bool {
    let longer = |prefix: &str| nodes.iter().any(|n| starts_word(&n.text, prefix));
    starts_word(line, "snmp-server enable traps") && longer(line)
        || ["errdisable detect cause", "errdisable recovery cause"]
            .iter()
            .any(|c| strip_words(line, c) == Some("all") && longer(c))
}

// ──────────────────────────────── entering lines ─────────────────────────────

/// Commands whose `no` form also takes every longer form away.
const WITH_FAMILY: &[&str] =
    &["snmp-server", "switchport", "switchport port-security mac-address sticky"];

/// Switches whose longer forms are settings of their own, which stay when it is turned off.
const ON_ITS_OWN: &[&str] = &[
    "auto qos",
    "ip arp inspection",
    "ip device tracking",
    "ip dhcp snooping",
    "ip igmp snooping",
    "mls qos",
    "switchport port-security",
];

/// Settings that belong to a port being routed.
const ADDRESSES: [&str; 2] = ["ip address", "ipv6 address"];

fn is_same(node: &Node, meaning: &str) -> bool {
    node.text == meaning || plain(&node.text) == meaning
}

impl Node {
    /// Whether a line here says the same as `line`.
    pub(super) fn holds(&self, line: &str) -> bool {
        let meaning = plain(line);
        self.children.iter().any(|c| is_same(c, &meaning))
    }

    fn drop_addresses(&mut self) {
        self.children.retain(|c| !ADDRESSES.iter().any(|a| starts_word(&c.text, a)));
    }
}

/// Enter `line` in `section`, the way a device does.
pub(super) fn set_line(section: &mut Node, line: &str, os: OsFamily) {
    if let Some(change) = strip_words(line, "switchport trunk allowed vlan")
        && let Some((op, list)) = change.split_once(' ')
    {
        let every = || (1..=4094).collect::<BTreeSet<u16>>();
        // Without a list, every VLAN is allowed.
        let now =
            section.value("switchport trunk allowed vlan").map_or_else(every, parse_vlan_list);
        let named = parse_vlan_list(list);
        let vlans = match op {
            "add" => &now | &named,
            "remove" => &now - &named,
            "except" => &every() - &named,
            _ => return replace(section, Node::new(line), os),
        };
        let line = format!("switchport trunk allowed vlan {}", format_vlan_list(&vlans));
        return replace(section, Node::new(line), os);
    }
    if let Some(positive) = strip_words(line, "no") {
        return unset(section, positive, os);
    }
    if let Some(command) = strip_words(line, "default") {
        unset(section, command, os);
        let negated = plain(&format!("no {command}")).into_owned();
        section.children.retain(|c| !is_same(c, &negated));
        return;
    }

    // Setting a command clears an explicit `no` for it.
    let negated = plain(&format!("no {line}")).into_owned();
    section.children.retain(|c| !is_same(c, &negated));
    if section.holds(line) {
        return;
    }
    if listed(DEFAULT_ON, &plain(line)) {
        if line.eq_ignore_ascii_case("switchport") {
            section.drop_addresses();
        }
        return;
    }
    if let Some(v) = PerVlan::of(line) {
        return v.enter(section, true);
    }
    let lines = each(line);
    if lines.len() > 1 {
        for one in lines.iter().filter(|l| !section.holds(l)).cloned().collect::<Vec<_>>() {
            section.children.push(Node::new(one));
        }
        return;
    }
    if names_vrf(section, line) {
        section.drop_addresses();
    }
    replace(section, Node::new(line), os);
}

/// Put `new` where the setting it changes is, or at the end. A default takes the old value
/// away and is not shown itself.
fn replace(section: &mut Node, mut new: Node, os: OsFamily) {
    let at = setting(&new.text, os).and_then(|wanted| {
        let sets = |c: &Node| setting(&c.text, os).is_some_and(|s| s.name == wanted.name);
        section.children.iter().position(sets)
    });
    match (at, is_neutral(&new.text, os)) {
        (Some(at), true) => drop(section.children.remove(at)),
        (Some(at), false) => {
            if os != OsFamily::NxOs && starts_word(&new.text, "username") {
                new.text = merged_user(&section.children[at].text, &new.text);
            }
            section.children[at] = new;
        }
        (None, true) => {}
        (None, false) => section.children.push(new),
    }
}

/// Whether `line` says which VRF an interface is in. Changing that takes its addresses away.
fn names_vrf(section: &Node, line: &str) -> bool {
    starts_ci(&section.text, "interface ")
        && ["ip vrf forwarding", "vrf forwarding", "vrf member"]
            .iter()
            .any(|v| starts_word(line, v))
}

fn unset(section: &mut Node, command: &str, os: OsFamily) {
    if let Some(v) = PerVlan::of(command) {
        return v.enter(section, false);
    }
    if names_vrf(section, command) && section.children.iter().any(|c| names_vrf(section, &c.text)) {
        section.drop_addresses();
    }
    for one in each(command) {
        let meaning = plain(&one).into_owned();
        let there = section.children.iter().any(|c| is_same(c, &meaning));
        let alone = !listed(WITH_FAMILY, &meaning) && (there || listed(ON_ITS_OWN, &meaning));
        // The old value does not have to be right: `no speed 10` resets any speed, and
        // `no switchport trunk allowed vlan 20` allows every VLAN.
        let whole = setting(&one, os).filter(|s| !s.in_full && s.name != "ip address");
        section.children.retain(|c| {
            let gone = match &whole {
                Some(s) => setting(&c.text, os).is_some_and(|c| c.name == s.name),
                None => !alone && starts_word(&plain(&c.text), &meaning),
            };
            !gone && !is_same(c, &meaning)
        });
        if listed(DEFAULT_ON, &meaning) || listed(SHOWN_EITHER_WAY, &meaning) {
            let text = format!("no {one}");
            if !section.holds(&text) {
                section.children.push(Node::new(text));
            }
        }
    }
}

/// The command to enter so that `line` is there afterwards. It is not always the line itself.
pub(super) fn entered<'a>(line: &'a str, now: &[Node], os: OsFamily) -> Cow<'a, str> {
    if os == OsFamily::NxOs || !starts_word(line, "username") {
        return Cow::Borrowed(line);
    }
    let Some(will) = User::of(line).filter(|u| u.privilege.is_none()) else {
        return Cow::Borrowed(line);
    };
    let was = now.iter().filter_map(|n| User::of(&n.text)).find(|u| u.name == will.name);
    match was.is_some_and(|u| u.privilege.is_some()) {
        // Without it, the user would keep the level it has now.
        true => Cow::Owned(User { privilege: Some("1"), ..will }.line()),
        false => Cow::Borrowed(line),
    }
}

/// `username ann secret 9 …` leaves the privilege level that Ann has.
fn merged_user(old: &str, new: &str) -> String {
    let (Some(was), Some(will)) = (User::of(old), User::of(new)) else { return new.to_string() };
    User {
        name: will.name,
        privilege: will.privilege.or(was.privilege).filter(|p| *p != "1"),
        view: will.view.or(was.view),
        secret: will.secret.or(was.secret),
    }
    .line()
}

struct User<'a> {
    name: &'a str,
    privilege: Option<&'a str>,
    view: Option<&'a str>,
    /// `secret 9 …` or `password 7 …`
    secret: Option<&'a str>,
}

impl<'a> User<'a> {
    /// `None` when the line has something in it that is not modelled.
    fn of(line: &'a str) -> Option<Self> {
        let rest = strip_words(line, "username")?;
        let (name, mut rest) = rest.split_once(' ').unwrap_or((rest, ""));
        let mut out = Self { name, privilege: None, view: None, secret: None };
        while !rest.is_empty() {
            let (word, tail) = rest.split_once(' ')?;
            if word == "secret" || word == "password" {
                out.secret = Some(rest);
                break;
            }
            let (value, tail) = tail.split_once(' ').unwrap_or((tail, ""));
            match word {
                "privilege" => out.privilege = Some(value),
                "view" => out.view = Some(value),
                _ => return None,
            }
            rest = tail;
        }
        Some(out)
    }

    fn line(&self) -> String {
        let mut out = format!("username {}", self.name);
        for (word, value) in
            [("privilege ", self.privilege), ("view ", self.view), ("", self.secret)]
        {
            if let Some(value) = value {
                out.push(' ');
                out.push_str(word);
                out.push_str(value);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::super::Config;
    use super::*;

    fn cfg(text: &str) -> Config {
        Config::parse(text, OsFamily::IosXe)
    }

    /// The lines of a device that has `before` and is then told `typed`.
    fn after(before: &str, typed: &str) -> Vec<String> {
        after_on(OsFamily::IosXe, before, typed)
    }

    fn after_on(os: OsFamily, before: &str, typed: &str) -> Vec<String> {
        let typed: Vec<&str> = typed.lines().collect();
        let next = Config::parse(before, os).apply(&typed);
        next.render().lines().map(str::to_string).collect()
    }

    #[test]
    fn a_new_value_replaces_the_one_it_belongs_to_and_no_other() {
        const ANN: &str = "username ann privilege 15 secret 9 $9$old";
        for (before, typed, expected) in [
            // One line for each name.
            (
                "username ann privilege 15 secret 9 $9$old\nusername bob secret 9 $9$bob",
                "username ann secret 9 $9$new",
                &["username ann privilege 15 secret 9 $9$new", "username bob secret 9 $9$bob"][..],
            ),
            (ANN, "username ann privilege 1", &["username ann secret 9 $9$old"]),
            (ANN, "username ann view V", &["username ann privilege 15 view V secret 9 $9$old"]),
            (
                "snmp-server community one RO\nsnmp-server community two RO 10",
                "snmp-server community one RW 20",
                &["snmp-server community one RW 20", "snmp-server community two RO 10"],
            ),
            (
                "ntp server 10.0.0.1 prefer\nntp server vrf Mgmt 10.0.0.1",
                "ntp server 10.0.0.1",
                &["ntp server 10.0.0.1", "ntp server vrf Mgmt 10.0.0.1"],
            ),
            (
                "aaa authentication login default local\naaa authentication login CON none",
                "aaa authentication login default group tacacs+ local",
                &[
                    "aaa authentication login default group tacacs+ local",
                    "aaa authentication login CON none",
                ],
            ),
            // The direction is part of the name, the list is not.
            (
                "line vty 0 4\n access-class 10 in\n access-class 11 out",
                "line vty 0 4\n access-class 20 in",
                &["line vty 0 4", " access-class 20 in", " access-class 11 out"],
            ),
            // Longer forms are settings of their own.
            (
                "spanning-tree portfast bpduguard default",
                "spanning-tree portfast bpdufilter default",
                &[
                    "spanning-tree portfast bpduguard default",
                    "spanning-tree portfast bpdufilter default",
                ],
            ),
            (
                "interface Vlan5\n power inline never",
                "interface Vlan5\n power inline port priority high",
                &["interface Vlan5", " power inline never", " power inline port priority high"],
            ),
            // The same route with another distance, and another next hop.
            (
                "ip route 0.0.0.0 0.0.0.0 10.0.0.1",
                "ip route 0.0.0.0 0.0.0.0 10.0.0.1 250\nip route 0.0.0.0 0.0.0.0 10.0.0.2",
                &["ip route 0.0.0.0 0.0.0.0 10.0.0.1 250", "ip route 0.0.0.0 0.0.0.0 10.0.0.2"],
            ),
            (
                "ip route 0.0.0.0 0.0.0.0 Vlan9 10.0.0.1",
                "ip route 0.0.0.0 0.0.0.0 Vlan9 10.0.0.2",
                &[
                    "ip route 0.0.0.0 0.0.0.0 Vlan9 10.0.0.1",
                    "ip route 0.0.0.0 0.0.0.0 Vlan9 10.0.0.2",
                ],
            ),
            (
                "interface Vlan9\n ip address 10.0.0.1 255.255.255.0\n ip address 10.0.1.1 255.255.255.0 secondary",
                "interface Vlan9\n ip address 10.0.0.9 255.255.255.0",
                &[
                    "interface Vlan9",
                    " ip address 10.0.0.9 255.255.255.0",
                    " ip address 10.0.1.1 255.255.255.0 secondary",
                ],
            ),
        ] {
            assert_eq!(after(before, typed), expected, "{typed}");
        }
        // NX-OS keeps what a user may do apart from the password.
        assert_eq!(
            after_on(
                OsFamily::NxOs,
                "username ann password 5 $5$old role network-admin\nusername ann role dev-ops",
                "username ann password 5 $5$new role network-admin"
            ),
            ["username ann password 5 $5$new role network-admin", "username ann role dev-ops"]
        );
    }

    #[test]
    fn a_user_gets_back_exactly_what_was_there() {
        let without = cfg("username ann secret 9 $9$old\n");
        let with = without.apply(&["username ann privilege 15"]);
        assert_eq!(with.render(), "username ann privilege 15 secret 9 $9$old\n");
        let back = with.transition(&without).unwrap();
        assert_eq!(back, ["username ann privilege 1 secret 9 $9$old"]);
        assert_eq!(with.apply(&back), without);
        // A new user goes away again, with everything it had.
        let new = cfg("").apply(&["username bob privilege 15 secret 9 $9$x"]);
        assert_eq!(new.transition(&cfg("")).unwrap(), ["no username bob"]);
    }

    #[test]
    fn a_default_that_is_entered_changes_only_what_was_set() {
        const PORT: &str = "interface Gi1/0/1";
        for typed in
            ["speed auto", "switchport access vlan 1", "switchport trunk allowed vlan add 40"]
        {
            assert_eq!(after(PORT, &format!("{PORT}\n {typed}")), [PORT], "{typed}");
        }
        let before = cfg("interface Gi1/0/1\n speed 100\n");
        let now = before.apply(&[PORT, "speed auto"]);
        assert_eq!(now, cfg(PORT), "the device shows no speed");
        assert_eq!(now.transition(&before).unwrap(), [PORT, " speed 100", "exit"]);
    }

    #[test]
    fn no_takes_away_what_the_device_takes_away() {
        for (before, typed, expected) in [
            // The switch is off, its settings stay.
            (
                "ip dhcp snooping vlan 10,20\nip dhcp snooping",
                "no ip dhcp snooping",
                &["ip dhcp snooping vlan 10,20"][..],
            ),
            ("ip dhcp snooping vlan 10", "no ip dhcp snooping", &["ip dhcp snooping vlan 10"]),
            (
                "interface Gi1/0/1\n switchport port-security\n switchport port-security maximum 3",
                "interface Gi1/0/1\n no switchport port-security",
                &["interface Gi1/0/1", " switchport port-security maximum 3"],
            ),
            // Learned addresses go with the switch that made them stay.
            (
                "interface Gi1/0/1\n switchport port-security mac-address sticky\n switchport port-security mac-address sticky 0011.2233.4455",
                "interface Gi1/0/1\n no switchport port-security mac-address sticky",
                &["interface Gi1/0/1"],
            ),
            // A classic: this does not remove VLAN 20 from the list, it allows every VLAN.
            (
                "interface Gi1/0/1\n switchport trunk allowed vlan 10,20",
                "interface Gi1/0/1\n no switchport trunk allowed vlan 20",
                &["interface Gi1/0/1"],
            ),
            (
                "interface Gi1/0/1\n speed 100",
                "interface Gi1/0/1\n no speed 10",
                &["interface Gi1/0/1"],
            ),
            ("ntp server 10.0.0.1 prefer", "no ntp server 10.0.0.1", &[]),
            ("username ann privilege 15 secret 9 $9$x", "no username ann", &[]),
            (
                "ip name-server 10.0.0.1 10.0.0.2",
                "no ip name-server 10.0.0.2",
                &["ip name-server 10.0.0.1"],
            ),
            (
                "line vty 0 4\n login local",
                "line vty 0 4\n no login",
                &["line vty 0 4", " no login"],
            ),
        ] {
            assert_eq!(after(before, typed), expected, "{typed}");
        }
    }

    #[test]
    fn a_routed_port_loses_its_address_with_its_vrf_or_its_layer() {
        const PORT: &str =
            "interface Vlan9\n vrf forwarding BLUE\n ip address 10.0.0.1 255.255.255.0\n";
        for (typed, stays) in [
            ("vrf forwarding RED", false),
            ("no vrf forwarding", false),
            ("switchport", false),
            ("vrf forwarding BLUE", true),
            ("description X", true),
        ] {
            let lines = after(PORT, &format!("interface Vlan9\n {typed}"));
            assert_eq!(lines.iter().any(|l| l.contains("ip address")), stays, "{typed}: {lines:?}");
        }
        let global = after(
            "interface Vlan9\n ip address 10.0.0.1 255.0.0.0",
            "interface Vlan9\n no vrf forwarding",
        );
        assert_eq!(global.len(), 2, "there was no VRF to leave: {global:?}");
        // The way back enters the address again, after the VRF.
        let before =
            cfg("interface Vlan9\n vrf forwarding RED\n ip address 10.0.0.1 255.255.255.0\n");
        let now = before.apply(&["interface Vlan9", "vrf forwarding BLUE"]);
        let back = now.transition(&before).unwrap();
        assert_eq!(
            back,
            [
                "interface Vlan9",
                " vrf forwarding RED",
                " ip address 10.0.0.1 255.255.255.0",
                "exit"
            ]
        );
        assert!(now.apply(&back).diff(&before).is_empty());
        // Back on layer 2 the address is gone already, and asking for it would be refused.
        let layer2 = cfg("interface Gi1/0/1\n switchport access vlan 5\n");
        let routed =
            layer2.apply(&["interface Gi1/0/1", "no switchport", "ip address 10.0.0.1 255.0.0.0"]);
        assert_eq!(
            routed.transition(&layer2).unwrap(),
            ["interface Gi1/0/1", " switchport", " switchport access vlan 5", "exit"]
        );
    }

    #[test]
    fn lists_of_vlans_are_kept_together() {
        for (before, typed, expected) in [
            (
                "ip dhcp snooping vlan 10,20",
                "ip dhcp snooping vlan 30",
                &["ip dhcp snooping vlan 10,20,30"][..],
            ),
            (
                "ip dhcp snooping vlan 10-12",
                "no ip dhcp snooping vlan 11",
                &["ip dhcp snooping vlan 10,12"],
            ),
            ("ip dhcp snooping vlan 10", "no ip dhcp snooping vlan 10", &[]),
            (
                "spanning-tree vlan 10,20 priority 8192\nspanning-tree vlan 30 priority 4096",
                "spanning-tree vlan 20 priority 4096",
                &["spanning-tree vlan 10 priority 8192", "spanning-tree vlan 20,30 priority 4096"],
            ),
            (
                "spanning-tree vlan 10,20 priority 8192",
                "no spanning-tree vlan 10 priority",
                &["spanning-tree vlan 20 priority 8192"],
            ),
            (
                "interface Te1/1/1",
                "interface Te1/1/1\n switchport trunk allowed vlan remove 4-4094",
                &["interface Te1/1/1", " switchport trunk allowed vlan 1-3"],
            ),
            (
                "interface Te1/1/1\n switchport trunk allowed vlan 5",
                "interface Te1/1/1\n switchport trunk allowed vlan except 3-4094",
                &["interface Te1/1/1", " switchport trunk allowed vlan 1,2"],
            ),
        ] {
            assert_eq!(after(before, typed), expected, "{typed}");
        }
        // The way back touches only the VLANs that moved, so no other elects a new root.
        let before = cfg("spanning-tree vlan 10,20 priority 8192\n");
        let now = before.apply(&["spanning-tree vlan 20,30 priority 4096"]);
        let back = now.transition(&before).unwrap();
        assert_eq!(
            back,
            ["no spanning-tree vlan 30 priority", "spanning-tree vlan 10,20 priority 8192"]
        );
        assert!(now.apply(&back).diff(&before).is_empty());
    }

    #[test]
    fn what_a_device_shows_is_recognized_as_what_was_typed() {
        for (typed, shown) in [
            ("spanning-tree portfast", "spanning-tree portfast edge"),
            (
                "spanning-tree portfast bpduguard default",
                "spanning-tree portfast edge bpduguard default",
            ),
            ("exec-timeout 5", "exec-timeout 5 0"),
            ("clock timezone CET 1", "clock timezone CET 1 0"),
            ("logging 10.0.0.1", "logging host 10.0.0.1"),
            ("logging buffered 64000 debugging", "logging buffered 64000"),
            ("snmp-server community Net ro 10", "snmp-server community Net RO 10"),
            (
                "snmp-server host 10.0.0.1 traps version 2c Net",
                "snmp-server host 10.0.0.1 version 2c Net",
            ),
            ("transport input ssh telnet", "transport input telnet ssh"),
            ("storm-control broadcast level 1", "storm-control broadcast level 1.00"),
            ("ip domain-name example.net", "ip domain name example.net"),
            ("no ip domain-lookup", "no ip domain lookup"),
            ("ip address 10.0.0.1 255.255.255.0", "ip address 10.0.0.1/24"),
            ("ip route 10.0.0.0 255.0.0.0 10.1.1.1 name X", "ip route 10.0.0.0/8 10.1.1.1 name X"),
            ("ip prefix-list P permit 10.0.0.0/8", "ip prefix-list P seq 5 permit 10.0.0.0/8"),
            ("permit tcp any any eq 23", "10 permit tcp any any eq telnet"),
            (
                "access-list 101 permit udp any any eq 161",
                "access-list 101 permit udp any any eq snmp",
            ),
            ("permit host 10.0.0.1", "20 permit 10.0.0.1"),
            ("authentication port-control auto", "access-session port-control auto"),
            ("ip dhcp snooping vlan 10,11,12", "ip dhcp snooping vlan 10-12"),
            ("switchport trunk allowed vlan 10,11,12", "switchport trunk allowed vlan 10-12"),
            ("switchport trunk allowed vlan all", "switchport trunk allowed vlan 1-4094"),
            ("switchport trunk allowed vlan 20,5-9,8-11", "switchport trunk allowed vlan 5-11,20"),
            ("spanning-tree vlan 1,2 priority 0", "spanning-tree vlan 1-2 priority 0"),
        ] {
            assert_eq!(plain(typed), plain(shown), "{typed}");
        }
        for (one, other) in [
            ("description Desk", "description desk"),
            ("snmp-server community Net RO", "snmp-server community net RO"),
            ("permit tcp any any eq 23", "permit tcp any any eq 22"),
            ("spanning-tree portfast", "spanning-tree portfast trunk"),
            ("exec-timeout 5", "exec-timeout 5 30"),
            ("switchport trunk allowed vlan 10-12", "switchport trunk allowed vlan 10,12"),
            ("ip dhcp snooping vlan 10", "ip dhcp snooping vlan 11"),
        ] {
            assert_ne!(plain(one), plain(other), "{one}");
        }
    }

    #[test]
    fn a_setting_is_removed_the_way_the_device_wants_it() {
        for (line, command) in [
            ("description Printer 4", "no description"),
            ("username ann privilege 15 secret 9 $9$x", "no username ann"),
            ("ntp server 10.0.0.1 prefer", "no ntp server 10.0.0.1"),
            ("service-policy input MARK", "no service-policy input MARK"),
            ("ip access-group MGMT in", "no ip access-group MGMT in"),
            ("aaa authentication login default local", "no aaa authentication login default local"),
            ("ip route 0.0.0.0 0.0.0.0 10.0.0.1 250", "no ip route 0.0.0.0 0.0.0.0 10.0.0.1 250"),
            ("login local", "default login"),
            ("exec-timeout 0 0", "exec-timeout 10 0"),
            ("ip helper-address 10.0.0.1", "no ip helper-address 10.0.0.1"),
            ("no cdp enable", "cdp enable"),
        ] {
            assert_eq!(negate(line, OsFamily::IosXe).as_deref(), Some(command), "{line}");
        }
        for neutral in [
            "no shutdown",
            "speed auto",
            "switchport access vlan 1",
            "exec-timeout 10",
            "authentication host-mode single-host",
            "access-session host-mode multi-auth",
        ] {
            assert_eq!(negate(neutral, OsFamily::IosXe), None, "{neutral}");
        }
        for set in ["authentication host-mode multi-auth", "access-session host-mode single-host"] {
            assert!(negate(set, OsFamily::IosXe).is_some(), "{set}");
        }
        assert_eq!(negate("exec-timeout 5", OsFamily::NxOs).as_deref(), Some("exec-timeout 0"));
    }

    #[test]
    fn configurations_are_read_the_way_devices_wrap_and_split_them() {
        let c = cfg(
            "interface Te1/1/1\n switchport trunk allowed vlan 1,3,5\n switchport trunk allowed vlan add 7,9\n switchport mode trunk\n!\n\
             aaa accounting exec default\n action-type start-stop\n group tacacs+\n!\n\
             ip name-server 10.0.0.1 10.0.0.2\n",
        );
        let lines: Vec<String> = c.render().lines().map(str::to_string).collect();
        assert_eq!(
            lines,
            [
                "interface Te1/1/1",
                " switchport trunk allowed vlan 1,3,5,7,9",
                " switchport mode trunk",
                "aaa accounting exec default start-stop group tacacs+",
                "ip name-server 10.0.0.1",
                "ip name-server 10.0.0.2",
            ]
        );
    }

    #[test]
    fn a_long_list_is_entered_in_parts() {
        let list = |from: u16, to: u16| {
            (from..to).step_by(2).map(|v| v.to_string()).collect::<Vec<_>>().join(",")
        };
        let long = format!(" switchport trunk allowed vlan {}", list(100, 700));
        let parts = fitted(&long);
        assert!(parts.len() > 1 && parts.iter().all(|p| p.len() <= 220), "{parts:?}");
        assert!(parts[0].starts_with(" switchport trunk allowed vlan 100,"));
        assert!(parts[1..].iter().all(|p| p.starts_with(" switchport trunk allowed vlan add ")));
        let whole = cfg("").apply(&["interface Te1/1/1", &long]);
        let entered = [&["interface Te1/1/1".to_string()][..], &parts].concat();
        assert_eq!(cfg("").apply(&entered), whole);
        assert_eq!(fitted(" description X"), [" description X"]);
    }
}
