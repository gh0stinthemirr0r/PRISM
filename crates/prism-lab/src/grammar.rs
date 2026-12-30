//! Abbreviations and validity, the way a Cisco CLI treats them.

use prism_core::ifname::IfName;
use prism_core::model::OsFamily;

/// Exec commands. `<w>` is one word, `<t>` the rest of the line, `<if>` an interface.
pub const EXEC: &[&str] = &[
    "show running-config",
    "show running-config interface <if>",
    "show startup-config",
    "show version",
    "show interfaces",
    "show interfaces status",
    "show interfaces status err-disabled",
    "show interfaces switchport",
    "show interfaces <if>",
    "show interfaces <if> status",
    "show interfaces <if> switchport",
    "show ip interface brief",
    "show vlan",
    "show vlan brief",
    "show etherchannel summary",
    "show port-channel summary",
    "show cdp neighbors",
    "show cdp neighbors detail",
    "show lldp neighbors",
    "show lldp neighbors detail",
    "show mac address-table",
    "show mac address-table interface <if>",
    "show power inline",
    "show power inline <if>",
    "show authentication sessions",
    "show access-session",
    "show spanning-tree",
    "show switch",
    "show inventory",
    "show logging",
    "show clock",
    "show users",
    "show privilege",
    "ping <w>",
    "terminal length <w>",
    "terminal width <w>",
    "terminal monitor",
    "configure terminal",
    "write memory",
    "write",
    "copy running-config startup-config",
    "enable",
    "disable",
    "exit",
    "logout",
    "end",
];

/// The modes of configuration, as far as they have commands of their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Global,
    Interface,
    Line,
    Vlan,
    /// A class inside a policy.
    Class,
    /// An address family inside a routing process.
    Family,
    /// Steps of a control policy, which only have numbered lines.
    Steps,
    /// Access lists, policies, servers and everything else.
    Other,
}

impl Place {
    /// The mode that a section header leads to.
    pub fn of(section: Option<&str>) -> Self {
        let Some(header) = section else { return Self::Global };
        match header.split(' ').next().unwrap_or_default() {
            "interface" | "template" => Self::Interface,
            "line" => Self::Line,
            "vlan" => Self::Vlan,
            "class" => Self::Class,
            "address-family" => Self::Family,
            "event" => Self::Steps,
            n if n.parse::<u32>().is_ok() => Self::Steps,
            _ => Self::Other,
        }
    }
}

/// Configuration commands people abbreviate most.
const CONFIG: &[(Place, &str)] = &[
    (Place::Global, "interface range <t>"),
    (Place::Global, "interface <if>"),
    (Place::Global, "hostname <w>"),
    (Place::Global, "vlan <w>"),
    (Place::Global, "line vty <w> <w>"),
    (Place::Global, "line vty <w>"),
    (Place::Global, "line vty"),
    (Place::Global, "line console <w>"),
    (Place::Global, "logging host <w>"),
    (Place::Interface, "description <t>"),
    (Place::Interface, "shutdown"),
    (Place::Interface, "switchport mode access"),
    (Place::Interface, "switchport mode trunk"),
    (Place::Interface, "switchport access vlan <w>"),
    (Place::Interface, "switchport voice vlan <w>"),
    (Place::Interface, "switchport trunk native vlan <w>"),
    (Place::Interface, "switchport trunk allowed vlan add <w>"),
    (Place::Interface, "switchport trunk allowed vlan remove <w>"),
    (Place::Interface, "switchport trunk allowed vlan <w>"),
    (Place::Interface, "switchport trunk allowed vlan"),
    (Place::Interface, "switchport"),
    (Place::Interface, "spanning-tree portfast"),
    (Place::Interface, "spanning-tree bpduguard enable"),
    (Place::Interface, "speed <w>"),
    (Place::Interface, "duplex <w>"),
    (Place::Line, "transport input <t>"),
    (Place::Line, "exec-timeout <w> <w>"),
    (Place::Line, "exec-timeout"),
    (Place::Line, "logging synchronous"),
    (Place::Line, "login local"),
    (Place::Vlan, "name <w>"),
];

/// Commands of every mode.
const ALWAYS: &[&str] = &["exit", "end"];

const GLOBAL_WORDS: &[&str] = &[
    "aaa",
    "access-list",
    "access-session",
    "archive",
    "arp",
    "authentication",
    "banner",
    "cdp",
    "class-map",
    "clock",
    "crypto",
    "device-tracking",
    "dot1x",
    "enable",
    "errdisable",
    "feature",
    "hostname",
    "interface",
    "ip",
    "ipv6",
    "key",
    "lacp",
    "license",
    "line",
    "lldp",
    "logging",
    "login",
    "mac",
    "monitor",
    "ntp",
    "policy-map",
    "power",
    "privilege",
    "radius",
    "route-map",
    "router",
    "service",
    "snmp-server",
    "spanning-tree",
    "switch",
    "tacacs",
    "tacacs-server",
    "template",
    "track",
    "udld",
    "username",
    "version",
    "vlan",
    "vrf",
    "vstack",
    "vtp",
];

