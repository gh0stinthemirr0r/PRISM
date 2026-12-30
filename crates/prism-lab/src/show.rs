//! `show` output, rendered from the device's current state.

use prism_core::config::{self, Config, Node};
use prism_core::ifname::{IfKind, IfName};
use prism_core::model::{OsFamily, PortStatus};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::device::{Device, State};
use crate::estate::{Endpoint, Link, bundle_of, leads_to_root};
use crate::template::VLANS;

const DAY: u64 = 86_400;
const WEEK: u64 = 7 * DAY;
const YEAR: u64 = 365 * DAY;

/// `1 year, 12 weeks, 3 days, 4 hours, 22 minutes`
pub fn uptime(secs: u64) -> String {
    let parts = [
        (secs / YEAR, "year"),
        (secs % YEAR / WEEK, "week"),
        (secs % YEAR % WEEK / DAY, "day"),
        (secs % DAY / 3_600, "hour"),
        (secs % 3_600 / 60, "minute"),
    ];
    let text: Vec<String> = parts
        .iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, unit)| format!("{n} {unit}{}", if *n == 1 { "" } else { "s" }))
        .collect();
    if text.is_empty() { "0 minutes".into() } else { text.join(", ") }
}

/// The compact age format of `show interfaces`: `00:01:02`, `1d02h`, `3w2d`, `1y12w`.
pub fn age(secs: u64) -> String {
    if secs < DAY {
        format!("{:02}:{:02}:{:02}", secs / 3600, secs % 3600 / 60, secs % 60)
    } else if secs < WEEK {
        format!("{}d{:02}h", secs / DAY, secs % DAY / 3600)
    } else if secs < YEAR {
        format!("{}w{}d", secs / WEEK, secs % WEEK / DAY)
    } else {
        format!("{}y{}w", secs / YEAR, secs % YEAR / WEEK)
    }
}

/// `12week(s) 3day(s)` or `02:14:05`, as NX-OS prints link ages.
fn nx_age(secs: u64) -> String {
    if secs < DAY {
        age(secs)
    } else if secs < WEEK {
        format!("{}day(s) {}hour(s)", secs / DAY, secs % DAY / 3600)
    } else {
        format!("{}week(s) {}day(s)", secs / WEEK, secs % WEEK / DAY)
    }
}

struct Speed {
    text: &'static str,
    long: &'static str,
    media: &'static str,
}

fn speed(name: &IfName, model: &str, up: bool) -> Speed {
    let s = |text, long, media| Speed { text, long, media };
    match name.kind {
        IfKind::GigabitEthernet if up => s("a-1000", "1000Mb/s", "10/100/1000BaseTX"),
        IfKind::GigabitEthernet => s("auto", "Auto-speed", "10/100/1000BaseTX"),
        IfKind::TwoGigabitEthernet if up => s("a-1000", "1000Mb/s", "100/1000/2.5G/5GBaseTX"),
        IfKind::TwoGigabitEthernet => s("auto", "Auto-speed", "100/1000/2.5G/5GBaseTX"),
        IfKind::TenGigabitEthernet if name.is_uplink_module() || model.contains("2960") => {
            s("10G", "10Gb/s", if up { "SFP-10GBase-LR" } else { "Not Present" })
        }
        IfKind::TenGigabitEthernet if up => s("a-1000", "1000Mb/s", "100/1G/2.5G/5G/10GBaseT"),
        IfKind::TenGigabitEthernet => s("auto", "Auto-speed", "100/1G/2.5G/5G/10GBaseT"),
        IfKind::TwentyFiveGigE => {
            s("10G", "10Gb/s", if up { "SFP-10GBase-LR" } else { "Not Present" })
        }
        IfKind::HundredGigE => {
            s("100G", "100Gb/s", if up { "QSFP 100G SR4" } else { "Not Present" })
        }
        _ => s("10G", "10 Gb/s", "10Gbase-SR"),
    }
}

/// Configuration text with the separators a device prints between sections.
/// VLANs without settings of their own share one line, the way IOS shows them.
fn grouped(config: &Config) -> Vec<Node> {
    let bare = |n: &Node| -> Option<BTreeSet<u16>> {
        let list = n.text.strip_prefix("vlan ").filter(|_| n.children.is_empty())?;
        let plain = list.chars().all(|c| c.is_ascii_digit() || c == ',' || c == '-');
        plain.then(|| config::parse_vlan_list(list))
    };
    let mut all = Some(config.nodes.iter().filter_map(bare).flatten().collect::<BTreeSet<u16>>());
    let line = |n: &Node| match bare(n) {
        Some(_) => all.take().map(|all| Node {
            text: format!("vlan {}", config::format_vlan_list(&all)),
            ..n.clone()
        }),
        None => Some(n.clone()),
    };
    config.nodes.iter().filter_map(line).collect()
}

/// How the device writes a line that can be typed in other ways.
fn written(line: &str, os: OsFamily) -> Option<String> {
    let words: Vec<&str> = line.split(' ').collect();
    match (os, &words[..]) {
        (OsFamily::NxOs, ["ip", "address", address, mask]) => {
            let mask = u32::from(mask.parse::<std::net::Ipv4Addr>().ok()?);
            Some(format!("ip address {address}/{}", mask.count_ones()))
        }
        (OsFamily::NxOs, _) => None,
        (OsFamily::Ios, ["spanning-tree", "portfast", rest @ ..])
            if !matches!(rest, ["disable" | "edge" | "network", ..]) =>
        {
            let rest: String = rest.iter().map(|w| format!(" {w}")).collect();
            Some(format!("spanning-tree portfast edge{rest}"))
        }
        (_, ["exec-timeout", minutes]) => Some(format!("exec-timeout {minutes} 0")),
        (_, ["ip", "domain-name", name]) => Some(format!("ip domain name {name}")),
        (_, ["logging", host]) if host.parse::<std::net::Ipv4Addr>().is_ok() => {
            Some(format!("logging host {host}"))
        }
        (_, ["storm-control", kind, "level", percent]) if !percent.contains('.') => {
            Some(format!("storm-control {kind} level {percent}.00"))
        }
        (_, ["snmp-server", "community", name, "ro" | "rw", acl @ ..]) => {
            let may = words[3].to_ascii_uppercase();
            let acl: String = acl.iter().map(|a| format!(" {a}")).collect();
            Some(format!("snmp-server community {name} {may}{acl}"))
        }
        _ => None,
    }
}

