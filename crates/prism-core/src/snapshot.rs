//! Turning one visit's raw command output into facts.
//!
//! Every probe contributes what it saw and records whether it was able to look at
//! all. A device that refuses `show mac address-table` yields ports whose endpoints
//! are *unknown*, not ports with no endpoints.

use crate::time::Moment;
use std::borrow::Cow;
use std::collections::BTreeMap;

use crate::cli;
use crate::config::{Config, EffectiveLine, strip_words};
use crate::ifname::{IfKind, IfName};
use crate::model::*;

/// What came back when a probe ran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeOutput {
    Text(String),
    /// The transport failed or timed out before an answer arrived.
    Failed(String),
}

#[derive(Debug, Clone, Default)]
pub struct Capture {
    pub outputs: BTreeMap<Probe, ProbeOutput>,
}

impl Capture {
    pub fn insert(&mut self, probe: Probe, output: ProbeOutput) {
        self.outputs.insert(probe, output);
    }

    fn state(&self, probe: Probe) -> ProbeState {
        match self.outputs.get(&probe) {
            None => ProbeState::NotCollected,
            Some(ProbeOutput::Failed(_)) => ProbeState::Failed,
            Some(ProbeOutput::Text(t)) => match cli::refusal(t) {
                None => ProbeState::Observed,
                Some(cli::Refusal::Unsupported(_)) => ProbeState::Unsupported,
                Some(_) => ProbeState::Failed,
            },
        }
    }

    pub fn coverage(&self) -> Coverage {
        Probe::ALL.into_iter().map(|p| (p, self.state(p))).collect()
    }

    /// Output of a probe that was genuinely answered.
    pub fn text(&self, probe: Probe) -> Option<&str> {
        match self.outputs.get(&probe) {
            Some(ProbeOutput::Text(t)) if self.state(probe) == ProbeState::Observed => Some(t),
            _ => None,
        }
    }

    /// The running configuration, with the VLANs the device keeps elsewhere.
    pub fn config_text(&self, os: OsFamily) -> Option<Cow<'_, str>> {
        let vlans = self.text(Probe::Vlans).map(vlan_sections).unwrap_or_default();
        Some(with_vlans(self.text(Probe::RunningConfig)?, os, &vlans))
    }

    /// Whether the device has VLANs that it was asked for and did not name.
    pub fn misses_vlans(&self, os: OsFamily) -> bool {
        self.state(Probe::Vlans) == ProbeState::Failed
            && self.text(Probe::RunningConfig).is_some_and(|t| leaves_out_vlans(t, os))
    }
}

/// Whether the VLANs of a switch are missing in `config`. With VTP in server or client mode,
/// IOS keeps them in a file of their own and shows no trace of them.
pub fn leaves_out_vlans(config: &str, os: OsFamily) -> bool {
    os != OsFamily::NxOs
        && !config.lines().any(|l| {
            let numbered = |v: &str| v.starts_with(|c: char| c.is_ascii_digit());
            strip_words(l, "vlan").is_some_and(numbered)
                || strip_words(l, "vtp mode").is_some_and(|m| ["transparent", "off"].contains(&m))
        })
}

/// What `show vlan brief` says, the way a configuration would.
pub fn vlan_sections(brief: &str) -> String {
    let mut out = String::new();
    for v in cli::parse_vlans(brief) {
        // These are always there.
        if matches!(v.id, 1 | 1002..=1005) {
            continue;
        }
        out.push_str(&format!("vlan {}\n", v.id));
        if v.name != format!("VLAN{:04}", v.id) {
            out.push_str(&format!(" name {}\n", v.name));
        }
        if !v.active {
            out.push_str(" state suspend\n");
        }
        out.push_str("!\n");
    }
    out
}

/// `config` with these VLANs, if it leaves out its own.
pub fn with_vlans<'a>(config: &'a str, os: OsFamily, vlans: &str) -> Cow<'a, str> {
    if vlans.is_empty() || !leaves_out_vlans(config, os) {
        return Cow::Borrowed(config);
    }
    // Where IOS has them otherwise.
    let mut at = 0;
    for line in config.split_inclusive('\n') {
        if line.starts_with("interface ") || line.trim_end() == "end" {
            break;
        }
        at += line.len();
    }
    Cow::Owned([&config[..at], vlans, &config[at..]].concat())
}

