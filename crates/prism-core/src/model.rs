//! Shared vocabulary: what PRISM knows about a device and its ports.
//!
//! One rule runs through every type here: *not observed* is never the same as
//! *not there*. Anything a device did not tell us is `None` or carries a
//! [`ProbeState`], so an analysis can say "unknown" instead of guessing.

use crate::time::Moment;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use ts_rs::TS;

use crate::config::EffectiveLine;
use crate::ifname::IfName;

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize, TS,
)]
#[serde(rename_all = "kebab-case")]
pub enum OsFamily {
    Ios,
    IosXe,
    NxOs,
    #[default]
    Unknown,
}

impl OsFamily {
    pub fn label(self) -> &'static str {
        match self {
            Self::Ios => "IOS",
            Self::IosXe => "IOS XE",
            Self::NxOs => "NX-OS",
            Self::Unknown => "Unknown",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ios => "ios",
            Self::IosXe => "ios-xe",
            Self::NxOs => "nx-os",
            Self::Unknown => "unknown",
        }
    }

    pub fn from_key(s: &str) -> Self {
        match s {
            "ios" => Self::Ios,
            "ios-xe" => Self::IosXe,
            "nx-os" => Self::NxOs,
            _ => Self::Unknown,
        }
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize, TS,
)]
#[serde(rename_all = "kebab-case")]
pub enum Severity {
    #[default]
    Info,
    Low,
    Medium,
    High,
    Critical,
}

impl Severity {
    pub const ALL: [Severity; 5] =
        [Self::Critical, Self::High, Self::Medium, Self::Low, Self::Info];

    pub fn weight(self) -> f64 {
        match self {
            Self::Critical => 10.0,
            Self::High => 6.0,
            Self::Medium => 3.0,
            Self::Low => 1.0,
            Self::Info => 0.25,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Critical => "critical",
        }
    }

    pub fn from_key(s: &str) -> Self {
        Self::ALL.into_iter().find(|v| v.as_str() == s).unwrap_or_default()
    }
}

// ─────────────────────────────── collection ─────────────────────────────────

/// One thing PRISM asks a device for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum Probe {
    Version,
    RunningConfig,
    Interfaces,
    InterfaceStatus,
    ErrDisabled,
    Switchport,
    Vlans,
    EtherChannel,
    Cdp,
    Lldp,
    MacTable,
    PowerInline,
    AccessSessions,
    SpanningTree,
    Stack,
}

impl Probe {
    pub const ALL: [Probe; 15] = [
        Self::Version,
        Self::RunningConfig,
        Self::Interfaces,
        Self::InterfaceStatus,
        Self::ErrDisabled,
        Self::Switchport,
        Self::Vlans,
        Self::EtherChannel,
        Self::Cdp,
        Self::Lldp,
        Self::MacTable,
        Self::PowerInline,
        Self::AccessSessions,
        Self::SpanningTree,
        Self::Stack,
    ];

    /// The read-only command that answers this probe, or `None` where the platform
    /// has no equivalent.
    pub fn command(self, os: OsFamily) -> Option<&'static str> {
        let nx = os == OsFamily::NxOs;
        Some(match self {
            Self::Version => "show version",
            Self::RunningConfig => "show running-config",
            Self::Interfaces if nx => "show interface",
            Self::Interfaces => "show interfaces",
            Self::InterfaceStatus if nx => "show interface status",
            Self::InterfaceStatus => "show interfaces status",
            // `show interface` says it already.
            Self::ErrDisabled if nx => return None,
            Self::ErrDisabled => "show interfaces status err-disabled",
            Self::Switchport if nx => "show interface switchport",
            Self::Switchport => "show interfaces switchport",
            Self::Vlans => "show vlan brief",
            Self::EtherChannel if nx => "show port-channel summary",
            Self::EtherChannel => "show etherchannel summary",
            Self::Cdp => "show cdp neighbors detail",
            Self::Lldp => "show lldp neighbors detail",
            Self::MacTable => "show mac address-table",
            Self::PowerInline if nx => return None,
            Self::PowerInline => "show power inline",
            Self::AccessSessions if nx => return None,
            Self::AccessSessions if os == OsFamily::Ios => "show authentication sessions",
            Self::AccessSessions => "show access-session",
            Self::SpanningTree => "show spanning-tree",
            Self::Stack if nx => return None,
            Self::Stack => "show switch",
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Version => "Software and hardware",
            Self::RunningConfig => "Running configuration",
            Self::Interfaces => "Interface counters",
            Self::InterfaceStatus => "Interface status",
            Self::ErrDisabled => "Reasons for err-disabled ports",
            Self::Switchport => "Switchport modes",
            Self::Vlans => "VLANs",
            Self::EtherChannel => "Port channels",
            Self::Cdp => "CDP neighbors",
            Self::Lldp => "LLDP neighbors",
            Self::MacTable => "MAC address table",
            Self::PowerInline => "PoE",
            Self::AccessSessions => "Authentication sessions",
            Self::SpanningTree => "Spanning tree",
            Self::Stack => "Stack members",
        }
    }
}