/// The configuration the way the device shows it: without what is a default anyway, in its own
/// words, and on IOS without VLANs that VTP may hand out.
fn displayed(config: &Config) -> Config {
    fn reworded(nodes: &mut [Node], os: OsFamily) {
        for n in nodes.iter_mut().filter(|n| !n.verbatim) {
            if let Some(text) = written(&n.text, os) {
                n.text = text;
            }
            reworded(&mut n.children, os);
        }
    }
    let mut out = config.normalized();
    reworded(&mut out.nodes, config.os);
    let on_its_own = ["vtp mode transparent", "vtp mode off"].iter().any(|m| config.has_global(m));
    if config.os != OsFamily::NxOs && !on_its_own {
        let numbered = |t: &str| t.as_bytes().get(5).is_some_and(u8::is_ascii_digit);
        out.nodes.retain(|n| !(n.text.starts_with("vlan ") && numbered(&n.text)));
    }
    out
}

fn render(config: &Config, nx: bool) -> String {
    let config = &displayed(config);
    let mut out = String::new();
    let nodes = if nx { config.nodes.clone() } else { grouped(config) };
    for node in &nodes {
        let one = Config { os: config.os, nodes: vec![node.clone()] };
        out.push_str(&one.render());
        if node.verbatim || !node.children.is_empty() || node.text.starts_with("interface") {
            out.push_str(if nx { "\n" } else { "!\n" });
        }
    }
    out
}

/// Layer 2 facts of one port, read from the effective configuration.
struct Layer2 {
    vlan: u16,
    trunk: bool,
    explicit_access: bool,
    lines: Vec<config::EffectiveLine>,
}

impl Layer2 {
    fn value(&self, prefix: &str) -> Option<&str> {
        self.lines.iter().find_map(|l| l.text.strip_prefix(prefix))
    }
    fn has(&self, line: &str) -> bool {
        self.lines.iter().any(|l| l.text == line)
    }
}

fn layer2(config: &Config, name: &IfName) -> Layer2 {
    let lines = config.effective_interface(name);
    let mut out = Layer2 { vlan: 1, trunk: false, explicit_access: false, lines };
    out.vlan = out.value("switchport access vlan ").and_then(|v| v.parse().ok()).unwrap_or(1);
    out.trunk = out.has("switchport mode trunk");
    out.explicit_access = out.has("switchport mode access");
    out
}

impl Device {
    pub(crate) fn show_version(&self) -> String {
        let s = &self.spec;
        let up = self.uptime();
        let host = &s.hostname;
        let serial = &s.serials[0];
        let (v, m) = (s.version, s.model);
        match s.os {
            OsFamily::NxOs => {
                let chassis = m.trim_start_matches("N9K-");
                let file = v.replace('(', ".").replace(')', "");
                format!(
                    "Cisco Nexus Operating System (NX-OS) Software\n\
                     TAC support: http://www.cisco.com/tac\n\
                     Software\n  BIOS: version 05.47\n  NXOS: version {v}\n  BIOS compile time:  04/28/2022\n\
                     \x20 NXOS image file is: bootflash:///nxos.{file}.bin\n\n\n\
                     Hardware\n  cisco Nexus9000 {chassis} Chassis \n\
                     \x20 Intel(R) Xeon(R) CPU D-1528 @ 1.90GHz with 24570104 kB of memory.\n\
                     \x20 Processor Board ID {serial}\n\n  Device name: {host}\n  bootflash:   51496280 kB\n\
                     Kernel uptime is {} day(s), {} hour(s), {} minute(s), {} second(s)\n\n\
                     Last reset at 1000 usecs after Mon Jan  1 00:00:00 2024\n\
                     \x20 Reason: Reset Requested by CLI command reload\n  System version: {v}\n  Service: \n",
                    up / DAY,
                    up % DAY / 3600,
                    up % 3600 / 60,
                    up % 60,
                )
            }
            OsFamily::Ios => {
                let up = uptime(up);
                format!(
                    "Cisco IOS Software, C2960X Software (C2960X-UNIVERSALK9-M), Version {v}, RELEASE SOFTWARE (fc2)\n\
                     Technical Support: http://www.cisco.com/techsupport\n\n\
                     ROM: Bootstrap program is C2960X boot loader\n\n\
                     {host} uptime is {up}\nSystem returned to ROM by power-on\n\
                     System image file is \"flash:/c2960x-universalk9-mz.152-7.E7.bin\"\nLast reload reason: power-on\n\n\
                     cisco {m} (APM86XXX) processor (revision G0) with 524288K bytes of memory.\n\
                     Processor board ID {serial}\nLast reset from power-on\n\n\
                     Model number                    : {m}\nSystem serial number            : {serial}\n\n\
                     Switch Ports Model                     SW Version            SW Image\n\
                     ------ ----- -----                     ----------            ----------\n\
                     *    1 52    {m:<25} {v:<21} C2960X-UNIVERSALK9-M\n\n\nConfiguration register is 0xF\n"
                )
            }
            _ => {
                let up = uptime(up);
                let mut t = format!(
                    "Cisco IOS XE Software, Version {v}\n\
                     Cisco IOS Software [Cupertino], Catalyst L3 Switch Software (CAT9K_IOSXE), Version {v}, RELEASE SOFTWARE (fc3)\n\
                     Technical Support: http://www.cisco.com/techsupport\n\n{host} uptime is {up}\n\
                     Uptime for this control processor is {up}\nSystem returned to ROM by Reload Command\n\
                     System image file is \"flash:packages.conf\"\nLast reload reason: Reload Command\n\n\
                     cisco {m} (X86) processor with 1331521K/6147K bytes of memory.\nProcessor board ID {serial}\n\n\
                     Model Number                       : {m}\nSystem Serial Number               : {serial}\n\n\n\
                     Switch Ports Model              SW Version        SW Image              Mode   \n\
                     ------ ----- -----              ----------        ----------            ----   \n"
                );
                for n in 1..=s.members {
                    let star = if n == 1 { '*' } else { ' ' };
                    let _ = writeln!(
                        t,
                        "{star}    {n} 65    {m:<18} {v:<17} CAT9K_IOSXE           INSTALL"
                    );
                }
                t.push_str("\n\nConfiguration register is 0x102\n");
                t
            }
        }
    }