/// Assemble a capture into facts.
pub fn assemble(capture: &Capture, collected_at: Moment) -> Snapshot {
    let mut facts = capture.text(Probe::Version).map(cli::parse_version).unwrap_or_default();
    if facts.os == OsFamily::Unknown {
        facts.os = cli::os_of_config(capture.text(Probe::RunningConfig).unwrap_or(""));
    }
    let config_text = capture.config_text(facts.os).unwrap_or_default().into_owned();
    let config = Config::parse(&config_text, facts.os);
    if let Some(name) = config.hostname() {
        facts.hostname = name.to_string();
    }

    let mut ports: BTreeMap<IfName, PortFacts> = BTreeMap::new();
    if let Some(t) = capture.text(Probe::Interfaces) {
        ports.extend(cli::parse_interfaces(t).into_iter().map(|p| (p.name.clone(), p)));
    }
    apply_config(&config, &mut ports);
    if let Some(t) = capture.text(Probe::InterfaceStatus) {
        for row in cli::parse_status(t) {
            apply_status(port(&mut ports, &row.name), row);
        }
    }
    if let Some(t) = capture.text(Probe::ErrDisabled) {
        for (name, reason) in cli::parse_err_disabled(t) {
            port(&mut ports, &name).err_reason = Some(reason);
        }
    }
    if let Some(t) = capture.text(Probe::Switchport) {
        for row in cli::parse_switchport(t) {
            let p = port(&mut ports, &row.name);
            if row.mode != PortMode::Unknown {
                p.mode = row.mode;
            }
            p.access_vlan = row.access_vlan.or(p.access_vlan);
            p.voice_vlan = row.voice_vlan.or(p.voice_vlan);
            p.native_vlan = row.native_vlan.or(p.native_vlan);
            p.trunk_vlans = row.trunk_vlans.or(p.trunk_vlans.take());
        }
    }
    if let Some(t) = capture.text(Probe::EtherChannel) {
        for (member, channel) in cli::parse_channels(t) {
            port(&mut ports, &member).channel = Some(channel);
        }
    }
    let neighbors = [(Probe::Cdp, cli::parse_cdp as fn(&str) -> _), (Probe::Lldp, cli::parse_lldp)];
    for (probe, parse) in neighbors {
        for (local, neighbor) in capture.text(probe).map(parse).unwrap_or_default() {
            add_neighbor(port(&mut ports, &local), neighbor);
        }
    }
    if let Some(t) = capture.text(Probe::MacTable) {
        for (local, entry) in cli::parse_mac_table(t) {
            port(&mut ports, &local).macs.push(entry);
        }
    }
    if let Some(t) = capture.text(Probe::PowerInline) {
        for (local, poe) in cli::parse_power_inline(t) {
            port(&mut ports, &local).poe = Some(poe);
        }
    }
    if let Some(t) = capture.text(Probe::AccessSessions) {
        for (local, session) in cli::parse_sessions(t) {
            port(&mut ports, &local).sessions.push(session);
        }
    }
    if let Some(t) = capture.text(Probe::SpanningTree) {
        for root in cli::parse_stp_roots(t) {
            port(&mut ports, &root).stp_root = true;
        }
    }
    if let Some(t) = capture.text(Probe::Vlans) {
        facts.vlans = cli::parse_vlans(t);
    }
    facts.members = members(capture, &facts, &ports);
    ports.retain(|name, _| name.kind != IfKind::Null);

    Snapshot {
        collected_at,
        facts,
        ports: ports.into_values().collect(),
        coverage: capture.coverage(),
        config_text,
    }
}

fn port<'a>(ports: &'a mut BTreeMap<IfName, PortFacts>, name: &IfName) -> &'a mut PortFacts {
    ports.entry(name.clone()).or_insert_with(|| PortFacts::new(name.clone()))
}

