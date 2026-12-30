//! Parsers for `show` output on IOS, IOS XE and NX-OS.
//!
//! Every parser takes text and returns what it understood. Lines it does not
//! recognize are skipped, never guessed at, and none of them can panic on
//! malformed input (see the fuzz property at the bottom).

use regex::Regex;
use std::sync::LazyLock;

use crate::ifname::IfName;
use crate::model::*;

macro_rules! re {
    ($name:ident, $pattern:expr) => {
        static $name: LazyLock<Regex> =
            LazyLock::new(|| Regex::new($pattern).expect("static pattern is valid"));
    };
}

// ───────────────────────────── refusals ─────────────────────────────────────

/// Why a device refused a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The platform has no such command.
    Unsupported(String),
    /// AAA or RBAC denied it.
    Unauthorized(String),
    /// It ran and reported an error.
    Error(String),
}

impl Refusal {
    pub fn message(&self) -> &str {
        match self {
            Self::Unsupported(m) | Self::Unauthorized(m) | Self::Error(m) => m,
        }
    }
}

/// Detect a refusal in command output. v1 treated any output as success, so an
/// `% Invalid input` counted as a passing check.
pub fn refusal(output: &str) -> Option<Refusal> {
    for line in output.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let lower = line.to_ascii_lowercase();
        if lower.contains("authorization failed")
            || lower.contains("permission denied for the role")
            || lower.starts_with("% access denied")
        {
            return Some(Refusal::Unauthorized(line.into()));
        }
        if lower.starts_with("% invalid")
            || lower.starts_with("% incomplete")
            || lower.starts_with("% ambiguous")
            || lower.starts_with("% unknown command")
            || lower.starts_with("% unrecognized")
            || lower.starts_with("syntax error while parsing")
        {
            return Some(Refusal::Unsupported(line.into()));
        }
        if let Some(rest) = line.strip_prefix('%') {
            // `%LINK-3-UPDOWN` is a syslog message, not a refusal. `% CDP is not
            // enabled` and similar are statements of fact.
            let syslog = !rest.starts_with(' ');
            let benign = lower.contains("not enabled")
                || lower.contains("no entries")
                || lower.starts_with("% generating")
                || lower.starts_with("% warning")
                || lower.starts_with("%warning")
                || lower.starts_with("% portfast")
                || lower.starts_with("%portfast")
                || lower.starts_with("% access vlan does not exist");
            if !syslog && !benign {
                return Some(Refusal::Error(line.into()));
            }
        }
        if lower.starts_with("error:") {
            return Some(Refusal::Error(line.into()));
        }
    }
    None
}

/// Why a line about to be typed into a terminal deserves a second look, if it does.
/// Terminals are for people, so this warns where [`crate::change::forbidden`] refuses.
pub fn danger(line: &str) -> Option<&'static str> {
    let l = line.trim().to_ascii_lowercase();
    let l = l.strip_prefix("do ").unwrap_or(&l);
    let words: Vec<&str> = l.split_whitespace().collect();
    let first = *words.first()?;
    let second = words.get(1).copied().unwrap_or("");
    let is = |word: &str, min: usize| first.len() >= min && word.starts_with(first);
    Some(match () {
        () if is("reload", 3) => "Restarts the device",
        () if is("write", 2) && second.starts_with("er") => "Erases the startup configuration",
        () if is("erase", 2) => "Erases storage",
        () if is("delete", 3) || is("format", 4) || is("squeeze", 2) => {
            "Deletes files on the device"
        }
        () if first == "debug" || (is("debug", 3) && first != "de") => {
            "Can overload the device while it runs"
        }
        () if is("clear", 3) && !second.starts_with("co") => {
            "Drops learned state, which can interrupt traffic"
        }
        () if is("redundancy", 4) => "Can switch over to the standby supervisor",
        () if l.starts_with("configure replace")
            || (is("copy", 3) && l.contains("running") && !second.starts_with("run")) =>
        {
            "Changes the running configuration as a whole"
        }
        () if l.starts_with("crypto key") => "Replaces the keys SSH depends on",
        () if l.starts_with("default interface") => "Clears everything configured on the interface",
        () if first == "no"
            && [
                "vlan",
                "interface",
                "router",
                "aaa",
                "username",
                "ip routing",
                "spanning-tree",
            ]
            .iter()
            .any(|p| l[2..].trim_start().starts_with(p)) =>
        {
            "Removes configuration that other things depend on"
        }
        () if first == "shutdown" || first == "shut" => "Takes the interface down",
        () if l.starts_with("switchport trunk allowed vlan ")
            && l[30..].trim_start().starts_with(|c: char| c.is_ascii_digit()) =>
        {
            "Replaces the whole VLAN list. Use \"add\" to extend it"
        }
        () if l.starts_with("vtp ") => "Can change the VLANs of every switch in the domain",
        () => return None,
    })
}

// ───────────────────────────── scalars ──────────────────────────────────────

/// `never`, `00:01:02`, `1d02h`, `3w2d`, `1y12w`, `12week(s) 3day(s)`.
pub fn parse_age(text: &str) -> Option<Age> {
    let t = text.trim().trim_end_matches(',');
    if t.eq_ignore_ascii_case("never") {
        return Some(Age::Never);
    }
    let clock: Vec<&str> = t.split(':').collect();
    if clock.len() == 3
        && let [Ok(h), Ok(m), Ok(s)] = [clock[0], clock[1], clock[2]].map(str::parse::<u64>)
    {
        return Some(Age::Ago(h * 3600 + m * 60 + s));
    }
    parse_units(t).map(Age::Ago)
}

/// Sum of `<number><unit>` pairs: `3w2d`, `1 year, 12 weeks`, `412 day(s), 3 hour(s)`.
pub fn parse_units(text: &str) -> Option<u64> {
    re!(
        UNITS,
        r"(?i)(\d+)\s*(years?|y|weeks?|w|days?|d|hours?|h|minutes?|m|seconds?|s)(?:\(s\))?\b?"
    );
    let mut total = 0u64;
    let mut found = false;
    for c in UNITS.captures_iter(text) {
        let n: u64 = c[1].parse().ok()?;
        let unit = match c[2].to_ascii_lowercase().as_bytes()[0] {
            b'y' => 365 * 86_400,
            b'w' => 7 * 86_400,
            b'd' => 86_400,
            b'h' => 3_600,
            b'm' => 60,
            _ => 1,
        };
        total = total.checked_add(n.checked_mul(unit)?)?;
        found = true;
    }
    found.then_some(total)
}

/// `1000Mb/s`, `10 Gb/s`, `a-1000`, `25G`, `2.5G`, `100`.
pub fn parse_speed(text: &str) -> Option<u32> {
    re!(SPEED, r"(?i)^(?:a-)?(\d+(?:\.\d+)?)\s*(g|m|gb/s|mb/s|gbps|mbps)?$");
    let c = SPEED.captures(text.trim())?;
    let n: f64 = c[1].parse().ok()?;
    let giga = c.get(2).is_some_and(|u| u.as_str().to_ascii_lowercase().starts_with('g'));
    let mbps = if giga { n * 1000.0 } else { n };
    (mbps > 0.0 && mbps <= 1_600_000.0).then_some(mbps.round() as u32)
}

fn parse_duplex(text: &str) -> Option<Duplex> {
    let t = text.trim().to_ascii_lowercase();
    if t.contains("full") {
        Some(Duplex::Full)
    } else if t.contains("half") {
        Some(Duplex::Half)
    } else if t.contains("auto") {
        Some(Duplex::Auto)
    } else {
        None
    }
}