    pub(crate) fn show_config(&self, config: &Config, at: &str) -> String {
        let nx = self.spec.os == OsFamily::NxOs;
        let body = render(config, nx);
        if nx {
            return format!(
                "\n!Command: show running-config\n!Running configuration last done at: {at}\n\n{body}\n"
            );
        }
        let bytes = body.len();
        format!(
            "Building configuration...\n\nCurrent configuration : {bytes} bytes\n!\n\
             ! Last configuration change at {at}\n!\n{body}end\n"
        )
    }

    pub(crate) fn show_config_interface(&self, config: &Config, name: &IfName) -> Option<String> {
        let node = config.interface(name)?.clone();
        let one = Config { os: config.os, nodes: vec![node] };
        let body = render(&one, self.spec.os == OsFamily::NxOs);
        let bytes = body.len();
        Some(format!(
            "Building configuration...\n\nCurrent configuration : {bytes} bytes\n!\n{body}end\n"
        ))
    }

    pub(crate) fn show_interfaces(&self, st: &State, only: Option<&IfName>) -> String {
        let mut t = String::new();
        for (name, node) in st.running.interfaces().filter(|(n, _)| only.is_none_or(|o| o == n)) {
            let link = self.link(&name);
            let status = self.status(st, &name);
            if self.spec.os == OsFamily::NxOs {
                self.nx_interface(&mut t, st, &name, node, link, status);
            } else {
                self.ios_interface(&mut t, st, &name, node, link, status);
            }
        }
        t
    }

    fn ios_interface(
        &self,
        t: &mut String,
        st: &State,
        name: &IfName,
        node: &Node,
        link: Option<&Link>,
        status: PortStatus,
    ) {
        let (line, tail) = match status {
            PortStatus::Connected => ("up, line protocol is up", " (connected) "),
            PortStatus::AdminDown if name.kind.is_physical() => {
                ("administratively down, line protocol is down", " (disabled) ")
            }
            PortStatus::AdminDown => ("administratively down, line protocol is down", " "),
            PortStatus::ErrDisabled => ("down, line protocol is down", " (err-disabled) "),
            _ => ("down, line protocol is down", " (notconnect) "),
        };
        let up = status == PortStatus::Connected;
        let mac = self.port_mac(name);
        let bw = name.kind.nominal_mbps().unwrap_or(1000);
        let _ = writeln!(t, "{name} is {line}{tail}");
        let _ = writeln!(t, "  Hardware is Gigabit Ethernet, address is {mac} (bia {mac})");
        if let Some(d) = node.value("description") {
            let _ = writeln!(t, "  Description: {d}");
        }
        if let Some(ip) =
            node.value("ip address").and_then(|v| v.split(' ').next()).filter(|v| !v.is_empty())
        {
            let _ = writeln!(t, "  Internet address is {ip}/24");
        }
        let _ = writeln!(
            t,
            "  MTU 1500 bytes, BW {bw}000 Kbit/sec, DLY 10 usec, \n     reliability 255/255, txload 1/255, rxload 1/255\n  Encapsulation ARPA, loopback not set"
        );
        if name.kind.is_physical() {
            let s = speed(name, self.spec.model, up);
            let half = up && link.is_some_and(|l| l.half_duplex);
            let duplex = match (up, half) {
                (_, true) => "Half-duplex",
                (true, false) => "Full-duplex",
                _ => "Auto-duplex",
            };
            let long = if half { "100Mb/s" } else { s.long };
            let _ = writeln!(t, "  {duplex}, {long}, media type is {}", s.media);
        }
        let (input, output) = self.ages(st, link, status);
        let c = self.counters(link, status);
        let _ = write!(
            t,
            "  Last input {input}, output {output}, output hang never\n\
             \x20 Last clearing of \"show interface\" counters never\n\
             \x20 Input queue: 0/2000/0/0 (size/max/drops/flushes); Total output drops: {}\n\
             \x20 Queueing strategy: fifo\n  Output queue: 0/40 (size/max)\n\
             \x20 5 minute input rate {} bits/sec, {} packets/sec\n\
             \x20 5 minute output rate {} bits/sec, {} packets/sec\n\
             \x20    {} packets input, {} bytes, 0 no buffer\n\
             \x20    Received {} broadcasts ({} multicasts)\n\
             \x20    0 runts, 0 giants, 0 throttles \n\
             \x20    {} input errors, {} CRC, 0 frame, 0 overrun, 0 ignored\n\
             \x20    0 watchdog, {} multicast, 0 pause input\n\
             \x20    {} packets output, {} bytes, 0 underruns\n\
             \x20    0 output errors, 0 collisions, 2 interface resets\n\
             \x20    0 unknown protocol drops\n     0 babbles, 0 late collision, 0 deferred\n\
             \x20    0 lost carrier, 0 no carrier, 0 pause output\n\
             \x20    0 output buffer failures, 0 output buffers swapped out\n",
            c.drops,
            c.in_bps,
            c.in_bps / 6_000,
            c.out_bps,
            c.out_bps / 6_000,
            c.in_packets,
            c.in_packets * 612,
            c.in_packets / 90,
            c.in_packets / 120,
            c.bad,
            c.bad * 9 / 10,
            c.in_packets / 120,
            c.out_packets,
            c.out_packets * 730,
        );
    }