fn apply_config(config: &Config, ports: &mut BTreeMap<IfName, PortFacts>) {
    for (name, node) in config.interfaces() {
        let p = port(ports, &name);
        p.config = config.effective_lines(node);
        let chosen = Chosen::of(p);
        p.description = chosen.description.or(p.description.take());
        p.mode = chosen.mode.unwrap_or(p.mode);
        p.access_vlan = chosen.access_vlan;
        p.voice_vlan = chosen.voice_vlan;
        p.native_vlan = chosen.native_vlan;
        p.trunk_vlans = chosen.trunk_vlans;
        if p.status == PortStatus::Unknown && p.has_config("shutdown") {
            p.status = PortStatus::AdminDown;
        }
    }
}

/// What the configuration of a port decides, as opposed to what the switch reports.
struct Chosen {
    description: Option<String>,
    mode: Option<PortMode>,
    access_vlan: Option<u16>,
    voice_vlan: Option<u16>,
    native_vlan: Option<u16>,
    trunk_vlans: Option<String>,
}

impl Chosen {
    fn of(p: &PortFacts) -> Self {
        let value = |prefix: &str| {
            p.config.iter().find_map(|l| {
                let rest = l.text.get(prefix.len()..)?;
                (l.text.get(..prefix.len())?.eq_ignore_ascii_case(prefix) && rest.starts_with(' '))
                    .then(|| rest.trim().to_string())
            })
        };
        let vlan = |prefix: &str| value(prefix).and_then(|v| v.parse::<u16>().ok());
        Self {
            description: value("description"),
            mode: match value("switchport mode").as_deref() {
                Some("access") => Some(PortMode::Access),
                Some("trunk") => Some(PortMode::Trunk),
                Some(m) if m.starts_with("dynamic") => Some(PortMode::Dynamic),
                _ if p.has_config("no switchport") => Some(PortMode::Routed),
                _ if p.name.kind.is_physical() && value("ip address").is_some() => {
                    Some(PortMode::Routed)
                }
                _ => None,
            },
            access_vlan: vlan("switchport access vlan"),
            voice_vlan: vlan("switchport voice vlan"),
            native_vlan: vlan("switchport trunk native vlan"),
            trunk_vlans: value("switchport trunk allowed vlan"),
        }
    }
}

/// The same port with another configuration, for looking ahead. What a command decided goes
/// away with the command. What only the switch knows stays as it was seen.
pub fn reconfigured(p: &PortFacts, config: Vec<EffectiveLine>) -> PortFacts {
    fn settle<T: Clone>(now: Option<T>, was: Option<T>, seen: &Option<T>) -> Option<T> {
        now.or_else(|| seen.clone().filter(|_| was.is_none()))
    }
    let was = Chosen::of(p);
    let mut next = PortFacts { config, ..p.clone() };
    let now = Chosen::of(&next);
    next.description = settle(now.description, was.description, &p.description);
    next.mode = settle(now.mode, was.mode, &Some(p.mode)).unwrap_or(PortMode::Unknown);
    next.access_vlan = settle(now.access_vlan, was.access_vlan, &p.access_vlan);
    next.voice_vlan = settle(now.voice_vlan, was.voice_vlan, &p.voice_vlan);
    next.native_vlan = settle(now.native_vlan, was.native_vlan, &p.native_vlan);
    next.trunk_vlans = settle(now.trunk_vlans, was.trunk_vlans, &p.trunk_vlans);
    if next.has_config("shutdown") {
        next.status = PortStatus::AdminDown;
    } else if p.has_config("shutdown") {
        next.status = PortStatus::NotConnected;
    }
    next
}

fn apply_status(p: &mut PortFacts, row: cli::StatusRow) {
    if row.status != PortStatus::Unknown {
        p.status = row.status;
    }
    p.speed_mbps = row.speed_mbps.or(p.speed_mbps);
    p.duplex = p.duplex.or(row.duplex);
    p.media = p.media.take().or(row.media);
    if row.trunk {
        p.mode = PortMode::Trunk;
    } else if row.routed {
        p.mode = PortMode::Routed;
    } else if p.access_vlan.is_none() {
        p.access_vlan = row.vlan;
    }
}

/// CDP and LLDP often describe the same neighbor; keep one, with the richer facts.
fn add_neighbor(p: &mut PortFacts, new: Neighbor) {
    let twin = p.neighbors.iter_mut().find(|n| n.name.eq_ignore_ascii_case(&new.name));
    match twin {
        Some(known) => {
            if !known.protocol.contains(&new.protocol) {
                known.protocol = format!("{} + {}", known.protocol, new.protocol);
            }
            known.port = known.port.take().or(new.port);
            known.platform = known.platform.take().or(new.platform);
            known.address = known.address.take().or(new.address);
        }
        None => p.neighbors.push(new),
    }
}