/// What happened when a probe ran. Only `Observed` lets an analysis treat an
/// empty answer as "none".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum ProbeState {
    Observed,
    /// The device does not support the command.
    Unsupported,
    /// The command was refused (AAA) or failed.
    Failed,
    #[default]
    NotCollected,
}

pub type Coverage = BTreeMap<Probe, ProbeState>;

pub fn observed(coverage: &Coverage, probe: Probe) -> bool {
    coverage.get(&probe) == Some(&ProbeState::Observed)
}

/// Elapsed time as the device reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case", tag = "kind", content = "secs")]
pub enum Age {
    Never,
    Ago(u64),
}

// ───────────────────────────────── devices ──────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StackMember {
    pub number: u16,
    pub role: String,
    pub state: String,
    pub model: Option<String>,
    pub serial: Option<String>,
    pub mac: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Vlan {
    pub id: u16,
    pub name: String,
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DeviceFacts {
    pub hostname: String,
    pub os: OsFamily,
    pub version: Option<String>,
    pub image: Option<String>,
    pub model: Option<String>,
    pub serial: Option<String>,
    pub uptime_secs: Option<u64>,
    pub reload_reason: Option<String>,
    pub members: Vec<StackMember>,
    pub vlans: Vec<Vlan>,
}

// ────────────────────────────────── ports ───────────────────────────────────

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize, TS,
)]
#[serde(rename_all = "kebab-case")]
pub enum PortStatus {
    Connected,
    NotConnected,
    AdminDown,
    ErrDisabled,
    #[default]
    Unknown,
}

impl PortStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Connected => "connected",
            Self::NotConnected => "not-connected",
            Self::AdminDown => "admin-down",
            Self::ErrDisabled => "err-disabled",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum Duplex {
    Full,
    Half,
    Auto,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum PortMode {
    Access,
    Trunk,
    Dynamic,
    Routed,
    #[default]
    Unknown,
}

/// What a port is for, derived from evidence rather than from its name alone.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize, TS,
)]
#[serde(rename_all = "kebab-case")]
pub enum PortRole {
    Access,
    AccessVoice,
    AccessPoint,
    Uplink,
    Trunk,
    ChannelMember,
    PortChannel,
    Routed,
    Svi,
    Loopback,
    Tunnel,
    Management,
    Internal,
    #[default]
    Unconfigured,
}