    fn nx_interface(
        &self,
        t: &mut String,
        st: &State,
        name: &IfName,
        node: &Node,
        link: Option<&Link>,
        status: PortStatus,
    ) {
        let label = name.for_os(OsFamily::NxOs);
        let state = match status {
            PortStatus::Connected => "up".to_string(),
            PortStatus::AdminDown => "down (Administratively down)".into(),
            PortStatus::ErrDisabled => {
                format!("down ({} errDisable)", self.err_reason(st, name))
            }
            _ if name.port_number() > Some(48) => "down (SFP not inserted)".into(),
            _ => "down (Link not connected)".into(),
        };
        let up = status == PortStatus::Connected;
        let admin = if status == PortStatus::AdminDown { "down" } else { "up" };
        let mac = self.port_mac(name);
        let _ = writeln!(t, "{label} is {state}\nadmin state is {admin}, Dedicated Interface");
        let _ = writeln!(t, "  Hardware: 1000/10000/25000 Ethernet, address: {mac} (bia {mac})");
        if let Some(d) = node.value("description") {
            let _ = writeln!(t, "  Description: {d}");
        }
        let mode = if node.has("switchport mode trunk") { "trunk" } else { "access" };
        let link_line = if up { "full-duplex, 10 Gb/s" } else { "auto-duplex, auto-speed" };
        let flap = match link.and_then(|l| self.quiet(st, l, status)) {
            Some(q) => nx_age(q),
            None => "never".into(),
        };
        let c = self.counters(link, status);
        let _ = write!(
            t,
            "  MTU 1500 bytes, BW 10000000 Kbit, DLY 10 usec\n\
             \x20 reliability 255/255, txload 1/255, rxload 1/255\n\
             \x20 Encapsulation ARPA, medium is broadcast\n  Port mode is {mode}\n\
             \x20 {link_line}, media type is 10G\n  Last link flapped {flap}\n\
             \x20 Last clearing of \"show interface\" counters never\n\
             \x20 30 seconds input rate {} bits/sec, {} packets/sec\n\
             \x20 30 seconds output rate {} bits/sec, {} packets/sec\n\
             \x20 RX\n    {} unicast packets  0 multicast packets  0 broadcast packets\n\
             \x20   {} input packets  {} bytes\n    0 runts  0 giants  {} CRC  0 no buffer\n\
             \x20   {} input error  0 short frame  0 overrun   0 underrun  0 ignored\n\
             \x20 TX\n    {} unicast packets  0 multicast packets  0 broadcast packets\n\
             \x20   {} output packets  {} bytes\n\
             \x20   0 output error  0 collision  0 deferred  0 late collision\n\
             \x20   0 lost carrier  0 no carrier  0 babble  {} output discard\n\n",
            c.in_bps,
            c.in_bps / 6_000,
            c.out_bps,
            c.out_bps / 6_000,
            c.in_packets,
            c.in_packets,
            c.in_packets * 612,
            c.bad,
            c.bad,
            c.out_packets,
            c.out_packets,
            c.out_packets * 730,
            c.drops,
        );
    }

    pub(crate) fn show_status(&self, st: &State, only: Option<&IfName>) -> String {
        let nx = self.spec.os == OsFamily::NxOs;
        let rule = "-".repeat(80);
        let mut t = if nx {
            format!(
                "\n{rule}\nPort          Name               Status    Vlan      Duplex  Speed   Type\n{rule}\n"
            )
        } else {
            "\nPort         Name               Status       Vlan       Duplex  Speed Type\n"
                .to_string()
        };
        for (name, node) in st.running.interfaces() {
            let shown = name.kind.is_physical() || name.kind == IfKind::PortChannel;
            if !shown || name.is_management() || only.is_some_and(|o| *o != name) {
                continue;
            }
            let status = self.status(st, &name);
            let up = status == PortStatus::Connected;
            let l2 = layer2(&st.running, &name);
            let half = up && self.link(&name).is_some_and(|l| l.half_duplex);
            let label: String = node.value("description").unwrap_or("").chars().take(18).collect();
            let vlan = if l2.trunk { "trunk".to_string() } else { l2.vlan.to_string() };
            let short = name.short();
            if nx {
                let word = match status {
                    PortStatus::Connected => "connected",
                    PortStatus::AdminDown => "disabled",
                    PortStatus::ErrDisabled => "errDisabl",
                    _ if name.port_number() > Some(48) => "xcvrAbsen",
                    _ => "notconnec",
                };
                let (duplex, rate) = if up { ("full", "10G") } else { ("auto", "auto") };
                let label = if label.is_empty() { "--" } else { &label };
                let _ = writeln!(
                    t,
                    "{short:<13} {label:<18} {word:<9} {vlan:<9} {duplex:<7} {rate:<7} 10Gbase-SR"
                );
                continue;
            }
            let word = match status {
                PortStatus::Connected => "connected",
                PortStatus::AdminDown => "disabled",
                PortStatus::ErrDisabled => "err-disabled",
                _ => "notconnect",
            };
            let duplex = match (up, half) {
                (_, true) => "a-half",
                (true, false) => "a-full",
                _ => "auto",
            };
            let s = speed(&name, self.spec.model, up);
            let rate = if half { "a-100" } else { s.text };
            let media = if name.kind == IfKind::PortChannel { "N/A" } else { s.media };
            let _ = writeln!(
                t,
                "{short:<12} {label:<18} {word:<12} {vlan:<10} {duplex:>6} {rate:>6} {media}"
            );
        }
        t
    }