/// What an interface knows. `$` stands for the end of the line.
const INTERFACE: &[&str] = &[
    "access-session closed",
    "access-session control-direction",
    "access-session host-mode",
    "access-session port-control",
    "arp timeout",
    "authentication control-direction",
    "authentication event",
    "authentication host-mode",
    "authentication open",
    "authentication order",
    "authentication periodic",
    "authentication port-control",
    "authentication priority",
    "authentication timer",
    "authentication violation",
    "auto qos",
    "bandwidth",
    "cdp enable",
    "channel-group",
    "channel-protocol",
    "delay",
    "description",
    "device-tracking $",
    "device-tracking attach-policy",
    "dot1x max-reauth-req",
    "dot1x pae",
    "dot1x timeout",
    "duplex",
    "encapsulation",
    "flowcontrol",
    "ip access-group",
    "ip address",
    "ip arp inspection limit",
    "ip arp inspection trust",
    "ip dhcp snooping limit",
    "ip dhcp snooping trust",
    "ip helper-address",
    "ip proxy-arp",
    "ip redirects",
    "ip unreachables",
    "ip verify source",
    "ip vrf forwarding",
    "ipv6 address",
    "ipv6 enable",
    "keepalive",
    "lacp port-priority",
    "lacp rate",
    "lldp receive",
    "lldp transmit",
    "load-interval",
    "logging event",
    "mab",
    "mdix",
    "media-type",
    "mtu",
    "negotiation",
    "power inline",
    "service instance",
    "service-policy",
    "shutdown",
    "snmp trap",
    "source template",
    "spanning-tree bpdufilter",
    "spanning-tree bpduguard",
    "spanning-tree cost",
    "spanning-tree guard",
    "spanning-tree link-type",
    "spanning-tree port type",
    "spanning-tree port-priority",
    "spanning-tree portfast $",
    "spanning-tree portfast disable",
    "spanning-tree portfast edge $",
    "spanning-tree portfast trunk",
    "speed",
    "storm-control",
    "switchport",
    "udld port",
    "vpc",
    "vrf forwarding",
    "vrf member",
];

const LINE: &[&str] = &[
    "absolute-timeout",
    "access-class",
    "authorization",
    "autocommand",
    "exec",
    "exec-timeout",
    "history",
    "international",
    "length",
    "location",
    "logging synchronous",
    "login $",
    "login authentication",
    "login local",
    "monitor $",
    "password",
    "privilege level",
    "rotary",
    "session-limit",
    "session-timeout",
    "speed",
    "stopbits",
    "transport",
    "width",
];

const VLAN: &[&str] = &["mtu", "name", "private-vlan", "remote-span", "shutdown", "state"];

const CLASS: &[&str] =
    &["bandwidth", "police", "priority", "queue-limit", "service-policy", "set", "shape", "trust"];

const FAMILY: &[&str] = &["maximum-paths", "neighbor", "network", "redistribute"];

const OTHER: &[&str] = &[
    "address",
    "address-family",
    "area",
    "authenticate",
    "bandwidth",
    "class",
    "client",
    "deny",
    "description",
    "enrollment",
    "event",
    "key",
    "key-string",
    "log",
    "match",
    "maximum-paths",
    "neighbor",
    "network",
    "passive-interface",
    "permit",
    "police",
    "priority",
    "redistribute",
    "remark",
    "revocation-check",
    "router-id",
    "server",
    "service-policy",
    "set",
    "shape",
    "source",
    "subject-name",
    "terminate",
    "timeout",
];

/// Lines that lead into a mode of their own, on their own or inside a section.
const OPENS: &[&str] = &[
    "aaa group server",
    "archive",
    "class-map",
    "crypto pki certificate chain",
    "crypto pki trustpoint",
    "interface",
    "ip access-list",
    "ip dhcp pool",
    "ip vrf",
    "ipv6 access-list",
    "key chain",
    "line",
    "policy-map",
    "radius server",
    "route-map",
    "router",
    "spanning-tree mst configuration",
    "tacacs server",
    "template",
    "vrf context",
    "vrf definition",
];

const NESTED: &[(&str, &str)] = &[
    ("archive", "log config"),
    ("interface", "service instance"),
    ("key chain", "key"),
    ("policy-map", "class"),
    ("policy-map type control", "event"),
    ("router", "address-family"),
    ("vrf definition", "address-family"),
];

