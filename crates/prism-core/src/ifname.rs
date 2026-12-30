//! Interface identity.
//!
//! Cisco devices spell the same port several ways: `GigabitEthernet1/0/1` in the
//! configuration, `Gi1/0/1` in `show interfaces status`, `Eth1/5` on NX-OS. PRISM
//! keys everything on one canonical form so a port's configuration, counters,
//! neighbors and endpoints always meet on the same row.

use serde::{Deserialize, Serialize};
use std::fmt;
use ts_rs::TS;

use crate::model::OsFamily;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum IfKind {
    FastEthernet,
    GigabitEthernet,
    TwoGigabitEthernet,
    FiveGigabitEthernet,
    TenGigabitEthernet,
    TwentyFiveGigE,
    FortyGigabitEthernet,
    FiftyGigE,
    HundredGigE,
    FourHundredGigE,
    Ethernet,
    AppGigabitEthernet,
    PortChannel,
    Vlan,
    Loopback,
    Tunnel,
    Management,
    Nve,
    Bdi,
    Serial,
    Bluetooth,
    Null,
}

/// `(full name, abbreviations, kind)`. Abbreviations are exactly the ones IOS,
/// IOS XE and NX-OS print, so `Tw` (2.5G) and `Twe` (25G) never collide.
const NAMES: &[(&str, &[&str], IfKind)] = &[
    ("FastEthernet", &["fa", "fas"], IfKind::FastEthernet),
    ("GigabitEthernet", &["gi", "gig", "gige"], IfKind::GigabitEthernet),
    ("TwoGigabitEthernet", &["tw", "two"], IfKind::TwoGigabitEthernet),
    ("FiveGigabitEthernet", &["fi", "fiv", "five"], IfKind::FiveGigabitEthernet),
    ("TenGigabitEthernet", &["te", "ten", "tengig"], IfKind::TenGigabitEthernet),
    ("TwentyFiveGigE", &["twe", "twentyfivegigabitethernet"], IfKind::TwentyFiveGigE),
    ("FortyGigabitEthernet", &["fo", "for", "forty"], IfKind::FortyGigabitEthernet),
    ("FiftyGigE", &["fif", "fifty"], IfKind::FiftyGigE),
    ("HundredGigE", &["hu", "hun", "hundredgigabitethernet"], IfKind::HundredGigE),
    ("FourHundredGigE", &["fou", "f"], IfKind::FourHundredGigE),
    ("Ethernet", &["e", "et", "eth"], IfKind::Ethernet),
    ("AppGigabitEthernet", &["ap", "app"], IfKind::AppGigabitEthernet),
    ("Port-channel", &["po", "portchannel", "port-channel"], IfKind::PortChannel),
    ("Vlan", &["vl"], IfKind::Vlan),
    ("Loopback", &["lo"], IfKind::Loopback),
    ("Tunnel", &["tu"], IfKind::Tunnel),
    ("mgmt", &["ma", "management"], IfKind::Management),
    ("nve", &["nv"], IfKind::Nve),
    ("BDI", &["bd"], IfKind::Bdi),
    ("Serial", &["se"], IfKind::Serial),
    ("Bluetooth", &["bl"], IfKind::Bluetooth),
    ("Null", &["nu"], IfKind::Null),
];

impl IfKind {
    /// A front-panel port that a cable can plug into.
    pub fn is_physical(self) -> bool {
        use IfKind::*;
        matches!(
            self,
            FastEthernet
                | GigabitEthernet
                | TwoGigabitEthernet
                | FiveGigabitEthernet
                | TenGigabitEthernet
                | TwentyFiveGigE
                | FortyGigabitEthernet
                | FiftyGigE
                | HundredGigE
                | FourHundredGigE
                | Ethernet
        )
    }

    /// Nominal speed in Mbit/s, when the interface name implies one.
    pub fn nominal_mbps(self) -> Option<u32> {
        use IfKind::*;
        Some(match self {
            FastEthernet => 100,
            GigabitEthernet | AppGigabitEthernet => 1_000,
            TwoGigabitEthernet => 2_500,
            FiveGigabitEthernet => 5_000,
            TenGigabitEthernet => 10_000,
            TwentyFiveGigE => 25_000,
            FortyGigabitEthernet => 40_000,
            FiftyGigE => 50_000,
            HundredGigE => 100_000,
            FourHundredGigE => 400_000,
            _ => return None,
        })
    }