    pub(crate) fn show_err_disabled(&self, st: &State) -> String {
        let mut t = String::new();
        for (name, node) in st.running.interfaces() {
            if self.status(st, &name) != PortStatus::ErrDisabled {
                continue;
            }
            if t.is_empty() {
                t.push_str("\nPort         Name               Status       Reason               Err-disabled Vlans\n");
            }
            let label: String = node.value("description").unwrap_or("").chars().take(18).collect();
            let reason = self.err_reason(st, &name);
            let _ = writeln!(t, "{:<12} {label:<18} err-disabled {reason}", name.short());
        }
        t
    }

    pub(crate) fn show_switchport(&self, st: &State, only: Option<&IfName>) -> String {
        let vlan_name =
            |id: u16| VLANS.iter().find(|(v, _)| *v == id).map_or("default", |(_, name)| *name);
        let mut t = String::new();
        for (name, _) in st.running.interfaces() {
            let shown = name.kind.is_physical() || name.kind == IfKind::PortChannel;
            if !shown || name.is_management() || only.is_some_and(|o| *o != name) {
                continue;
            }
            let l2 = layer2(&st.running, &name);
            let up = self.status(st, &name) == PortStatus::Connected;
            let admin = match (l2.trunk, l2.explicit_access) {
                (true, _) => "trunk",
                (_, true) => "static access",
                _ => "dynamic auto",
            };
            let oper = match (up, l2.trunk, bundle_of(&self.spec.hostname, &name)) {
                (false, ..) => "down".to_string(),
                (true, false, _) => "static access".into(),
                (true, true, Some(ch)) => format!("trunk (member of bundle Po{ch})"),
                (true, true, None) => "trunk".into(),
            };
            let native =
                l2.value("switchport trunk native vlan ").and_then(|v| v.parse().ok()).unwrap_or(1);
            let voice = l2
                .value("switchport voice vlan ")
                .map_or("none".into(), |v| format!("{v} (VOICE)"));
            let allowed = l2.value("switchport trunk allowed vlan ").unwrap_or("ALL");
            if self.spec.os == OsFamily::NxOs {
                // Nexus ports are access ports unless told otherwise, and have no dynamic mode.
                let mode = if l2.trunk { "trunk" } else { "access" };
                let allowed = l2.value("switchport trunk allowed vlan ").unwrap_or("1-4094");
                let _ = write!(
                    t,
                    "Name: {name}\n  Switchport: Enabled\n  Switchport Monitor: Not enabled\n  \
                     Operational Mode: {mode}\n  Access Mode VLAN: {} ({})\n  \
                     Trunking Native Mode VLAN: {native} ({})\n  Trunking VLANs Allowed: {allowed}\n  \
                     Voice VLAN: none\n  Extended Trust State : not trusted [COS = 0]\n\n",
                    l2.vlan,
                    vlan_name(l2.vlan),
                    vlan_name(native),
                );
                continue;
            }
            let negotiation = if l2.explicit_access { "Off" } else { "On" };
            let _ = write!(
                t,
                "Name: {}\nSwitchport: Enabled\nAdministrative Mode: {admin}\nOperational Mode: {oper}\n\
                 Administrative Trunking Encapsulation: dot1q\nNegotiation of Trunking: {negotiation}\n\
                 Access Mode VLAN: {} ({})\nTrunking Native Mode VLAN: {native} ({})\n\
                 Administrative Native VLAN tagging: enabled\nVoice VLAN: {voice}\n\
                 Trunking VLANs Enabled: {allowed}\nPruning VLANs Enabled: 2-1001\nCapture Mode Disabled\n\n",
                name.short(),
                l2.vlan,
                vlan_name(l2.vlan),
                vlan_name(native),
            );
        }
        t
    }

    pub(crate) fn show_vlans(&self, st: &State) -> String {
        let mut names: BTreeMap<u16, String> = BTreeMap::from([(1, "default".to_string())]);
        let mut suspended = BTreeSet::new();
        for n in st.running.sections("vlan") {
            for id in config::parse_vlan_list(n.text.trim_start_matches("vlan ").trim()) {
                if n.has("state suspend") {
                    suspended.insert(id);
                }
                let named = n.value("name").map(String::from);
                let slot = names.entry(id).or_insert_with(|| format!("VLAN{id:04}"));
                if let Some(name) = named {
                    *slot = name;
                }
            }
        }
        let mut ports: BTreeMap<u16, Vec<String>> = BTreeMap::new();
        for l in &self.spec.links {
            let l2 = layer2(&st.running, &l.name);
            if !l2.trunk {
                ports.entry(l2.vlan).or_default().push(l.name.short());
            }
        }
        let mut t = String::from(
            "\nVLAN Name                             Status    Ports\n\
             ---- -------------------------------- --------- -------------------------------\n",
        );
        for (id, name) in names {
            let list = ports.get(&id).cloned().unwrap_or_default();
            let mut rows = list.chunks(4).map(|c| c.join(", "));
            let state = if suspended.contains(&id) { "suspended" } else { "active" };
            let _ =
                writeln!(t, "{id:<4} {name:<32} {state:<9} {}", rows.next().unwrap_or_default());
            for row in rows {
                let _ = writeln!(t, "{:48}{row}", "");
            }
        }
        for (id, name) in [
            (1002, "fddi-default"),
            (1003, "token-ring-default"),
            (1004, "fddinet-default"),
            (1005, "trnet-default"),
        ] {
            let _ = writeln!(t, "{id} {name:<32} act/unsup ");
        }
        t
    }