fn patterns(place: Place) -> impl Iterator<Item = &'static str> {
    let own = CONFIG.iter().filter(move |(p, _)| *p == place).map(|(_, p)| *p);
    own.chain(ALWAYS.iter().copied())
}

/// Whether `line` begins with the words of `phrase`.
fn begins(line: &str, phrase: &str) -> bool {
    let mut words = line.split_whitespace();
    phrase.split(' ').all(|p| match words.next() {
        Some(w) => w.eq_ignore_ascii_case(p),
        None => p == "$",
    })
}

fn listed(line: &str, table: &[&str]) -> bool {
    table.iter().any(|p| begins(line, p))
}

/// Whether the device enters a mode when it takes `line` in `section`.
pub fn enters(section: Option<&str>, line: &str) -> bool {
    let Some(section) = section else {
        let list = line
            .strip_prefix("vlan ")
            .is_some_and(|v| v.chars().all(|c| c.is_ascii_digit() || c == ',' || c == '-'));
        return list || listed(line, OPENS);
    };
    let numbered = line.split_once(' ').filter(|(n, _)| n.parse::<u32>().is_ok());
    NESTED.iter().any(|(outer, inner)| begins(section, outer) && begins(line, inner))
        || begins(section, "event") && numbered.is_some_and(|(_, rest)| begins(rest, "class"))
}

fn matches(line: &str, pattern: &str) -> Option<String> {
    let words: Vec<&str> = line.split_whitespace().collect();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    for p in pattern.split(' ') {
        let w = *words.get(i)?;
        match p {
            "<w>" => out.push(w.into()),
            "<t>" => {
                // Text keeps its spaces.
                let from = w.as_ptr() as usize - line.as_ptr() as usize;
                out.push(line[from..].trim_end().into());
                i = words.len();
                continue;
            }
            "<if>" => {
                // `gi 1/0/1` and `gi1/0/1` are the same.
                if let Some(name) = IfName::parse(w) {
                    out.push(name.to_string());
                } else {
                    let joined = format!("{w}{}", words.get(i + 1)?);
                    out.push(IfName::parse(&joined)?.to_string());
                    i += 1;
                }
            }
            key => {
                // `conf t` is fine, but a lone first letter is always ambiguous.
                let lower = w.to_ascii_lowercase();
                if !key.starts_with(&lower) || (i == 0 && lower.len() < 2) {
                    return None;
                }
                out.push(key.into());
            }
        }
        i += 1;
    }
    (i == words.len()).then(|| out.join(" "))
}

/// Expand an exec command, or `None` when the device would not know it.
pub fn exec(line: &str, os: OsFamily) -> Option<String> {
    let full = EXEC.iter().find_map(|p| matches(line, p))?;
    let nx = os == OsFamily::NxOs;
    let unsupported = if nx {
        [
            "show power inline",
            "show authentication",
            "show access-session",
            "show switch",
            "show etherchannel",
            "write",
        ]
        .iter()
        .any(|p| full.starts_with(p))
    } else {
        full.starts_with("show port-channel")
            || (os == OsFamily::Ios && full.starts_with("show access-session"))
    };
    (!unsupported).then_some(full)
}

/// Expand a configuration line, or `None` when `place` does not know it. With `loosely`, a
/// first word that only one command begins with is enough.
pub fn config(line: &str, os: OsFamily, place: Place, loosely: bool) -> Option<String> {
    let line = line.trim();
    for prefix in ["no ", "default "] {
        if let Some(rest) = line.strip_prefix(prefix) {
            return config(rest, os, place, loosely).map(|c| format!("{prefix}{c}"));
        }
    }
    if let Some(full) = patterns(place).find_map(|p| matches(line, p)) {
        return valid_values(&full).then_some(full);
    }
    let own = match place {
        Place::Global => GLOBAL_WORDS,
        Place::Interface => INTERFACE,
        Place::Line => LINE,
        Place::Vlan => VLAN,
        Place::Class => CLASS,
        Place::Family => FAMILY,
        Place::Steps => &[],
        Place::Other => OTHER,
    };
    let (first, rest) = line.split_once(' ').unwrap_or((line, ""));
    let first = first.to_ascii_lowercase();
    let mut line = format!("{first} {rest}").trim_end().to_string();
    if loosely {
        let firsts = own.iter().filter_map(|p| p.split(' ').next());
        let mut hits: Vec<&str> = firsts.filter(|w| w.starts_with(&first)).collect();
        hits.dedup();
        let [only] = hits[..] else { return None };
        line = format!("{only} {rest}").trim_end().to_string();
    }
    let numbered =
        matches!(place, Place::Other | Place::Steps) && first.chars().all(|c| c.is_ascii_digit());
    // What only makes sense on a port or a line is no command for the whole device.
    let astray = place == Place::Global && (listed(&line, INTERFACE) || listed(&line, LINE));
    if !(numbered || listed(&line, own)) || astray {
        return None;
    }
    let lower = line.to_ascii_lowercase();
    let refused = match os {
        // Identity-based networking 2.0 does not exist on this release.
        OsFamily::Ios => {
            ["access-session", "service-policy type control", "source template", "template "]
                .iter()
                .any(|p| lower.starts_with(p))
        }
        OsFamily::NxOs => {
            [
                "access-session",
                "authentication",
                "mab",
                "dot1x",
                "power",
                "vstack",
                "service ",
                "aaa new-model",
            ]
            .iter()
            .any(|p| lower.starts_with(p))
                || lower == "ip ssh version 2"
        }
        _ => false,
    };
    (!refused && valid_values(&line)).then_some(line)
}