fn members(
    capture: &Capture,
    facts: &DeviceFacts,
    ports: &BTreeMap<IfName, PortFacts>,
) -> Vec<StackMember> {
    let models = capture.text(Probe::Version).map(cli::parse_member_models).unwrap_or_default();
    let mut members = capture.text(Probe::Stack).map(cli::parse_stack).unwrap_or_default();
    if members.is_empty() {
        // Platforms without stacking still have a chassis to draw.
        let mut numbers: Vec<u16> = ports.keys().filter_map(IfName::member).collect();
        numbers.sort_unstable();
        numbers.dedup();
        members = numbers
            .into_iter()
            .map(|number| StackMember { number, ..StackMember::default() })
            .collect();
    }
    for m in &mut members {
        m.model = models
            .iter()
            .find(|(n, _)| *n == m.number)
            .map(|(_, model)| model.clone())
            .or_else(|| facts.model.clone());
    }
    if let Some(first) = members.first_mut() {
        first.serial = facts.serial.clone();
    }
    members
}

#[cfg(test)]
mod tests {
    use super::*;

    fn capture(pairs: &[(Probe, &str)]) -> Capture {
        let mut c = Capture::default();
        for (p, t) in pairs {
            c.insert(*p, ProbeOutput::Text((*t).to_string()));
        }
        c
    }

    const VERSION: &str = "Cisco IOS XE Software, Version 17.09.04a\nHQ-ASW01 uptime is 3 weeks\n";

    #[test]
    fn looking_ahead_forgets_only_what_a_command_decided() {
        let lines = |text: &str| {
            let config = Config::parse(&format!("interface Gi1/0/1\n{text}"), OsFamily::IosXe);
            config.effective_interface(&IfName::parse("Gi1/0/1").unwrap())
        };
        let mut seen = PortFacts::new(IfName::parse("Gi1/0/1").unwrap());
        (seen.mode, seen.status) = (PortMode::Dynamic, PortStatus::Connected);
        (seen.access_vlan, seen.speed_mbps) = (Some(20), Some(1000));

        let same = reconfigured(&seen, lines(" speed auto\n"));
        assert_eq!((same.mode, same.access_vlan), (PortMode::Dynamic, Some(20)), "still true");
        assert_eq!((same.status, same.speed_mbps), (PortStatus::Connected, Some(1000)));

        let trunk =
            " description UP\n switchport mode trunk\n switchport access vlan 30\n shutdown\n";
        let set = reconfigured(&seen, lines(trunk));
        assert_eq!((set.mode, set.access_vlan), (PortMode::Trunk, Some(30)));
        assert_eq!((set.status, set.description.as_deref()), (PortStatus::AdminDown, Some("UP")));

        let gone = reconfigured(&set, lines(""));
        assert_eq!((gone.mode, gone.access_vlan), (PortMode::Unknown, None));
        assert_eq!((gone.status, gone.description), (PortStatus::NotConnected, None));
    }

    #[test]
    fn vlans_are_part_of_the_configuration_wherever_the_switch_keeps_them() {
        const BRIEF: &str = "\
VLAN Name                             Status    Ports
---- -------------------------------- --------- -------------------------------
1    default                          active    Gi1/0/3
10   MANAGEMENT                       active
20   VLAN0020                         active    Gi1/0/1, Gi1/0/2
30   OLD LAB                          suspended
1002 fddi-default                     act/unsup
";
        const SERVER: &str = "hostname A\n!\ninterface Gi1/0/1\n shutdown\nend\n";
        let read = |config: &str, vlans: ProbeOutput| {
            let mut c = capture(&[(Probe::Version, VERSION), (Probe::RunningConfig, config)]);
            c.insert(Probe::Vlans, vlans);
            (c.misses_vlans(OsFamily::IosXe), assemble(&c, Moment::now()).config_text)
        };
        let brief = || ProbeOutput::Text(BRIEF.into());
        let (_, text) = read(SERVER, brief());
        assert_eq!(
            text,
            "hostname A\n!\nvlan 10\n name MANAGEMENT\n!\nvlan 20\n!\nvlan 30\n name OLD LAB\n \
             state suspend\n!\ninterface Gi1/0/1\n shutdown\nend\n"
        );
        // Those that show their VLANs are taken at their word.
        for own in ["vlan 10,20\n", "vtp mode transparent\n", "vtp mode off\n"] {
            let config = format!("{own}{SERVER}");
            assert_eq!(read(&config, brief()), (false, config));
        }
        // Not to have seen them is different from there being none.
        assert_eq!(read(SERVER, ProbeOutput::Failed("late".into())), (true, SERVER.into()));
        let unsupported = ProbeOutput::Text("% Invalid input detected at '^' marker.".into());
        assert_eq!(read(SERVER, unsupported), (false, SERVER.into()));
    }