    pub(crate) fn show_channels(&self, st: &State) -> String {
        let nx = self.spec.os == OsFamily::NxOs;
        let rule = "-".repeat(80);
        let mut t = if nx {
            format!(
                "Flags:  D - Down        P - Up in port-channel (members)\n        S - Switched    R - Routed\n\
                 \x20       U - Up (port-channel)\n{rule}\nGroup Port-       Type     Protocol  Member Ports\n      Channel\n{rule}\n"
            )
        } else {
            "Flags:  D - down        P - bundled in port-channel\n        S - Layer2      U - in use\n\n\
             Number of channel-groups in use: 1\nNumber of aggregators:           1\n\n\
             Group  Port-channel  Protocol    Ports\n\
             ------+-------------+-----------+-----------------------------------------------\n"
                .to_string()
        };
        let mut groups: BTreeMap<u16, Vec<(String, bool)>> = BTreeMap::new();
        for l in &self.spec.links {
            if let Some(ch) = bundle_of(&self.spec.hostname, &l.name) {
                let up = self.status(st, &l.name) == PortStatus::Connected;
                groups.entry(ch).or_default().push((l.name.short(), up));
            }
        }
        for (ch, members) in groups {
            let state = if members.iter().any(|(_, up)| *up) { "SU" } else { "SD" };
            let po = format!("Po{ch}({state})");
            let list: Vec<String> = members
                .iter()
                .map(|(name, up)| {
                    format!("{:<11}", format!("{name}({})", if *up { 'P' } else { 'D' }))
                })
                .collect();
            let list = list.join(" ");
            let _ = if nx {
                writeln!(t, "{ch:<5} {po:<11} Eth      LACP      {list}")
            } else {
                writeln!(t, "{ch:<6} {po:<13} {:<11} {list}", "LACP")
            };
        }
        t
    }

    /// Everything plugged into a port that currently has a link.
    fn live(&self, st: &State) -> Vec<(&Link, &Endpoint)> {
        self.spec
            .links
            .iter()
            .filter(|l| self.status(st, &l.name) == PortStatus::Connected)
            .filter_map(|l| l.endpoint.as_ref().map(|e| (l, e)))
            .collect()
    }

    pub(crate) fn show_cdp(&self, st: &State, detail: bool) -> String {
        let mut t = String::new();
        if !detail {
            t.push_str(
                "Capability Codes: R - Router, T - Trans Bridge, S - Switch, H - Host, P - Phone\n\n\
                 Device ID        Local Intrfce     Holdtme    Capability  Platform  Port ID\n",
            );
        }
        let mut count = 0;
        for (link, e) in self.live(st) {
            let (id, platform, caps, port, address) = match e {
                Endpoint::Network { name, port, platform, router, address } => {
                    let caps =
                        if *router { "Router Source-Route-Bridge " } else { "Router Switch IGMP " };
                    (
                        format!("{name}.lab.example"),
                        *platform,
                        caps,
                        port.as_str(),
                        address.as_str(),
                    )
                }
                Endpoint::Phone { name, .. } => (
                    name.clone(),
                    "Cisco IP Phone 8845",
                    "Host Phone Two-port Mac Relay ",
                    "Port 1",
                    "10.10.120.41",
                ),
                Endpoint::AccessPoint { name, .. } => (
                    name.clone(),
                    "cisco C9120AXI-B",
                    "Router Trans-Bridge ",
                    "GigabitEthernet0",
                    "10.10.50.7",
                ),
                _ => continue,
            };
            count += 1;
            let _ = if detail {
                write!(
                    t,
                    "-------------------------\nDevice ID: {id}\nEntry address(es): \n  IP address: {address}\n\
                     Platform: {platform},  Capabilities: {caps}\n\
                     Interface: {},  Port ID (outgoing port): {port}\nHoldtime : 142 sec\n\n\
                     Version :\nSimulated\n\nadvertisement version: 2\n\n",
                    link.name.for_os(self.spec.os)
                )
            } else {
                writeln!(t, "{id:<16} {:<17} 142         R S I     {port}", link.name.short())
            };
        }
        let _ = writeln!(t, "\nTotal cdp entries displayed : {count}");
        t
    }