    fn full(self) -> &'static str {
        NAMES.iter().find(|(_, _, k)| *k == self).map_or("", |(n, _, _)| n)
    }

    fn short(self) -> &'static str {
        match self {
            IfKind::FastEthernet => "Fa",
            IfKind::GigabitEthernet => "Gi",
            IfKind::TwoGigabitEthernet => "Tw",
            IfKind::FiveGigabitEthernet => "Fi",
            IfKind::TenGigabitEthernet => "Te",
            IfKind::TwentyFiveGigE => "Twe",
            IfKind::FortyGigabitEthernet => "Fo",
            IfKind::FiftyGigE => "Fif",
            IfKind::HundredGigE => "Hu",
            IfKind::FourHundredGigE => "Fou",
            IfKind::Ethernet => "Eth",
            IfKind::AppGigabitEthernet => "Ap",
            IfKind::PortChannel => "Po",
            IfKind::Vlan => "Vl",
            IfKind::Loopback => "Lo",
            IfKind::Tunnel => "Tu",
            IfKind::Management => "mgmt",
            IfKind::Nve => "nve",
            IfKind::Bdi => "BDI",
            IfKind::Serial => "Se",
            IfKind::Bluetooth => "Bl",
            IfKind::Null => "Nu",
        }
    }
}

/// A parsed interface name. Ordering is natural: `Gi1/0/2` sorts before `Gi1/0/10`.
/// Serializes as its canonical long name.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(into = "String", try_from = "String")]
pub struct IfName {
    pub kind: IfKind,
    pub path: Vec<u16>,
    pub sub: Option<u32>,
}

impl IfName {
    /// Parse any spelling IOS, IOS XE or NX-OS uses. Returns `None` for text that
    /// is not an interface name, so callers never invent ports from noise.
    pub fn parse(input: &str) -> Option<Self> {
        let s = input.trim();
        let split = s.find(|c: char| c.is_ascii_digit())?;
        let (alpha, digits) = s.split_at(split);
        let alpha = alpha.trim().to_ascii_lowercase();
        if alpha.is_empty() {
            return None;
        }
        let kind = NAMES.iter().find_map(|(full, abbr, kind)| {
            (full.eq_ignore_ascii_case(&alpha) || abbr.contains(&alpha.as_str())).then_some(*kind)
        })?;

        let (main, sub) = match digits.split_once('.') {
            Some((m, s)) => (m, Some(s.trim().parse().ok()?)),
            None => (digits, None),
        };
        let path = main
            .trim()
            .split('/')
            .map(|p| p.trim().parse::<u16>().ok())
            .collect::<Option<Vec<_>>>()?;
        if path.is_empty() || path.len() > 4 {
            return None;
        }
        Some(Self { kind, path, sub })
    }

    fn numbers(&self) -> String {
        let mut out = self.path.iter().map(u16::to_string).collect::<Vec<_>>().join("/");
        if let Some(sub) = self.sub {
            out.push('.');
            out.push_str(&sub.to_string());
        }
        out
    }

    /// `Gi1/0/1`
    pub fn short(&self) -> String {
        format!("{}{}", self.kind.short(), self.numbers())
    }

    /// The spelling used in configuration on the given platform.
    pub fn for_os(&self, os: OsFamily) -> String {
        if os == OsFamily::NxOs {
            let prefix = match self.kind {
                IfKind::PortChannel => "port-channel",
                IfKind::Loopback => "loopback",
                other => other.full(),
            };
            return format!("{prefix}{}", self.numbers());
        }
        self.to_string()
    }

    /// Stack member or line card, when the name carries one (`Gi2/0/14` → 2).
    pub fn member(&self) -> Option<u16> {
        (self.kind.is_physical() && self.path.len() >= 2).then(|| self.path[0])
    }

    pub fn port_number(&self) -> Option<u16> {
        self.path.last().copied()
    }

    /// Uplink-module ports sit in a non-zero middle slot on stackable Catalysts
    /// (`Te1/1/1`), whereas downlinks are always slot 0 (`Gi1/0/1`).
    pub fn is_uplink_module(&self) -> bool {
        self.kind.is_physical() && self.path.len() == 3 && self.path[1] > 0
    }