fn valid_values(line: &str) -> bool {
    let vlan = |prefix: &str| {
        line.strip_prefix(prefix).is_none_or(|v| {
            v.trim() == "none" || v.trim().parse::<u16>().is_ok_and(|n| (1..=4094).contains(&n))
        })
    };
    vlan("switchport access vlan ")
        && vlan("switchport trunk native vlan ")
        && line.strip_prefix("switchport voice vlan ").is_none_or(|v| {
            matches!(v, "dot1p" | "none" | "untagged")
                || v.parse::<u16>().is_ok_and(|n| (1..=4094).contains(&n))
        })
}

/// What can follow `line`, for `?` and Tab. `None` is exec mode.
pub fn complete(line: &str, place: Option<Place>) -> Vec<String> {
    let words: Vec<&str> = line.split_whitespace().collect();
    let fresh = line.is_empty() || line.ends_with(' ');
    let (done, partial) = match words.split_last() {
        Some((last, rest)) if !fresh => (rest, *last),
        _ => (&words[..], ""),
    };
    let mut out: Vec<String> = Vec::new();
    let patterns: Vec<&str> = match place {
        Some(place) => patterns(place).collect(),
        None => EXEC.to_vec(),
    };
    for pattern in patterns {
        let keys: Vec<&str> = pattern.split(' ').collect();
        let agrees = keys.len() > done.len()
            && done
                .iter()
                .zip(&keys)
                .all(|(w, k)| k.starts_with('<') || k.starts_with(&w.to_ascii_lowercase()));
        if agrees && keys[done.len()].starts_with(&partial.to_ascii_lowercase()) {
            out.push(keys[done.len()].to_string());
        }
    }
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abbreviations_expand_like_ios() {
        let e = |s| exec(s, OsFamily::IosXe);
        assert_eq!(e("sh ru").as_deref(), Some("show running-config"));
        assert_eq!(e("sh int st").as_deref(), Some("show interfaces status"));
        assert_eq!(e("sh int st err").as_deref(), Some("show interfaces status err-disabled"));
        assert_eq!(
            e("sh run int gi1/0/3").as_deref(),
            Some("show running-config interface GigabitEthernet1/0/3")
        );
        assert_eq!(e("sh int gi 1/0/3").as_deref(), Some("show interfaces GigabitEthernet1/0/3"));
        assert_eq!(e("conf t").as_deref(), Some("configure terminal"));
        assert_eq!(e("wr mem").as_deref(), Some("write memory"));
        assert_eq!(e("wr").as_deref(), Some("write"));
        assert_eq!(e("frobnicate"), None);
        assert_eq!(exec("show power inline", OsFamily::NxOs), None);

        let c = |s| config(s, OsFamily::IosXe, Place::Interface, false);
        assert_eq!(c("sw acc vl 20").as_deref(), Some("switchport access vlan 20"));
        assert_eq!(c("no sh").as_deref(), Some("no shutdown"));
        assert_eq!(c("switchport access vlan 9999"), None);
        assert_eq!(c("access-session closed").as_deref(), Some("access-session closed"));
        assert_eq!(config("access-session closed", OsFamily::Ios, Place::Interface, false), None);
        let g = |s| config(s, OsFamily::IosXe, Place::Global, true);
        assert_eq!(g("int gi1/0/1").as_deref(), Some("interface GigabitEthernet1/0/1"));
        assert_eq!(g("snmp-s community x RO").as_deref(), Some("snmp-server community x RO"));
        for astray in ["mab", "shutdown", "spanning-tree portfast", "ip address dhcp", "s x"] {
            assert_eq!(g(astray), None, "{astray} means nothing to the whole device");
        }
        assert!(g("spanning-tree portfast default").is_some());
    }

    #[test]
    fn help_lists_what_can_come_next() {
        assert!(complete("show int", None).contains(&"interfaces".to_string()));
        assert!(complete("show interfaces ", None).contains(&"status".to_string()));
        assert!(complete("zz", None).is_empty());
    }
}