    pub(crate) fn show_lldp(&self, st: &State) -> String {
        let mut t = String::new();
        let mut count = 0;
        for (link, e) in self.live(st) {
            let (name, about, caps, port, address, chassis) = match e {
                Endpoint::Camera { mac, name } => (
                    name.clone(),
                    "AXIS P3245-V Network Camera",
                    "S",
                    "eth0".to_string(),
                    "10.10.40.21",
                    mac.as_str(),
                ),
                Endpoint::Network { name, port, platform, router: false, address } => {
                    let short = IfName::parse(port).map_or_else(|| port.clone(), |p| p.short());
                    (
                        format!("{name}.lab.example"),
                        *platform,
                        "B,R",
                        short,
                        address.as_str(),
                        "0011.2200.0000",
                    )
                }
                Endpoint::Server { mac, name } => (
                    name.clone(),
                    "VMware ESXi 8.0.3",
                    "B",
                    "vmnic0".into(),
                    "10.30.20.11",
                    mac.as_str(),
                ),
                _ => continue,
            };
            count += 1;
            let _ = write!(
                t,
                "------------------------------------------------\nLocal Intf: {}\nChassis id: {chassis}\n\
                 Port id: {port}\nPort Description - not advertised\nSystem Name: {name}\n\n\
                 System Description: \n{about}\n\nTime remaining: 95 seconds\nSystem Capabilities: {caps}\n\
                 Enabled Capabilities: {caps}\nManagement Addresses:\n    IP: {address}\n\n",
                link.name.short()
            );
        }
        let _ = writeln!(t, "\nTotal entries displayed: {count}");
        t
    }

    pub(crate) fn show_macs(&self, st: &State, only: Option<&IfName>) -> String {
        let mut rows: Vec<(u16, &str, String)> = Vec::new();
        for (link, e) in
            self.live(st).into_iter().filter(|(l, _)| only.is_none_or(|o| *o == l.name))
        {
            let vlan = layer2(&st.running, &link.name).vlan;
            let short = link.name.short();
            match e {
                Endpoint::Pc { mac }
                | Endpoint::Printer { mac }
                | Endpoint::Camera { mac, .. }
                | Endpoint::AccessPoint { mac, .. }
                | Endpoint::Server { mac, .. } => rows.push((vlan, mac, short)),
                Endpoint::Phone { mac, pc, .. } => {
                    rows.push((120, mac, short.clone()));
                    rows.extend(pc.iter().map(|pc| (vlan, pc.as_str(), short.clone())));
                }
                Endpoint::Hub { macs } => {
                    rows.extend(macs.iter().map(|m| (vlan, m.as_str(), short.clone())));
                }
                Endpoint::Network { .. } => {}
            }
        }
        rows.sort();
        if self.spec.os == OsFamily::NxOs {
            let mut t = String::from(
                "Legend: \n        * - primary entry, G - Gateway MAC\n\
                 \x20  VLAN     MAC Address      Type      age     Secure NTFY Ports\n\
                 ---------+-----------------+--------+---------+------+----+------------------\n",
            );
            for (vlan, mac, port) in rows {
                let _ =
                    writeln!(t, "* {vlan:>4}     {mac}   dynamic  0         F      F    {port}");
            }
            return t;
        }
        let mut t = String::from(
            "          Mac Address Table\n-------------------------------------------\n\n\
             Vlan    Mac Address       Type        Ports\n----    -----------       --------    -----\n\
             \x20All    0100.0ccc.cccc    STATIC      CPU\n",
        );
        for (vlan, mac, port) in &rows {
            let _ = writeln!(t, "{vlan:>4}    {mac}    DYNAMIC     {port}");
        }
        let _ = writeln!(t, "Total Mac Addresses for this criterion: {}", rows.len());
        t
    }

    /// `None` on models without inline power.
    pub(crate) fn show_power(&self, st: &State) -> Option<String> {
        let powered = ["48P", "24P", "48UXM", "48FPD"].iter().any(|k| self.spec.model.contains(k));
        if !powered {
            return None;
        }
        let budget = 715.0 * f64::from(self.spec.members);
        let (mut rows, mut used) = (String::new(), 0.0);
        for l in self.spec.links.iter().filter(|l| !l.name.is_uplink_module()) {
            let never = layer2(&st.running, &l.name).has("power inline never");
            let live = self.status(st, &l.name) == PortStatus::Connected && !never;
            let (oper, watts, device, class) = match &l.endpoint {
                Some(Endpoint::Phone { .. }) if live => ("on", 6.3, "IP Phone 8845", "2"),
                Some(Endpoint::Camera { .. }) if live => ("on", 7.0, "AXIS P3245-V", "3"),
                Some(Endpoint::AccessPoint { watts, .. }) if live => {
                    ("on", *watts, "C9120AXI-B", "4")
                }
                _ if l.poe_fault => ("faulty", 0.0, "n/a", "n/a"),
                _ => ("off", 0.0, "n/a", "n/a"),
            };
            used += watts;
            let admin = if never { "never" } else { "auto" };
            let short = l.name.short();
            let _ = writeln!(
                rows,
                "{short:<9} {admin:<6} {oper:<10} {watts:<7.1} {device:<19} {class:<5} 30.0 "
            );
        }
        let left = budget - used;
        Some(format!(
            "\nModule   Available     Used     Remaining\n          (Watts)     (Watts)    (Watts) \n\
             ------   ---------   --------   ---------\n1           {budget:.1}      {used:.1}       {left:.1}\n\
             Interface Admin  Oper       Power   Device              Class Max\n\
             \x20                           (Watts)                            \n\
             --------- ------ ---------- ------- ------------------- ----- ----\n{rows}"
        ))
    }