impl PortRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Access => "access",
            Self::AccessVoice => "access-voice",
            Self::AccessPoint => "access-point",
            Self::Uplink => "uplink",
            Self::Trunk => "trunk",
            Self::ChannelMember => "channel-member",
            Self::PortChannel => "port-channel",
            Self::Routed => "routed",
            Self::Svi => "svi",
            Self::Loopback => "loopback",
            Self::Tunnel => "tunnel",
            Self::Management => "management",
            Self::Internal => "internal",
            Self::Unconfigured => "unconfigured",
        }
    }

    /// Faces an endpoint: where identity, hygiene and reclaim policy apply.
    pub fn is_edge(self) -> bool {
        matches!(self, Self::Access | Self::AccessVoice | Self::Unconfigured)
    }

    /// Carries other people's traffic: never touched without extra scrutiny.
    pub fn is_infrastructure(self) -> bool {
        matches!(
            self,
            Self::Uplink
                | Self::Trunk
                | Self::ChannelMember
                | Self::PortChannel
                | Self::Routed
                | Self::Management
                | Self::AccessPoint
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Counters {
    pub in_packets: u64,
    pub out_packets: u64,
    pub in_bytes: u64,
    pub out_bytes: u64,
    pub in_errors: u64,
    pub out_errors: u64,
    pub crc: u64,
    pub collisions: u64,
    pub out_drops: u64,
    pub in_bps: u64,
    pub out_bps: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum PoeState {
    Delivering,
    Off,
    Fault,
    Denied,
    Disabled,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Poe {
    pub state: PoeState,
    pub watts: f64,
    pub max_watts: Option<f64>,
    pub device: Option<String>,
    pub class: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum NeighborKind {
    Switch,
    Router,
    AccessPoint,
    Phone,
    Camera,
    Server,
    Other,
}

impl NeighborKind {
    pub fn is_network(self) -> bool {
        matches!(self, Self::Switch | Self::Router)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Neighbor {
    pub protocol: String,
    pub name: String,
    pub port: Option<String>,
    pub platform: Option<String>,
    pub address: Option<String>,
    pub kind: NeighborKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MacEntry {
    pub mac: String,
    pub vlan: Option<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AuthSession {
    pub mac: String,
    pub method: String,
    pub domain: String,
    pub authorized: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PortFacts {
    #[ts(type = "string")]
    pub name: IfName,
    pub description: Option<String>,
    pub status: PortStatus,
    pub err_reason: Option<String>,
    pub speed_mbps: Option<u32>,
    pub duplex: Option<Duplex>,
    pub media: Option<String>,
    pub mtu: Option<u32>,
    pub mac: Option<String>,
    pub last_input: Option<Age>,
    pub last_output: Option<Age>,
    pub last_flap: Option<Age>,
    pub counters: Option<Counters>,
    pub mode: PortMode,
    pub access_vlan: Option<u16>,
    pub voice_vlan: Option<u16>,
    pub native_vlan: Option<u16>,
    pub trunk_vlans: Option<String>,
    #[ts(type = "string | null")]
    pub channel: Option<IfName>,
    pub stp_root: bool,
    pub poe: Option<Poe>,
    pub neighbors: Vec<Neighbor>,
    pub macs: Vec<MacEntry>,
    pub sessions: Vec<AuthSession>,
    pub config: Vec<EffectiveLine>,
}

impl PortFacts {
    pub fn new(name: IfName) -> Self {
        Self {
            name,
            description: None,
            status: PortStatus::Unknown,
            err_reason: None,
            speed_mbps: None,
            duplex: None,
            media: None,
            mtu: None,
            mac: None,
            last_input: None,
            last_output: None,
            last_flap: None,
            counters: None,
            mode: PortMode::Unknown,
            access_vlan: None,
            voice_vlan: None,
            native_vlan: None,
            trunk_vlans: None,
            channel: None,
            stp_root: false,
            poe: None,
            neighbors: Vec::new(),
            macs: Vec::new(),
            sessions: Vec::new(),
            config: Vec::new(),
        }
    }

    pub fn has_config(&self, line: &str) -> bool {
        self.config.iter().any(|l| l.text.eq_ignore_ascii_case(line))
    }

    pub fn config_starts(&self, prefix: &str) -> bool {
        self.config
            .iter()
            .any(|l| l.text.get(..prefix.len()).is_some_and(|t| t.eq_ignore_ascii_case(prefix)))
    }
}

/// Everything learned from one visit to one device.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub collected_at: Moment,
    pub facts: DeviceFacts,
    pub ports: Vec<PortFacts>,
    pub coverage: Coverage,
    pub config_text: String,
}