    /// Dedicated out-of-band port: `mgmt0`, `GigabitEthernet0/0` on Catalyst 9000,
    /// `FastEthernet0` on older Catalysts.
    pub fn is_management(&self) -> bool {
        match self.kind {
            IfKind::Management => true,
            IfKind::GigabitEthernet => self.path == [0, 0],
            IfKind::FastEthernet => self.path == [0],
            _ => false,
        }
    }

    /// Sort key that orders names naturally inside SQLite.
    pub fn sort_key(&self) -> String {
        let mut key = format!("{:02}", self.kind as u8);
        for p in &self.path {
            key.push_str(&format!(".{p:05}"));
        }
        key.push_str(&format!("~{:05}", self.sub.unwrap_or(0)));
        key
    }
}

impl From<IfName> for String {
    fn from(name: IfName) -> Self {
        name.to_string()
    }
}

impl TryFrom<String> for IfName {
    type Error = String;
    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::parse(&text).ok_or_else(|| format!("{text:?} is not an interface name"))
    }
}

impl fmt::Display for IfName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.kind.full(), self.numbers())
    }
}

/// Canonical long name, or the trimmed input when it is not an interface name.
pub fn canonical(input: &str) -> String {
    IfName::parse(input).map_or_else(|| input.trim().to_string(), |n| n.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(s: &str) -> IfName {
        IfName::parse(s).unwrap_or_else(|| panic!("{s:?} should parse"))
    }

    #[test]
    fn every_spelling_of_a_port_is_the_same_port() {
        for (a, b) in [
            ("GigabitEthernet1/0/1", "Gi1/0/1"),
            ("gigabitethernet 1/0/1", "GI1/0/1"),
            ("TenGigabitEthernet1/1/1", "Te1/1/1"),
            ("Ethernet1/49", "Eth1/49"),
            ("port-channel10", "Po10"),
            ("Port-channel10", "po10"),
            ("loopback0", "Lo0"),
            ("Vlan20", "Vl20"),
            ("HundredGigE1/0/49", "Hu1/0/49"),
        ] {
            assert_eq!(n(a), n(b), "{a} vs {b}");
        }
    }

    #[test]
    fn two_and_twenty_five_gig_do_not_collide() {
        assert_eq!(n("Tw1/0/1").kind, IfKind::TwoGigabitEthernet);
        assert_eq!(n("Twe1/0/1").kind, IfKind::TwentyFiveGigE);
        assert_eq!(n("TwoGigabitEthernet1/0/1").to_string(), "TwoGigabitEthernet1/0/1");
        assert_eq!(n("Fi1/0/1").kind, IfKind::FiveGigabitEthernet);
        assert_eq!(n("Fo1/1/1").kind, IfKind::FortyGigabitEthernet);
    }

    #[test]
    fn sorts_naturally_in_memory_and_in_sql() {
        let mut v = [n("Gi1/0/10"), n("Gi1/0/2"), n("Te1/1/1"), n("Gi2/0/1")];
        v.sort();
        let names: Vec<_> = v.iter().map(IfName::short).collect();
        assert_eq!(names, ["Gi1/0/2", "Gi1/0/10", "Gi2/0/1", "Te1/1/1"]);
        assert!(n("Gi1/0/2").sort_key() < n("Gi1/0/10").sort_key());
        assert!(n("Gi1/0/48").sort_key() < n("Gi2/0/1").sort_key());
    }

    #[test]
    fn rejects_text_that_is_not_an_interface() {
        for s in ["", "Port", "Total 12", "1/0/1", "VLAN Name", "Gi1/0/x", "CPU", "Switch 1"] {
            assert!(IfName::parse(s).is_none(), "{s:?} should not parse");
        }
    }

    #[test]
    fn platform_spelling_and_position() {
        assert_eq!(n("Po5").for_os(OsFamily::NxOs), "port-channel5");
        assert_eq!(n("Po5").for_os(OsFamily::IosXe), "Port-channel5");
        assert!(n("Te1/1/3").is_uplink_module());
        assert!(!n("Gi1/0/3").is_uplink_module());
        assert!(n("Gi0/0").is_management());
        assert!(n("mgmt0").is_management());
        assert!(n("Fa0").is_management() && !n("Fa0/1").is_management());
        assert_eq!(n("Gi3/0/7").member(), Some(3));
        assert_eq!(n("Vlan20").member(), None);
        assert_eq!(n("Gi1/0/1.100").to_string(), "GigabitEthernet1/0/1.100");
    }
}