    pub(crate) fn show_sessions(&self, st: &State) -> String {
        let mut rows: Vec<String> = Vec::new();
        for (link, e) in self.live(st) {
            let l2 = layer2(&st.running, &link.name);
            if !l2.lines.iter().any(|l| l.text.ends_with("port-control auto")) {
                continue;
            }
            let (dot1x, mab) = (l2.has("dot1x pae authenticator"), l2.has("mab"));
            let endpoints: Vec<(&str, bool, &str)> = match e {
                Endpoint::Pc { mac } => vec![(mac, true, "DATA")],
                Endpoint::Printer { mac } | Endpoint::Camera { mac, .. } => {
                    vec![(mac, false, "DATA")]
                }
                Endpoint::Phone { mac, pc, .. } => std::iter::once((mac.as_str(), false, "VOICE"))
                    .chain(pc.iter().map(|pc| (pc.as_str(), true, "DATA")))
                    .collect(),
                Endpoint::Hub { macs } => vec![(&macs[0], false, "DATA")],
                _ => vec![],
            };
            for (mac, supplicant, domain) in endpoints {
                let method = match (supplicant && dot1x, mab) {
                    (true, _) => "dot1x",
                    (_, true) => "mab",
                    _ => "N/A",
                };
                let state = if method == "N/A" { "Unauth" } else { "Auth" };
                rows.push(format!(
                    "{:<24} {mac} {method:<7} {domain:<7} {state:<11} 0A0A000B{:08X}{:08X}",
                    link.name.short(),
                    rows.len() + 1,
                    link.name.port_number().unwrap_or(0)
                ));
            }
        }
        let count = rows.len();
        format!(
            "Interface                MAC Address    Method  Domain  Status Fg  Session ID\n{}\n{}\n\nSession count = {count}\n\n\
             Key to Session Events Status Flags:\n  A - Applying Policy (multi-line status for details)\n",
            "-".repeat(92),
            rows.join("\n")
        )
    }

    pub(crate) fn show_stp(&self, st: &State) -> String {
        let host = self.spec.hostname.as_str();
        let is_root_bridge = matches!(host, "HQ-DSW01" | "DC-NSW01");
        let mut t = String::new();
        for vlan in [10u16, 20] {
            let this = if is_root_bridge { "\n             This bridge is the root" } else { "" };
            let _ = write!(
                t,
                "\nVLAN{vlan:04}\n  Spanning tree enabled protocol rstp\n  Root ID    Priority    {}\n\
                 \x20            Address     0011.2200.0001{this}\n\n\
                 Interface           Role Sts Cost      Prio.Nbr Type\n\
                 ------------------- ---- --- --------- -------- --------------------------------\n",
                4096 + vlan
            );
            let mut bundles = Vec::new();
            for l in
                self.spec.links.iter().filter(|l| self.status(st, &l.name) == PortStatus::Connected)
            {
                let l2 = layer2(&st.running, &l.name);
                if !l2.trunk && l2.vlan != vlan {
                    continue;
                }
                let label = match bundle_of(host, &l.name) {
                    Some(ch) if bundles.contains(&ch) => continue,
                    Some(ch) => {
                        bundles.push(ch);
                        format!("Po{ch}")
                    }
                    None => l.name.short(),
                };
                let role = if leads_to_root(host, &l.name) { "Root" } else { "Desg" };
                let (cost, kind) = if l2.trunk { (2000, "P2p ") } else { (20000, "P2p Edge ") };
                let number = l.name.port_number().unwrap_or(0);
                let _ = writeln!(t, "{label:<19} {role} FWD {cost:<9} 128.{number:<4} {kind}");
            }
        }
        t
    }

    pub(crate) fn show_stack(&self) -> String {
        let mut t = format!(
            "Switch/Stack Mac Address : 0011.2200.1100 - Local Mac Address\nMac persistency wait time: Indefinite\n\
             \x20                                            H/W   Current\n\
             Switch#   Role    Mac Address     Priority Version  State \n{}\n",
            "-".repeat(85)
        );
        for n in 1..=self.spec.members {
            let (star, role) = match n {
                1 => ('*', "Active"),
                2 => (' ', "Standby"),
                _ => (' ', "Member"),
            };
            let _ = writeln!(
                t,
                "{star}{n:<8} {role:<8} 0011.2200.{n}{n}00     {:<6} V02     Ready                ",
                16 - n
            );
        }
        t
    }

    pub(crate) fn show_brief(&self, st: &State) -> String {
        let mut t = String::from(
            "Interface              IP-Address      OK? Method Status                Protocol\n",
        );
        for (name, node) in st.running.interfaces() {
            let ip = node
                .value("ip address")
                .and_then(|v| v.split(' ').next())
                .filter(|v| !v.is_empty())
                .unwrap_or("unassigned");
            let (state, protocol) = match self.status(st, &name) {
                PortStatus::Connected => ("up", "up"),
                PortStatus::AdminDown => ("administratively down", "down"),
                _ => ("down", "down"),
            };
            let _ =
                writeln!(t, "{:<22} {ip:<15} YES NVRAM  {state:<21} {protocol}", name.to_string());
        }
        t
    }

    pub(crate) fn show_inventory(&self) -> String {
        let model = self.spec.model;
        let mut t = String::new();
        for (i, serial) in self.spec.serials.iter().enumerate() {
            let n = i + 1;
            let _ = write!(
                t,
                "NAME: \"Switch {n}\", DESCR: \"{model}\"\nPID: {model:<18}, VID: V02  , SN: {serial}\n\n"
            );
        }
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ages_match_the_formats_cisco_prints() {
        assert_eq!(age(62), "00:01:02");
        assert_eq!(age(26 * 3600), "1d02h");
        assert_eq!(age(23 * DAY), "3w2d");
        assert_eq!(age(YEAR + 12 * WEEK), "1y12w");
        assert_eq!(nx_age(87 * DAY), "12week(s) 3day(s)");
        assert_eq!(
            uptime(YEAR + 12 * WEEK + 3 * DAY + 4 * 3600 + 60),
            "1 year, 12 weeks, 3 days, 4 hours, 1 minute"
        );
    }
}