    #[test]
    fn every_source_meets_on_the_same_port() {
        let c = capture(&[
            (Probe::Version, VERSION),
            (
                Probe::RunningConfig,
                "hostname HQ-ASW01\ninterface GigabitEthernet1/0/1\n description Desk 14\n switchport access vlan 20\n switchport mode access\n",
            ),
            (
                Probe::InterfaceStatus,
                "Port         Name               Status       Vlan       Duplex  Speed Type\nGi1/0/1      Desk 14            connected    20         a-full a-1000 10/100/1000BaseTX\n",
            ),
            (Probe::MacTable, "  20    0050.56aa.bbcc    DYNAMIC     Gi1/0/1\n"),
            (
                Probe::PowerInline,
                "Gi1/0/1   auto   on         12.9    IP Phone 8845       2     60.0 \n",
            ),
        ]);
        let s = assemble(&c, Moment::now());
        assert_eq!(s.facts.hostname, "HQ-ASW01");
        assert_eq!(s.ports.len(), 1);
        let p = &s.ports[0];
        assert_eq!(p.description.as_deref(), Some("Desk 14"));
        assert_eq!(
            (p.status, p.mode, p.access_vlan),
            (PortStatus::Connected, PortMode::Access, Some(20))
        );
        assert_eq!((p.macs.len(), p.poe.as_ref().unwrap().watts), (1, 12.9));
        assert_eq!(p.config.len(), 3);
    }

    #[test]
    fn a_refused_probe_is_unknown_not_empty() {
        let mut c = capture(&[
            (Probe::Version, VERSION),
            (Probe::MacTable, "Command authorization failed.\n"),
            (Probe::PowerInline, "        ^\n% Invalid input detected at '^' marker.\n"),
            (Probe::Lldp, "% LLDP is not enabled\n"),
        ]);
        c.insert(Probe::Cdp, ProbeOutput::Failed("timed out".into()));
        let s = assemble(&c, Moment::now());
        assert_eq!(s.coverage[&Probe::MacTable], ProbeState::Failed);
        assert_eq!(s.coverage[&Probe::PowerInline], ProbeState::Unsupported);
        assert_eq!(s.coverage[&Probe::Lldp], ProbeState::Observed, "off is an answer");
        assert_eq!(s.coverage[&Probe::Cdp], ProbeState::Failed);
        assert_eq!(s.coverage[&Probe::Vlans], ProbeState::NotCollected);
    }

    #[test]
    fn cdp_and_lldp_views_of_one_neighbor_merge() {
        let c = capture(&[
            (Probe::Version, VERSION),
            (
                Probe::Cdp,
                "Device ID: HQ-DSW01.corp.example\nPlatform: cisco C9500-24Y4C,  Capabilities: Router Switch IGMP \nInterface: TenGigabitEthernet1/1/1,  Port ID (outgoing port): TwentyFiveGigE1/0/5\n",
            ),
            (
                Probe::Lldp,
                "Local Intf: Te1/1/1\nChassis id: 0011.2233.0000\nPort id: Twe1/0/5\nSystem Name: HQ-DSW01.corp.example\nSystem Capabilities: B,R\n",
            ),
        ]);
        let s = assemble(&c, Moment::now());
        assert_eq!(s.ports[0].neighbors.len(), 1);
        assert_eq!(s.ports[0].neighbors[0].protocol, "CDP + LLDP");
    }
}