fn normalize_mac(text: &str) -> Option<String> {
    let hex: String = text.chars().filter(char::is_ascii_hexdigit).collect();
    (hex.len() == 12).then(|| {
        let h = hex.to_ascii_lowercase();
        format!("{}.{}.{}", &h[0..4], &h[4..8], &h[8..12])
    })
}

/// Any common MAC notation to Cisco dotted form; `None` if it is not a MAC.
pub fn canonical_mac(text: &str) -> Option<String> {
    let ok = text.chars().all(|c| c.is_ascii_hexdigit() || matches!(c, '.' | ':' | '-'));
    ok.then(|| normalize_mac(text)).flatten()
}

// ─────────────────────────── show version ───────────────────────────────────

pub fn parse_version(text: &str) -> DeviceFacts {
    re!(NX, r"(?i)nexus operating system|nx-os");
    re!(XE, r"(?i)ios[ -]xe|_iosxe");
    re!(IOS, r"(?i)cisco (?:ios|internetwork operating system) software");
    re!(NX_VERSION, r"(?m)^\s*(?:NXOS|system):\s+version\s+(\S+)");
    re!(XE_VERSION, r"(?i)IOS XE Software, Version\s+(\S+)");
    re!(IOS_VERSION, r"(?i)Version\s+([^\s,]+)");
    re!(UPTIME, r"(?m)^\s*(\S+) uptime is (.+)$");
    re!(NX_UPTIME, r"(?m)^\s*Kernel uptime is (.+)$");
    re!(IMAGE, r#"(?m)System image file is "([^"]+)""#);
    re!(NX_IMAGE, r"(?mi)^\s*NXOS image file is:\s+(\S+)");
    re!(MODEL_NUMBER, r"(?mi)^Model Number\s*:\s*(\S+)");
    re!(PROCESSOR, r"(?mi)^cisco\s+(\S+)\s+\([^)]*\).*(?:processor|memory)");
    re!(NX_CHASSIS, r"(?mi)^\s*cisco\s+Nexus\S*\s+(\S+)\s+chassis");
    re!(SERIAL, r"(?mi)^System Serial Number\s*:\s*(\S+)");
    re!(BOARD, r"(?mi)^\s*Processor board ID\s+(\S+)");
    re!(NX_NAME, r"(?m)^\s*Device name:\s+(\S+)");
    re!(RELOAD, r"(?mi)^\s*(?:Last reload reason|Reason):\s*(.+)$");

    let first = |r: &Regex| r.captures(text).map(|c| c[1].trim().to_string());
    let mut facts = DeviceFacts {
        os: if NX.is_match(text) {
            OsFamily::NxOs
        } else if XE.is_match(text) {
            OsFamily::IosXe
        } else if IOS.is_match(text) {
            OsFamily::Ios
        } else {
            OsFamily::Unknown
        },
        reload_reason: first(&RELOAD),
        ..DeviceFacts::default()
    };

    if facts.os == OsFamily::NxOs {
        facts.version = first(&NX_VERSION);
        facts.model = first(&NX_CHASSIS).map(|m| {
            // `show version` prints `C93180YC-FX`; the orderable PID has an N9K- prefix.
            if m.starts_with('C') { format!("N9K-{m}") } else { m }
        });
        facts.serial = first(&BOARD);
        facts.hostname = first(&NX_NAME).unwrap_or_default();
        facts.image = first(&NX_IMAGE);
        facts.uptime_secs = NX_UPTIME.captures(text).and_then(|c| parse_units(&c[1]));
    } else {
        facts.version = first(&XE_VERSION).or_else(|| first(&IOS_VERSION));
        facts.model = first(&MODEL_NUMBER).or_else(|| first(&PROCESSOR));
        facts.serial = first(&SERIAL).or_else(|| first(&BOARD));
        facts.image = first(&IMAGE);
        if let Some(c) = UPTIME.captures(text) {
            facts.hostname = c[1].to_string();
            facts.uptime_secs = parse_units(&c[2]);
        }
    }
    facts
}

// ────────────────────────── show interfaces ─────────────────────────────────

/// The operating system that wrote a configuration, for files that come without `show version`.
pub fn os_of_config(text: &str) -> OsFamily {
    re!(
        NX,
        r"(?m)^(?:feature |vdc |switchname |install feature-set |.* role network-(?:admin|operator)$)"
    );
    re!(
        XE,
        r"(?m)^(?:version (?:1[67]|2\d)\.|platform |license boot level |device-tracking policy )"
    );
    re!(CLASSIC, r"(?m)^version 1[0-5]\.");
    if NX.is_match(text) {
        OsFamily::NxOs
    } else if XE.is_match(text) {
        OsFamily::IosXe
    } else if CLASSIC.is_match(text) {
        OsFamily::Ios
    } else {
        OsFamily::Unknown
    }
}

/// Parse `show interfaces` (IOS/IOS XE) or `show interface` (NX-OS).
pub fn parse_interfaces(text: &str) -> Vec<PortFacts> {
    re!(HEAD, r"^(\S+) is (administratively down|up|down)\b(.*)$");
    re!(PAREN, r"\(([^)]*)\)");
    re!(ADDRESS, r"(?i)address(?: is|:)\s+([0-9a-f]{4}\.[0-9a-f]{4}\.[0-9a-f]{4})");
    re!(MTU, r"^MTU (\d+) bytes");
    re!(LINK, r"(?i)^(full|half|auto)-duplex, (\S+(?: [GM]b/s)?)(?:, .*?media type is (.+))?$");
    re!(LAST_IO, r"^Last input ([^,]+), output ([^,]+)");
    re!(FLAP, r"^Last link flapped (.+)$");
    re!(DROPS, r"Total output drops: (\d+)");
    re!(RATE, r"(input|output) rate (\d+) bits/sec");
    re!(IN_PACKETS, r"^(\d+) (?:packets input|input packets),?\s+(\d+) bytes");
    re!(OUT_PACKETS, r"^(\d+) (?:packets output|output packets),?\s+(\d+) bytes");
    re!(CRC, r"(\d+) CRC");
    re!(IN_ERR, r"^(\d+) input errors?\b");
    re!(OUT_ERR, r"^(\d+) output errors?\b");
    re!(COLLISIONS, r"(\d+) collisions?\b");
    re!(NX_DISCARD, r"(\d+) output discard");

    let mut out: Vec<PortFacts> = Vec::new();
    for raw in text.lines() {
        let flush_left = !raw.starts_with([' ', '\t']);
        let line = raw.trim();
        if flush_left && let Some(c) = HEAD.captures(line) {
            let Some(name) = IfName::parse(&c[1]) else { continue };
            let mut port = PortFacts::new(name);
            let detail = PAREN.captures(&c[3]).map(|p| p[1].to_ascii_lowercase());
            let detail = detail.as_deref().unwrap_or("");
            port.status = if &c[2] == "administratively down"
                || detail == "disabled"
                || detail.contains("administratively down")
            {
                PortStatus::AdminDown
            } else if detail.contains("err-disabled") || detail.contains("errdisable") {
                if detail != "err-disabled" {
                    port.err_reason = Some(detail.to_string());
                }
                PortStatus::ErrDisabled
            } else if &c[2] == "up" && !c[3].contains("line protocol is down") {
                PortStatus::Connected
            } else {
                PortStatus::NotConnected
            };
            out.push(port);
            continue;
        }
        let Some(port) = out.last_mut() else { continue };

        if let Some(d) = line.strip_prefix("Description: ") {
            port.description = Some(d.trim().to_string());
        } else if let Some(c) = LINK.captures(line) {
            port.duplex = parse_duplex(&c[1]);
            port.speed_mbps = parse_speed(&c[2]);
            port.media = c.get(3).map(|m| m.as_str().trim().to_string());
        } else if let Some(c) = LAST_IO.captures(line) {
            port.last_input = parse_age(&c[1]);
            port.last_output = parse_age(&c[2]);
        } else if let Some(c) = FLAP.captures(line) {
            port.last_flap = parse_age(&c[1]);
        } else if let Some(c) = MTU.captures(line) {
            port.mtu = c[1].parse().ok();
        } else if port.mac.is_none() && line.starts_with("Hardware") {
            port.mac = ADDRESS.captures(line).and_then(|c| normalize_mac(&c[1]));
        } else if let Some(mode) = line.strip_prefix("Port mode is ") {
            port.mode = match mode.trim() {
                "access" => PortMode::Access,
                "trunk" => PortMode::Trunk,
                "routed" => PortMode::Routed,
                _ => PortMode::Unknown,
            };
        }

        let num = |c: regex::Captures<'_>, i: usize| c[i].parse::<u64>().unwrap_or(0);
        let counters = &mut port.counters;
        let mut set = |f: &dyn Fn(&mut Counters)| f(counters.get_or_insert_with(Default::default));
        if let Some(c) = IN_PACKETS.captures(line) {
            let (p, b) = (num(c, 1), IN_PACKETS.captures(line).map_or(0, |c| num(c, 2)));
            set(&|k| (k.in_packets, k.in_bytes) = (p, b));
        } else if let Some(c) = OUT_PACKETS.captures(line) {
            let (p, b) = (num(c, 1), OUT_PACKETS.captures(line).map_or(0, |c| num(c, 2)));
            set(&|k| (k.out_packets, k.out_bytes) = (p, b));
        }
        if let Some(c) = RATE.captures(line) {
            let bps = c[2].parse::<u64>().unwrap_or(0);
            if &c[1] == "input" { set(&|k| k.in_bps = bps) } else { set(&|k| k.out_bps = bps) }
        }
        if let Some(n) = DROPS.captures(line).or_else(|| NX_DISCARD.captures(line)) {
            let n = num(n, 1);
            set(&|k| k.out_drops = n);
        }
        if let Some(n) = CRC.captures(line) {
            let n = num(n, 1);
            set(&|k| k.crc = n);
        }
        if let Some(n) = IN_ERR.captures(line) {
            let n = num(n, 1);
            set(&|k| k.in_errors = n);
        }
        if let Some(n) = OUT_ERR.captures(line) {
            let n = num(n, 1);
            set(&|k| k.out_errors = n);
        }
        if let Some(n) = COLLISIONS.captures(line) {
            let n = num(n, 1);
            set(&|k| k.collisions = n);
        }
    }
    out
}

// ─────────────────────── show interfaces status ─────────────────────────────

#[derive(Debug, Clone, PartialEq)]
pub struct StatusRow {
    pub name: IfName,
    pub status: PortStatus,
    pub vlan: Option<u16>,
    pub trunk: bool,
    pub routed: bool,
    pub duplex: Option<Duplex>,
    pub speed_mbps: Option<u32>,
    pub media: Option<String>,
}

/// The `Name` column may contain anything, including the word "connected", so
/// this reads by the header's column positions rather than by splitting on spaces.
pub fn parse_status(text: &str) -> Vec<StatusRow> {
    let mut status_col = None;
    let mut out = Vec::new();
    for line in text.lines() {
        if line.trim_start().starts_with("Port ") && line.contains("Status") {
            status_col = line.find("Status");
            continue;
        }
        let Some(col) = status_col else { continue };
        let Some(name) = line.split_whitespace().next().and_then(IfName::parse) else { continue };
        let Some(rest) = line.get(col..) else { continue };
        let mut words = rest.split_whitespace();
        let status = match words.next().unwrap_or("") {
            "connected" => PortStatus::Connected,
            "notconnect" | "notconnec" | "xcvrAbsen" | "sfpAbsent" | "down" | "inactive"
            | "linkFlapE" | "suspended" | "suspnd" | "monitoring" => PortStatus::NotConnected,
            "disabled" => PortStatus::AdminDown,
            "err-disabled" | "errDisabl" | "err-disabl" => PortStatus::ErrDisabled,
            _ => PortStatus::Unknown,
        };
        let vlan = words.next().unwrap_or("");
        let duplex = words.next().and_then(parse_duplex);
        let speed_mbps = words.next().and_then(parse_speed);
        let media = words.collect::<Vec<_>>().join(" ");
        out.push(StatusRow {
            name,
            status,
            vlan: vlan.parse().ok(),
            trunk: vlan == "trunk",
            routed: vlan == "routed",
            duplex,
            speed_mbps,
            media: (!media.is_empty() && media != "--").then_some(media),
        });
    }
    out
}

// ────────────────── show interfaces status err-disabled ─────────────────────

/// Why the switch shut a port, in its own word for it.
pub fn parse_err_disabled(text: &str) -> Vec<(IfName, String)> {
    let mut reason_col = None;
    let mut out = Vec::new();
    for line in text.lines() {
        if line.trim_start().starts_with("Port ") && line.contains("Reason") {
            reason_col = line.find("Reason");
            continue;
        }
        let Some(col) = reason_col else { continue };
        let Some(name) = line.split_whitespace().next().and_then(IfName::parse) else { continue };
        // VLANs that are blocked can follow, further to the right.
        let reason = line.get(col..).and_then(|r| r.split_whitespace().next());
        if let Some(reason) = reason {
            out.push((name, reason.to_string()));
        }
    }
    out
}

// ───────────────────── show interfaces switchport ───────────────────────────

#[derive(Debug, Clone, PartialEq)]
pub struct SwitchportRow {
    pub name: IfName,
    pub mode: PortMode,
    pub access_vlan: Option<u16>,
    pub voice_vlan: Option<u16>,
    pub native_vlan: Option<u16>,
    pub trunk_vlans: Option<String>,
}

pub fn parse_switchport(text: &str) -> Vec<SwitchportRow> {
    let mut out: Vec<SwitchportRow> = Vec::new();
    let vlan = |v: &str| v.split_whitespace().next().and_then(|n| n.parse::<u16>().ok());
    for line in text.lines().map(str::trim) {
        let Some((key, value)) = line.split_once(':') else { continue };
        let value = value.trim();
        if key == "Name" {
            if let Some(name) = IfName::parse(value) {
                out.push(SwitchportRow {
                    name,
                    mode: PortMode::Unknown,
                    access_vlan: None,
                    voice_vlan: None,
                    native_vlan: None,
                    trunk_vlans: None,
                });
            }
            continue;
        }
        let Some(row) = out.last_mut() else { continue };
        match key {
            "Switchport" if value == "Disabled" => row.mode = PortMode::Routed,
            "Administrative Mode" | "Operational Mode" => {
                let v = value.to_ascii_lowercase();
                let mode = if v.contains("trunk") {
                    PortMode::Trunk
                } else if v.contains("access") {
                    PortMode::Access
                } else if v.contains("dynamic") {
                    PortMode::Dynamic
                } else {
                    continue;
                };
                // What the port is actually doing beats how it was configured.
                if key == "Operational Mode" || row.mode == PortMode::Unknown {
                    row.mode = mode;
                }
            }
            "Access Mode VLAN" => row.access_vlan = vlan(value),
            "Voice VLAN" => row.voice_vlan = vlan(value),
            "Trunking Native Mode VLAN" => row.native_vlan = vlan(value),
            "Trunking VLANs Enabled" | "Trunking VLANs Allowed" => {
                row.trunk_vlans = Some(value.to_string());
            }
            _ => {}
        }
    }
    out
}

// ──────────────────────────── neighbors ────────────────────────────────────

fn classify_neighbor(name: &str, platform: &str, caps: &str) -> NeighborKind {
    let p = platform.to_ascii_lowercase();
    let c = caps.to_ascii_lowercase();
    if p.contains("phone") || name.starts_with("SEP") || c.split(',').any(|x| x.trim() == "t") {
        NeighborKind::Phone
    } else if c.contains("trans-bridge")
        || p.contains("air-")
        || p.contains("c91")
        || p.contains("cw91")
        || c.split(',').any(|x| x.trim() == "w")
    {
        NeighborKind::AccessPoint
    } else if p.contains("camera") || p.contains("axis") {
        NeighborKind::Camera
    } else if p.contains("vmware") || p.contains("linux") || p.contains("windows") {
        NeighborKind::Server
    } else if c.contains("switch") || c.split(',').any(|x| x.trim() == "b") {
        NeighborKind::Switch
    } else if c.contains("router") || c.split(',').any(|x| x.trim() == "r") {
        NeighborKind::Router
    } else {
        NeighborKind::Other
    }
}

/// `DC-NSW02(FDO23456790)` and `HQ-DSW01.corp.example` both name a device.
pub fn neighbor_hostname(raw: &str) -> String {
    let name = raw.split('(').next().unwrap_or(raw).trim();
    // Keep IP-like identifiers whole.
    if name.parse::<std::net::IpAddr>().is_ok() {
        return name.to_string();
    }
    name.split('.').next().unwrap_or(name).to_string()
}

pub fn parse_cdp(text: &str) -> Vec<(IfName, Neighbor)> {
    re!(PLATFORM, r"^Platform:\s*(.*?),\s*Capabilities:\s*(.*)$");
    re!(PORTS, r"^Interface:\s*([^,]+),\s*Port ID \(outgoing port\):\s*(.+)$");
    re!(ADDRESS, r"^(?:IP address|IPv4 Address):\s*(\S+)");

    let mut out = Vec::new();
    for block in text.split("\n-----").flat_map(|b| b.split("\r\n-----")) {
        let (mut name, mut platform, mut caps) = (None, String::new(), String::new());
        let (mut ports, mut address) = (None, None);
        for line in block.lines().map(str::trim) {
            if let Some(id) = line.strip_prefix("Device ID:") {
                name = Some(neighbor_hostname(id));
            } else if let Some(c) = PLATFORM.captures(line) {
                platform = c[1].trim().to_string();
                caps = c[2].trim().to_string();
            } else if let Some(c) = PORTS.captures(line) {
                ports = IfName::parse(&c[1]).map(|local| (local, c[2].trim().to_string()));
            } else if address.is_none() {
                address = ADDRESS.captures(line).map(|c| c[1].to_string());
            }
        }
        if let (Some(name), Some((local, remote))) = (name, ports) {
            let kind = classify_neighbor(&name, &platform, &caps);
            out.push((
                local,
                Neighbor {
                    protocol: "CDP".into(),
                    name,
                    port: Some(crate::ifname::canonical(&remote)),
                    platform: (!platform.is_empty()).then_some(platform),
                    address,
                    kind,
                },
            ));
        }
    }
    out
}

pub fn parse_lldp(text: &str) -> Vec<(IfName, Neighbor)> {
    let mut out: Vec<(IfName, Neighbor)> = Vec::new();
    let mut local: Option<IfName> = None;
    let mut fields: Vec<(String, String)> = Vec::new();
    let mut in_description = false;

    let mut flush = |local: &mut Option<IfName>, fields: &mut Vec<(String, String)>| {
        let get = |k: &str| {
            fields
                .iter()
                .find(|(f, _)| f == k)
                .map(|(_, v)| v.clone())
                .filter(|v| !v.is_empty() && !v.contains("not advertised") && v != "null")
        };
        if let Some(port) = local.take() {
            let platform = get("system description").unwrap_or_default();
            let caps = get("enabled capabilities")
                .or_else(|| get("system capabilities"))
                .unwrap_or_default();
            let chassis = get("chassis id");
            let raw = get("system name").or(chassis).unwrap_or_else(|| "unknown".into());
            let name = neighbor_hostname(&raw);
            let kind = classify_neighbor(&name, &platform, &caps);
            out.push((
                port,
                Neighbor {
                    protocol: "LLDP".into(),
                    name,
                    port: get("port id").map(|p| crate::ifname::canonical(&p)),
                    platform: (!platform.is_empty()).then_some(platform),
                    address: get("ip").or_else(|| get("management address")),
                    kind,
                },
            ));
        }
        fields.clear();
    };

    for line in text.lines().map(str::trim) {
        if line.starts_with("-----") {
            flush(&mut local, &mut fields);
            in_description = false;
            continue;
        }
        if in_description && !line.is_empty() {
            fields.push(("system description".into(), line.to_string()));
            in_description = false;
            continue;
        }
        let Some((key, value)) = line.split_once(':') else { continue };
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim().to_string();
        match key.as_str() {
            "local intf" | "local port id" => {
                // NX-OS prints fields for a neighbor before the local port, so only
                // a second local port starts a new record there.
                if local.is_some() {
                    flush(&mut local, &mut fields);
                }
                local = IfName::parse(&value);
            }
            "system description" if value.is_empty() => in_description = true,
            _ => fields.push((key, value)),
        }
    }
    flush(&mut local, &mut fields);
    out
}

// ─────────────────────── tables keyed by interface ──────────────────────────

pub fn parse_mac_table(text: &str) -> Vec<(IfName, MacEntry)> {
    re!(
        ROW,
        r"(?i)^[*+G~ ]*\s*(\d+|All|-)\s+([0-9a-f]{4}\.[0-9a-f]{4}\.[0-9a-f]{4})\s+(\S+)\s+(.*)$"
    );
    let mut out = Vec::new();
    for line in text.lines() {
        let Some(c) = ROW.captures(line.trim_end()) else { continue };
        // Static entries belong to the switch itself, except those port security pins.
        let kind = c[3].to_ascii_lowercase();
        if kind != "dynamic" && kind != "secure" {
            continue;
        }
        let Some(port) = c[4].split_whitespace().last().and_then(IfName::parse) else { continue };
        if let Some(mac) = normalize_mac(&c[2]) {
            out.push((port, MacEntry { mac, vlan: c[1].parse().ok() }));
        }
    }
    out
}

pub fn parse_power_inline(text: &str) -> Vec<(IfName, Poe)> {
    re!(
        ROW,
        r"^(\S+)\s+(auto|static|off|consump\S*|never)\s+(\S+)\s+(\d+(?:\.\d+)?)\s+(.*?)\s+(\S+)\s+(\d+(?:\.\d+)?|n/a)\s*$"
    );
    text.lines()
        .filter_map(|l| ROW.captures(l.trim()))
        .filter_map(|c| {
            let name = IfName::parse(&c[1])?;
            let state = match &c[3] {
                "on" => PoeState::Delivering,
                "faulty" | "err-disabled" => PoeState::Fault,
                "power-deny" | "power-denied" => PoeState::Denied,
                _ if &c[2] == "off" || &c[2] == "never" => PoeState::Disabled,
                _ => PoeState::Off,
            };
            let text = |s: &str| (!s.is_empty() && s != "n/a").then(|| s.to_string());
            Some((
                name,
                Poe {
                    state,
                    watts: c[4].parse().unwrap_or(0.0),
                    max_watts: c[7].parse().ok(),
                    device: text(c[5].trim()),
                    class: text(&c[6]),
                },
            ))
        })
        .collect()
}

pub fn parse_vlans(text: &str) -> Vec<Vlan> {
    re!(ROW, r"^(\d{1,4})\s+(.+?)\s+(active|suspended|act/unsup|act/lshut|sus/lshut)\b");
    text.lines()
        .filter_map(|l| ROW.captures(l))
        .filter_map(|c| {
            Some(Vlan {
                id: c[1].parse().ok()?,
                name: c[2].trim().to_string(),
                active: c[3].starts_with("act"),
            })
        })
        .collect()
}

/// `(member, port-channel)` pairs from `show etherchannel|port-channel summary`.
pub fn parse_channels(text: &str) -> Vec<(IfName, IfName)> {
    re!(ROW, r"^\s*\d+\s+(Po\d+)\([^)]*\)\s*(.*)$");
    re!(MEMBER, r"([A-Za-z]+\d+(?:/\d+)*)\([^)]*\)");
    let mut out = Vec::new();
    let mut current: Option<IfName> = None;
    for line in text.lines() {
        let rest = if let Some(c) = ROW.captures(line) {
            current = IfName::parse(&c[1]);
            c[2].to_string()
        } else if line.starts_with("     ") && current.is_some() {
            line.to_string()
        } else {
            current = None;
            continue;
        };
        let Some(channel) = &current else { continue };
        for m in MEMBER.captures_iter(&rest) {
            if let Some(member) = IfName::parse(&m[1]) {
                out.push((member, channel.clone()));
            }
        }
    }
    out
}

pub fn parse_sessions(text: &str) -> Vec<(IfName, AuthSession)> {
    re!(
        ROW,
        r"(?i)^(\S+)\s+([0-9a-f]{4}\.[0-9a-f]{4}\.[0-9a-f]{4})\s+(\S+)\s+(DATA|VOICE|UNKNOWN)\s+(.*)$"
    );
    text.lines()
        .filter_map(|l| ROW.captures(l.trim()))
        .filter_map(|c| {
            let status = c[5].trim().to_ascii_lowercase();
            Some((
                IfName::parse(&c[1])?,
                AuthSession {
                    mac: normalize_mac(&c[2])?,
                    method: c[3].to_ascii_lowercase(),
                    domain: c[4].to_ascii_lowercase(),
                    // `Auth` / `Authz Success` vs `Unauth` / `Authz Failed`.
                    authorized: status.starts_with("auth") && !status.starts_with("authz failed"),
                },
            ))
        })
        .collect()
}

pub fn parse_stack(text: &str) -> Vec<StackMember> {
    re!(
        ROW,
        r"(?i)^\s*\*?(\d+)\s+(Active|Standby|Member|Master|Slave)\s+([0-9a-f.]{14})\s+\d+\s+\S*\s+(.+?)\s*$"
    );
    text.lines()
        .filter_map(|l| ROW.captures(l))
        .filter_map(|c| {
            Some(StackMember {
                number: c[1].parse().ok()?,
                role: c[2].to_ascii_lowercase(),
                state: c[4].to_string(),
                mac: normalize_mac(&c[3]),
                ..StackMember::default()
            })
        })
        .collect()
}

/// Models and serials per stack member, from the `show version` member table and
/// the per-switch blocks that follow it.
pub fn parse_member_models(text: &str) -> Vec<(u16, String)> {
    re!(ROW, r"^\*?\s*(\d+)\s+\d+\s+(\S+)\s+\S+\s+\S+(?:\s+\S+)?\s*$");
    text.lines()
        .skip_while(|l| !l.starts_with("Switch Ports Model"))
        .skip(1)
        .take_while(|l| !l.trim().is_empty())
        .filter_map(|l| ROW.captures(l))
        .filter_map(|c| Some((c[1].parse().ok()?, c[2].to_string())))
        .collect()
}

/// Ports that currently lead to the spanning-tree root in any VLAN.
pub fn parse_stp_roots(text: &str) -> Vec<IfName> {
    re!(ROW, r"^(\S+)\s+Root\s+(FWD|BLK|LRN|LIS)\b");
    let mut out: Vec<IfName> = text
        .lines()
        .filter_map(|l| ROW.captures(l.trim()))
        .filter_map(|c| IfName::parse(&c[1]))
        .collect();
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_configuration_shows_which_system_wrote_it() {
        for (text, os) in [
            ("version 9.3(11) Bios:version 05.47\nswitchname DC1\nfeature lacp\n", OsFamily::NxOs),
            ("!\nversion 17.9\nservice timestamps debug\n", OsFamily::IosXe),
            ("version 15.2\nlicense boot level lanbasek9\n", OsFamily::IosXe),
            ("version 15.2\nhostname A\n", OsFamily::Ios),
            ("hostname A\ninterface Vlan1\n", OsFamily::Unknown),
        ] {
            assert_eq!(os_of_config(text), os, "{text}");
        }
    }

    #[test]
    fn dangerous_lines_get_a_second_look_and_ordinary_ones_do_not() {
        for bad in [
            "reload",
            "rel in 5",
            "wr er",
            "write erase",
            "delete flash:x",
            "debug ip packet",
            "do reload",
            "clear arp-cache",
            "no vlan 20",
            "shutdown",
            "switchport trunk allowed vlan 20,30",
            "copy flash:x running-config",
            "default interface Gi1/0/1",
            "crypto key zeroize rsa",
        ] {
            assert!(danger(bad).is_some(), "{bad}");
        }
        for fine in [
            "",
            "show running-config",
            "sh ver",
            "clear counters",
            "write memory",
            "wr",
            "no shutdown",
            "copy running-config startup-config",
            "description reload desk",
            "no debug all",
            "undebug all",
            "switchport trunk allowed vlan add 20",
            "configure terminal",
            "dir flash:",
            "interface Gi1/0/1",
        ] {
            assert_eq!(danger(fine), None, "{fine}");
        }
    }
    use proptest::prelude::*;

    fn n(s: &str) -> IfName {
        IfName::parse(s).unwrap()
    }

    #[test]
    fn refusals_are_recognized_and_facts_are_not_refusals() {
        assert!(matches!(
            refusal("            ^\n% Invalid input detected at '^' marker.\n"),
            Some(Refusal::Unsupported(_))
        ));
        assert!(matches!(
            refusal("Command authorization failed.\n"),
            Some(Refusal::Unauthorized(_))
        ));
        assert!(matches!(
            refusal("% Permission denied for the role"),
            Some(Refusal::Unauthorized(_))
        ));
        assert!(matches!(
            refusal("Command rejected\n% Interface Gi1/0/1 is a member of a port channel"),
            Some(Refusal::Error(_))
        ));
        for fine in [
            "",
            "ip ssh version 2",
            "% CDP is not enabled",
            "%LINK-3-UPDOWN: Interface Gi1/0/1, changed state to up",
            "% Access VLAN does not exist. Creating vlan 30",
            "%Warning: portfast should only be enabled on ports connected to a single host.",
        ] {
            assert_eq!(refusal(fine), None, "{fine:?}");
        }
    }

    #[test]
    fn ages() {
        assert_eq!(parse_age("never"), Some(Age::Never));
        assert_eq!(parse_age("00:00:01"), Some(Age::Ago(1)));
        assert_eq!(parse_age("23:59:59"), Some(Age::Ago(86_399)));
        assert_eq!(parse_age("1d02h"), Some(Age::Ago(93_600)));
        assert_eq!(parse_age("3w2d"), Some(Age::Ago(23 * 86_400)));
        assert_eq!(parse_age("1y12w"), Some(Age::Ago((365 + 84) * 86_400)));
        assert_eq!(parse_age("12week(s) 3day(s)"), Some(Age::Ago(87 * 86_400)));
        assert_eq!(parse_age("unknown"), None);
    }

    #[test]
    fn speeds() {
        for (t, v) in [
            ("1000Mb/s", 1000),
            ("10 Gb/s", 10_000),
            ("a-1000", 1000),
            ("25G", 25_000),
            ("2.5G", 2500),
            ("a-2500", 2500),
            ("100", 100),
            ("10Gb/s", 10_000),
        ] {
            assert_eq!(parse_speed(t), Some(v), "{t}");
        }
        assert_eq!(parse_speed("auto"), None);
        assert_eq!(parse_speed("Auto-speed"), None);
    }

    #[test]
    fn version_ios_xe_stack() {
        let t = "\
Cisco IOS XE Software, Version 17.09.04a
Cisco IOS Software [Cupertino], Catalyst L3 Switch Software (CAT9K_IOSXE), Version 17.9.4a, RELEASE SOFTWARE (fc3)

HQ-ASW01 uptime is 1 year, 12 weeks, 3 days, 4 hours, 22 minutes
Uptime for this control processor is 1 year, 12 weeks, 3 days, 4 hours, 25 minutes
System returned to ROM by Reload Command at 02:11:44 UTC Sat Sep 28 2024
System image file is \"flash:packages.conf\"
Last reload reason: Reload Command

cisco C9300-48P (X86) processor with 1331521K/6147K bytes of memory.
Processor board ID FCW2233L0AB

Base Ethernet MAC Address          : 00:11:22:33:44:00
Model Number                       : C9300-48P
System Serial Number               : FCW2233L0AB

Switch Ports Model              SW Version        SW Image              Mode
------ ----- -----              ----------        ----------            ----
*    1 65    C9300-48P          17.09.04a         CAT9K_IOSXE           INSTALL
     2 65    C9300-48UXM        17.09.04a         CAT9K_IOSXE           INSTALL

Configuration register is 0x102
";
        let f = parse_version(t);
        assert_eq!(f.os, OsFamily::IosXe);
        assert_eq!(f.hostname, "HQ-ASW01");
        assert_eq!(f.version.as_deref(), Some("17.09.04a"));
        assert_eq!(f.model.as_deref(), Some("C9300-48P"));
        assert_eq!(f.serial.as_deref(), Some("FCW2233L0AB"));
        assert_eq!(f.uptime_secs, Some((365 + 84 + 3) * 86_400 + 4 * 3600 + 22 * 60));
        assert_eq!(f.reload_reason.as_deref(), Some("Reload Command"));
        assert_eq!(
            parse_member_models(t),
            [(1, "C9300-48P".to_string()), (2, "C9300-48UXM".to_string())]
        );
    }

    #[test]
    fn version_classic_ios_and_nxos() {
        let f = parse_version(
            "Cisco IOS Software, C2960X Software (C2960X-UNIVERSALK9-M), Version 15.2(7)E7, RELEASE SOFTWARE (fc2)\n\
             PLT-ASW03 uptime is 2 years, 5 weeks, 1 day, 7 hours, 40 minutes\n\
             System image file is \"flash:/c2960x-universalk9-mz.152-7.E7.bin\"\n\
             cisco WS-C2960X-48FPD-L (APM86XXX) processor (revision G0) with 524288K bytes of memory.\n\
             Processor board ID FOC1932X0AB\n\
             Model number                    : WS-C2960X-48FPD-L\n\
             System serial number            : FOC1932X0AB\n",
        );
        assert_eq!((f.os, f.version.as_deref()), (OsFamily::Ios, Some("15.2(7)E7")));
        assert_eq!(f.model.as_deref(), Some("WS-C2960X-48FPD-L"));

        let f = parse_version(
            "Cisco Nexus Operating System (NX-OS) Software\n\
             Software\n  BIOS: version 05.47\n  NXOS: version 9.3(11)\n\
             \x20 NXOS image file is: bootflash:///nxos.9.3.11.bin\n\
             Hardware\n  cisco Nexus9000 C93180YC-FX Chassis \n\
             \x20 Processor Board ID FDO23456789\n\n  Device name: DC-NSW01\n\
             Kernel uptime is 412 day(s), 3 hour(s), 22 minute(s), 10 second(s)\n\n\
             Last reset at 1000 usecs after Mon Jan 1 00:00:00 2024\n  Reason: Reset Requested by CLI command reload\n",
        );
        assert_eq!((f.os, f.version.as_deref()), (OsFamily::NxOs, Some("9.3(11)")));
        assert_eq!(f.model.as_deref(), Some("N9K-C93180YC-FX"));
        assert_eq!(f.hostname, "DC-NSW01");
        assert_eq!(f.uptime_secs, Some(412 * 86_400 + 3 * 3600 + 22 * 60 + 10));
    }

    #[test]
    fn interfaces_ios() {
        let t = "\
GigabitEthernet1/0/1 is up, line protocol is up (connected)
  Hardware is Gigabit Ethernet, address is 0011.2233.4401 (bia 0011.2233.4401)
  Description: USER PORT (connected)
  MTU 1500 bytes, BW 1000000 Kbit/sec, DLY 10 usec,
     reliability 255/255, txload 1/255, rxload 1/255
  Encapsulation ARPA, loopback not set
  Full-duplex, 1000Mb/s, media type is 10/100/1000BaseTX
  input flow-control is on, output flow-control is unsupported
  Last input never, output 00:00:01, output hang never
  Last clearing of \"show interface\" counters never
  Input queue: 0/2000/0/0 (size/max/drops/flushes); Total output drops: 17
  5 minute input rate 2000 bits/sec, 2 packets/sec
  5 minute output rate 5000 bits/sec, 4 packets/sec
     12345 packets input, 1234567 bytes, 0 no buffer
     Received 123 broadcasts (100 multicasts)
     0 runts, 0 giants, 0 throttles
     42 input errors, 40 CRC, 0 frame, 0 overrun, 0 ignored
     23456 packets output, 2345678 bytes, 0 underruns
     3 output errors, 9 collisions, 1 interface resets
     0 babbles, 0 late collision, 0 deferred
GigabitEthernet1/0/2 is down, line protocol is down (notconnect)
  Hardware is Gigabit Ethernet, address is 0011.2233.4402 (bia 0011.2233.4402)
  Auto-duplex, Auto-speed, media type is 10/100/1000BaseTX
  Last input 1y12w, output 1y12w, output hang never
GigabitEthernet1/0/3 is administratively down, line protocol is down (disabled)
  Last input never, output never, output hang never
GigabitEthernet1/0/4 is down, line protocol is down (err-disabled)
Vlan1 is administratively down, line protocol is down
";
        let p = parse_interfaces(t);
        assert_eq!(p.len(), 5);
        let a = &p[0];
        assert_eq!(a.status, PortStatus::Connected);
        assert_eq!(a.description.as_deref(), Some("USER PORT (connected)"));
        assert_eq!((a.speed_mbps, a.duplex, a.mtu), (Some(1000), Some(Duplex::Full), Some(1500)));
        assert_eq!((a.last_input, a.last_output), (Some(Age::Never), Some(Age::Ago(1))));
        let c = a.counters.unwrap();
        assert_eq!(
            (c.in_packets, c.in_bytes, c.out_packets, c.out_bytes),
            (12345, 1234567, 23456, 2345678)
        );
        assert_eq!(
            (c.in_errors, c.crc, c.out_errors, c.collisions, c.out_drops),
            (42, 40, 3, 9, 17)
        );
        assert_eq!((c.in_bps, c.out_bps), (2000, 5000));
        assert_eq!(p[1].status, PortStatus::NotConnected);
        assert_eq!((p[1].speed_mbps, p[1].duplex), (None, Some(Duplex::Auto)));
        assert_eq!(p[1].last_output, Some(Age::Ago(449 * 86_400)));
        assert!(p[1].counters.is_none(), "absent counters are unknown, not zero");
        assert_eq!(p[2].status, PortStatus::AdminDown);
        assert_eq!(p[3].status, PortStatus::ErrDisabled);
        assert_eq!(p[4].status, PortStatus::AdminDown);
    }

    #[test]
    fn interfaces_nxos() {
        let t = "\
Ethernet1/1 is up
admin state is up, Dedicated Interface
  Belongs to Po1
  Hardware: 1000/10000/25000 Ethernet, address: 00de.fb12.3456 (bia 00de.fb12.3456)
  Description: to spine
  MTU 9216 bytes, BW 10000000 Kbit, DLY 10 usec
  Port mode is trunk
  full-duplex, 10 Gb/s, media type is 10G
  Last link flapped 12week(s) 3day(s)
  30 seconds input rate 1234 bits/sec, 1 packets/sec
  RX
    123 unicast packets  456 multicast packets  7 broadcast packets
    586 input packets  12345 bytes
    0 runts  0 giants  5 CRC  0 no buffer
    6 input error  0 short frame  0 overrun   0 underrun  0 ignored
  TX
    900 output packets  45678 bytes
    2 output error  0 collision  0 deferred  0 late collision
    0 lost carrier  0 no carrier  0 babble  8 output discard
Ethernet1/5 is down (Link not connected)
  Last link flapped never
Ethernet1/6 is down (Administratively down)
Ethernet1/7 is down (BPDUGuard errDisable)
";
        let p = parse_interfaces(t);
        assert_eq!(p.len(), 4);
        assert_eq!((p[0].speed_mbps, p[0].mode), (Some(10_000), PortMode::Trunk));
        assert_eq!(p[0].mac.as_deref(), Some("00de.fb12.3456"));
        assert_eq!(p[0].last_flap, Some(Age::Ago(87 * 86_400)));
        let c = p[0].counters.unwrap();
        assert_eq!(
            (c.in_packets, c.crc, c.in_errors, c.out_errors, c.out_drops),
            (586, 5, 6, 2, 8)
        );
        assert_eq!(p[1].status, PortStatus::NotConnected);
        assert_eq!(p[2].status, PortStatus::AdminDown);
        assert_eq!(p[3].status, PortStatus::ErrDisabled);
        assert_eq!(p[3].err_reason.as_deref(), Some("bpduguard errdisable"));
    }

    #[test]
    fn reasons_for_shut_ports_are_read() {
        let t =
            "\nPort         Name               Status       Reason               Err-disabled Vlans
Gi1/0/9      Reason unknown     err-disabled bpduguard
Gi1/0/10                        err-disabled psecure-violation    20
Gi1/0/11                        err-disabled
";
        let r = parse_err_disabled(t);
        let r: Vec<_> = r.iter().map(|(n, why)| (n.short(), why.as_str())).collect();
        assert_eq!(
            r,
            [("Gi1/0/9".to_string(), "bpduguard"), ("Gi1/0/10".into(), "psecure-violation")]
        );
        assert!(parse_err_disabled("").is_empty(), "no such port, no output at all");
    }

    #[test]
    fn status_survives_hostile_descriptions() {
        let t = "\nPort         Name               Status       Vlan       Duplex  Speed Type
Gi1/0/1      not connected yet  connected    20         a-full a-1000 10/100/1000BaseTX
Gi1/0/2                         notconnect   20           auto   auto 10/100/1000BaseTX
Gi1/0/3      OLD PRINTER        disabled     999          auto   auto 10/100/1000BaseTX
Gi1/0/9                         err-disabled 20           auto   auto 10/100/1000BaseTX
Te1/1/1      UPLINK             connected    trunk        full    10G SFP-10GBase-LR
Te1/1/2                         connected    routed       full    10G SFP-10GBase-SR
";
        let r = parse_status(t);
        assert_eq!(r.len(), 6);
        assert_eq!(
            (r[0].status, r[0].vlan, r[0].speed_mbps),
            (PortStatus::Connected, Some(20), Some(1000))
        );
        assert_eq!(r[1].status, PortStatus::NotConnected);
        assert_eq!(r[2].status, PortStatus::AdminDown);
        assert_eq!(r[3].status, PortStatus::ErrDisabled);
        assert!(r[4].trunk && r[4].speed_mbps == Some(10_000));
        assert_eq!(r[4].media.as_deref(), Some("SFP-10GBase-LR"));
        assert!(r[5].routed);
    }

    #[test]
    fn switchport() {
        let t = "\
Name: Gi1/0/1
Switchport: Enabled
Administrative Mode: static access
Operational Mode: static access
Access Mode VLAN: 20 (USERS)
Trunking Native Mode VLAN: 1 (default)
Voice VLAN: 120 (VOICE)
Trunking VLANs Enabled: ALL

Name: Gi1/0/2
Switchport: Enabled
Administrative Mode: dynamic auto
Operational Mode: down
Access Mode VLAN: 1 (default)
Voice VLAN: none

Name: Te1/1/1
Switchport: Enabled
Administrative Mode: trunk
Operational Mode: trunk (member of bundle Po1)
Trunking Native Mode VLAN: 99 (NATIVE)
Trunking VLANs Enabled: 10,20,120

Name: Te1/1/4
Switchport: Disabled
";
        let r = parse_switchport(t);
        assert_eq!(r.len(), 4);
        assert_eq!(
            (r[0].mode, r[0].access_vlan, r[0].voice_vlan),
            (PortMode::Access, Some(20), Some(120))
        );
        assert_eq!((r[1].mode, r[1].voice_vlan), (PortMode::Dynamic, None));
        assert_eq!((r[2].mode, r[2].native_vlan), (PortMode::Trunk, Some(99)));
        assert_eq!(r[2].trunk_vlans.as_deref(), Some("10,20,120"));
        assert_eq!(r[3].mode, PortMode::Routed);
    }

    #[test]
    fn neighbors() {
        let t = "\
-------------------------
Device ID: HQ-DSW01.corp.example
Entry address(es):
  IP address: 10.10.0.2
Platform: cisco C9500-24Y4C,  Capabilities: Router Switch IGMP
Interface: TenGigabitEthernet1/1/1,  Port ID (outgoing port): TwentyFiveGigE1/0/5
Holdtime : 142 sec

-------------------------
Device ID: SEP001122334455
Entry address(es):
  IP address: 10.20.1.7
Platform: Cisco IP Phone 8845,  Capabilities: Host Phone Two-port Mac Relay
Interface: GigabitEthernet1/0/1,  Port ID (outgoing port): Port 1

-------------------------
Device ID: HQ-AP07
Platform: cisco C9120AXI-B,  Capabilities: Router Trans-Bridge
Interface: GigabitEthernet1/0/40,  Port ID (outgoing port): GigabitEthernet0
";
        let r = parse_cdp(t);
        assert_eq!(r.len(), 3);
        assert_eq!((r[0].0.clone(), r[0].1.name.as_str()), (n("Te1/1/1"), "HQ-DSW01"));
        assert_eq!(r[0].1.kind, NeighborKind::Switch);
        assert_eq!(r[0].1.port.as_deref(), Some("TwentyFiveGigE1/0/5"));
        assert_eq!(r[1].1.kind, NeighborKind::Phone);
        assert_eq!(r[2].1.kind, NeighborKind::AccessPoint);

        let nx = "\
----------------------------------------
Device ID:DC-NSW02(FDO23456790)
System Name: DC-NSW02

Interface address(es):
    IPv4 Address: 10.30.0.3
Platform: N9K-C93180YC-FX, Capabilities: Router Switch CVTA phone port
Interface: Ethernet1/49, Port ID (outgoing port): Ethernet1/49
";
        let r = parse_cdp(nx);
        assert_eq!((r[0].1.name.as_str(), r[0].1.kind), ("DC-NSW02", NeighborKind::Switch));

        let lldp = "\
------------------------------------------------
Local Intf: Gi1/0/5
Chassis id: 0011.2233.4455
Port id: eth0
Port Description - not advertised
System Name: lobby-cam-2

System Description:
AXIS P3245-V Network Camera

Time remaining: 95 seconds
System Capabilities: S
Enabled Capabilities: S
Management Addresses:
    IP: 10.40.1.9

------------------------------------------------
Local Intf: Te1/1/2
Chassis id: 0011.2233.0000
Port id: Twe1/0/6
System Name: HQ-DSW02.corp.example
System Capabilities: B,R
Enabled Capabilities: B,R

Total entries displayed: 2
";
        let r = parse_lldp(lldp);
        assert_eq!(r.len(), 2);
        assert_eq!((r[0].1.name.as_str(), r[0].1.kind), ("lobby-cam-2", NeighborKind::Camera));
        assert_eq!(r[0].1.address.as_deref(), Some("10.40.1.9"));
        assert_eq!((r[1].1.name.as_str(), r[1].1.kind), ("HQ-DSW02", NeighborKind::Switch));
        assert_eq!(r[1].1.port.as_deref(), Some("TwentyFiveGigE1/0/6"));
    }

    #[test]
    fn tables() {
        let macs = parse_mac_table(
            "Vlan    Mac Address       Type        Ports\n----    -----------       --------    -----\n \
             All    0100.0ccc.cccc    STATIC      CPU\n  20    0050.56aa.bbcc    DYNAMIC     Gi1/0/1\n \
             120    0050.56AA.BBCD    DYNAMIC     Gi1/0/1\nTotal Mac Addresses for this criterion: 3\n",
        );
        assert_eq!(macs.len(), 2);
        assert_eq!(macs[1].1, MacEntry { mac: "0050.56aa.bbcd".into(), vlan: Some(120) });
        let nx = parse_mac_table(
            "*   20     0050.56aa.bbcc   dynamic  0         F      F    Eth1/5\nG    -     00de.fb12.3456   static   -         F      F    sup-eth1(R)\n",
        );
        assert_eq!(nx.len(), 1);
        assert_eq!(nx[0].0, n("Eth1/5"));

        let poe = parse_power_inline(
            "Module   Available     Used     Remaining\n1           435.0      123.4       311.6\n\
             Interface Admin  Oper       Power   Device              Class Max\n\
             Gi1/0/1   auto   on         12.9    IP Phone 8845       2     60.0 \n\
             Gi1/0/2   auto   off        0.0     n/a                 n/a   60.0 \n\
             Gi1/0/3   auto   faulty     0.0     n/a                 n/a   60.0 \n\
             Gi1/0/4   off    off        0.0     n/a                 n/a   60.0 \n",
        );
        assert_eq!(poe.len(), 4);
        assert_eq!((poe[0].1.state, poe[0].1.watts), (PoeState::Delivering, 12.9));
        assert_eq!(poe[0].1.device.as_deref(), Some("IP Phone 8845"));
        assert_eq!(
            (poe[1].1.state, poe[2].1.state, poe[3].1.state),
            (PoeState::Off, PoeState::Fault, PoeState::Disabled)
        );

        let vlans = parse_vlans(
            "1    default                          active    Gi1/0/3\n20   USERS AND PRINTERS               active    Gi1/0/1\n1002 fddi-default                     act/unsup \n",
        );
        assert_eq!(vlans.len(), 3);
        assert_eq!((vlans[1].id, vlans[1].name.as_str()), (20, "USERS AND PRINTERS"));

        let po = parse_channels(
            "Group  Port-channel  Protocol    Ports\n1      Po1(SU)         LACP        Te1/1/1(P)      Te1/1/2(P)\n                                   Te2/1/1(D)\n",
        );
        assert_eq!(po.len(), 3);
        assert_eq!(po[2], (n("Te2/1/1"), n("Po1")));
        let po = parse_channels("1     Po1(SU)     Eth      LACP      Eth1/49(P)   Eth1/50(P)\n");
        assert_eq!(po.len(), 2);

        let s = parse_sessions(
            "Gi1/0/1                  0050.56aa.bbcc dot1x   DATA    Auth        0A0A0A0A0000001A\n\
             Gi1/0/2                  0050.56aa.bbcd mab     VOICE   Unauth      0A0A0A0A0000001B\n\
             Gi1/0/3   0050.56aa.bbce  dot1x    DATA     Authz Failed   0A0A0A0A0000001C\n",
        );
        assert_eq!(s.iter().map(|x| x.1.authorized).collect::<Vec<_>>(), [true, false, false]);

        let stack = parse_stack(
            "*1       Active   0011.2233.4400     15     V02     Ready                \n 2       Standby  0011.2233.5500     14     V02     Ready   \n 3       Member   0000.0000.0000     0              Removed\n",
        );
        assert_eq!(stack.len(), 3);
        assert_eq!((stack[2].number, stack[2].state.as_str()), (3, "Removed"));

        let roots = parse_stp_roots(
            "Interface           Role Sts Cost      Prio.Nbr Type\nGi1/0/1             Desg FWD 4         128.1    P2p Edge \nTe1/1/1             Root FWD 2000      128.49   P2p \nTe1/1/1             Root FWD 2000      128.49   P2p \n",
        );
        assert_eq!(roots, [n("Te1/1/1")]);
    }

    #[test]
    fn mac_notations() {
        for m in ["0050.56AA.BBCC", "00:50:56:aa:bb:cc", "00-50-56-AA-BB-CC", "005056aabbcc"] {
            assert_eq!(canonical_mac(m).as_deref(), Some("0050.56aa.bbcc"));
        }
        assert_eq!(canonical_mac("0050.56aa"), None);
        assert_eq!(canonical_mac("printer-1234"), None);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]
        #[test]
        fn no_parser_panics_on_garbage(t in "(?s)[ -~\n\té]{0,600}") {
            parse_version(&t); parse_interfaces(&t); parse_status(&t); parse_switchport(&t);
            parse_cdp(&t); parse_lldp(&t); parse_mac_table(&t); parse_power_inline(&t);
            parse_vlans(&t); parse_channels(&t); parse_sessions(&t); parse_stack(&t);
            parse_member_models(&t); parse_stp_roots(&t); refusal(&t);
        }
    }
}
