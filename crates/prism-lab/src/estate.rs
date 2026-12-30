//! A believable network: sites, switches, cabling, endpoints and mistakes.
//!
//! Everything is derived from a seed, so the same lab comes up every time and a
//! test failure can be reproduced. All names, addresses and secrets are invented.

use prism_core::ifname::{IfKind, IfName};
use prism_core::model::OsFamily;
use rand::rngs::StdRng;
use rand::{Rng, RngExt, SeedableRng};

/// How a device misbehaves. Real estates always contain a few of these.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Fault {
    #[default]
    None,
    /// Every password is refused.
    RejectsLogin,
    /// Nothing listens on the management address.
    Unreachable,
    /// AAA lets the account look but not configure.
    ReadOnlyAccount,
    /// Accepts everything without complaint, but drops `shutdown` and `ntp server`.
    IgnoresSome,
    /// Only speaks SSH algorithms from another decade.
    LegacySsh,
    /// Logs in at user level; `enable` is needed.
    NeedsEnable,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Endpoint {
    Pc {
        mac: String,
    },
    Phone {
        mac: String,
        name: String,
        pc: Option<String>,
    },
    Printer {
        mac: String,
    },
    Camera {
        mac: String,
        name: String,
    },
    AccessPoint {
        mac: String,
        name: String,
        watts: f64,
    },
    Server {
        mac: String,
        name: String,
    },
    /// A small unmanaged switch someone brought from home.
    Hub {
        macs: Vec<String>,
    },
    /// A managed neighbor, seen through CDP and LLDP.
    Network {
        name: String,
        port: String,
        platform: &'static str,
        router: bool,
        address: String,
    },
}

/// The physical truth about one port.
#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    pub name: IfName,
    pub endpoint: Option<Endpoint>,
    /// Seconds since the port last had a link, measured when the lab starts.
    /// `None` means never since the device started.
    pub quiet: Option<u64>,
    pub err_disabled: Option<&'static str>,
    pub half_duplex: bool,
    /// Bad frames per million received.
    pub bad_ppm: u32,
    /// Average bits per second in each direction.
    pub load: (u64, u64),
    pub poe_fault: bool,
}

impl Link {
    fn idle(name: IfName, quiet: Option<u64>) -> Self {
        Self {
            name,
            endpoint: None,
            quiet,
            err_disabled: None,
            half_duplex: false,
            bad_ppm: 0,
            load: (0, 0),
            poe_fault: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Spec {
    pub hostname: String,
    pub site: String,
    pub role: &'static str,
    pub os: OsFamily,
    pub version: &'static str,
    pub model: &'static str,
    pub members: u16,
    pub address: String,
    pub serials: Vec<String>,
    pub uptime: u64,
    pub fault: Fault,
    pub links: Vec<Link>,
    pub config: String,
}

pub const USERNAME: &str = "prism";
pub const PASSWORD: &str = "lab-only";
pub const ENABLE: &str = "lab-enable";

pub(crate) const DAY: u64 = 86_400;

fn mac(rng: &mut StdRng, oui: &str) -> String {
    let n: u32 = rng.random_range(0..0x00ff_ffff);
    let hex = format!("{oui}{n:06x}");
    format!("{}.{}.{}", &hex[0..4], &hex[4..8], &hex[8..12])
}

fn serial(rng: &mut StdRng, prefix: &str) -> String {
    const LETTERS: &[u8] = b"ABCDEFGHJKLMNPRSTUVWXYZ0123456789";
    let tail: String =
        (0..4).map(|_| LETTERS[rng.random_range(0..LETTERS.len())] as char).collect();
    format!("{prefix}{}{}", rng.random_range(2101..2652), tail)
}

fn port(name: &str) -> IfName {
    IfName::parse(name).expect("lab interface names are valid")
}

/// Front-panel ports of a model, `(downlinks, uplinks)` for one stack member.
pub fn ports_of(model: &str, member: u16) -> (Vec<IfName>, Vec<IfName>) {
    let range = |prefix: &str, slot: &str, a: u16, b: u16| -> Vec<IfName> {
        (a..=b).map(|n| port(&format!("{prefix}{slot}{n}"))).collect()
    };
    let (slot0, slot1) = (format!("{member}/0/"), format!("{member}/1/"));
    match model {
        "C9300-48P" => (range("Gi", &slot0, 1, 48), range("Te", &slot1, 1, 8)),
        "C9300-24P" => (range("Gi", &slot0, 1, 24), range("Te", &slot1, 1, 8)),
        "C9300-48UXM" => {
            let mut down = range("Tw", &slot0, 1, 36);
            down.extend(range("Te", &slot0, 37, 48));
            (down, range("Te", &slot1, 1, 8))
        }
        "C9300L-48P-4X" => (range("Gi", &slot0, 1, 48), range("Te", &slot1, 1, 4)),
        "C9200L-48P-4G" => (range("Gi", &slot0, 1, 48), range("Gi", &slot1, 1, 4)),
        "C9200L-24P-4G" => (range("Gi", &slot0, 1, 24), range("Gi", &slot1, 1, 4)),
        "WS-C3850-48P" => (range("Gi", &slot0, 1, 48), range("Te", &slot1, 1, 4)),
        "WS-C2960X-48FPD-L" => (range("Gi", &slot0, 1, 48), range("Te", &slot0, 1, 2)),
        "C9500-24Y4C" => (range("Twe", &slot0, 1, 24), range("Hu", &slot0, 25, 28)),
        // Fixed Nexus switches number their ports from slot 1.
        _ => (range("Eth", "1/", 1, 48), range("Eth", "1/", 49, 54)),
    }
}

/// How well a switch has been looked after, 0 to 1.
#[derive(Clone, Copy)]
struct Care(f64);

struct Plan {
    host: &'static str,
    site: &'static str,
    role: &'static str,
    model: &'static str,
    members: u16,
    occupancy: f64,
    care: Care,
    fault: Fault,
    uptime_days: u64,
    address: &'static str,
}

#[rustfmt::skip]
const PLANS: &[Plan] = &[
    Plan { host: "HQ-DSW01",  site: "HQ / Tower A",      role: "DISTRIBUTION", model: "C9500-24Y4C",       members: 1, occupancy: 0.0,  care: Care(0.95), fault: Fault::None,            uptime_days: 452, address: "10.10.0.2" },
    Plan { host: "HQ-DSW02",  site: "HQ / Tower A",      role: "DISTRIBUTION", model: "C9500-24Y4C",       members: 1, occupancy: 0.0,  care: Care(0.95), fault: Fault::None,            uptime_days: 452, address: "10.10.0.3" },
    Plan { host: "HQ-ASW01",  site: "HQ / Tower A",      role: "ACCESS",       model: "C9300-48P",         members: 2, occupancy: 0.74, care: Care(0.97), fault: Fault::None,            uptime_days: 452, address: "10.10.0.11" },
    Plan { host: "HQ-ASW02",  site: "HQ / Tower A",      role: "ACCESS",       model: "C9300-48P",         members: 1, occupancy: 0.88, care: Care(0.90), fault: Fault::None,            uptime_days: 211, address: "10.10.0.12" },
    Plan { host: "HQ-ASW03",  site: "HQ / Tower A",      role: "ACCESS",       model: "C9300-48UXM",       members: 1, occupancy: 0.66, care: Care(0.92), fault: Fault::None,            uptime_days: 211, address: "10.10.0.13" },
    Plan { host: "HQ-ASW04",  site: "HQ / Tower A",      role: "ACCESS",       model: "C9300-48P",         members: 3, occupancy: 0.61, care: Care(0.80), fault: Fault::None,            uptime_days: 388, address: "10.10.0.14" },
    Plan { host: "HQ-ASW05",  site: "HQ / Tower B",      role: "ACCESS",       model: "C9300-24P",         members: 1, occupancy: 0.71, care: Care(0.88), fault: Fault::None,            uptime_days: 96,  address: "10.10.0.15" },
    Plan { host: "HQ-ASW06",  site: "HQ / Tower B",      role: "ACCESS",       model: "C9300-48P",         members: 2, occupancy: 0.52, care: Care(0.60), fault: Fault::None,            uptime_days: 603, address: "10.10.0.16" },
    Plan { host: "HQ-ASW07",  site: "HQ / Tower B",      role: "ACCESS",       model: "C9300-48P",         members: 1, occupancy: 0.60, care: Care(0.70), fault: Fault::RejectsLogin,    uptime_days: 120, address: "10.10.0.17" },
    Plan { host: "HQ-ASW08",  site: "HQ / Tower B",      role: "ACCESS",       model: "C9300L-48P-4X",     members: 1, occupancy: 0.57, care: Care(0.75), fault: Fault::NeedsEnable,     uptime_days: 174, address: "10.10.0.18" },
    Plan { host: "PLT-DSW01", site: "Plant 3",           role: "DISTRIBUTION", model: "WS-C3850-48P",      members: 1, occupancy: 0.34, care: Care(0.55), fault: Fault::None,            uptime_days: 987, address: "10.20.0.2" },
    Plan { host: "PLT-ASW01", site: "Plant 3",           role: "ACCESS",       model: "WS-C2960X-48FPD-L", members: 1, occupancy: 0.63, care: Care(0.40), fault: Fault::None,            uptime_days: 987, address: "10.20.0.11" },
    Plan { host: "PLT-ASW02", site: "Plant 3",           role: "ACCESS",       model: "WS-C2960X-48FPD-L", members: 1, occupancy: 0.44, care: Care(0.30), fault: Fault::None,            uptime_days: 731, address: "10.20.0.12" },
    Plan { host: "PLT-ASW03", site: "Plant 3",           role: "ACCESS",       model: "WS-C2960X-48FPD-L", members: 1, occupancy: 0.38, care: Care(0.10), fault: Fault::None,            uptime_days: 1204, address: "10.20.0.13" },
    Plan { host: "PLT-ASW04", site: "Plant 3",           role: "ACCESS",       model: "WS-C2960X-48FPD-L", members: 1, occupancy: 0.55, care: Care(0.35), fault: Fault::ReadOnlyAccount, uptime_days: 731, address: "10.20.0.14" },
    Plan { host: "DEN-ASW01", site: "Branch Denver",     role: "ACCESS",       model: "C9200L-48P-4G",     members: 1, occupancy: 0.69, care: Care(0.85), fault: Fault::None,            uptime_days: 143, address: "10.31.0.11" },
    Plan { host: "DEN-ASW02", site: "Branch Denver",     role: "ACCESS",       model: "C9200L-24P-4G",     members: 1, occupancy: 0.50, care: Care(0.85), fault: Fault::IgnoresSome, uptime_days: 143, address: "10.31.0.12" },
    Plan { host: "AUS-ASW01", site: "Branch Austin",     role: "ACCESS",       model: "C9200L-48P-4G",     members: 1, occupancy: 0.81, care: Care(0.65), fault: Fault::None,            uptime_days: 12,  address: "10.32.0.11" },
    Plan { host: "AUS-ASW02", site: "Branch Austin",     role: "ACCESS",       model: "C9200L-24P-4G",     members: 1, occupancy: 0.40, care: Care(0.65), fault: Fault::Unreachable,     uptime_days: 12,  address: "10.32.0.12" },
    Plan { host: "DC-NSW01",  site: "Data Center East",  role: "CORE",         model: "N9K-C93180YC-FX",   members: 1, occupancy: 0.72, care: Care(0.90), fault: Fault::None,            uptime_days: 412, address: "10.30.0.2" },
    Plan { host: "DC-NSW02",  site: "Data Center East",  role: "CORE",         model: "N9K-C93180YC-FX",   members: 1, occupancy: 0.72, care: Care(0.90), fault: Fault::None,            uptime_days: 412, address: "10.30.0.3" },
    Plan { host: "DC-NSW03",  site: "Data Center East",  role: "ACCESS",       model: "N9K-C93108TC-FX",   members: 1, occupancy: 0.58, care: Care(0.70), fault: Fault::None,            uptime_days: 388, address: "10.30.0.4" },
    Plan { host: "DC-NSW04",  site: "Data Center East",  role: "ACCESS",       model: "N9K-C93108TC-FX",   members: 1, occupancy: 0.47, care: Care(0.40), fault: Fault::LegacySsh,       uptime_days: 1377, address: "10.30.0.5" },
    Plan { host: "HQ-ASW09",  site: "HQ / Warehouse",    role: "ACCESS",       model: "C9300-24P",         members: 1, occupancy: 0.37, care: Care(0.50), fault: Fault::None,            uptime_days: 301, address: "10.10.0.19" },
];

/// `(device, port, device, port)`. The first of a pair of uplinks leads to the root.
#[rustfmt::skip]
const CABLES: &[(&str, &str, &str, &str)] = &[
    ("HQ-DSW01", "Hu1/0/25", "HQ-DSW02", "Hu1/0/25"),
    ("HQ-DSW01", "Hu1/0/26", "HQ-DSW02", "Hu1/0/26"),
    ("HQ-DSW01", "Twe1/0/24", "DC-NSW01", "Eth1/48"),
    ("HQ-DSW02", "Twe1/0/24", "DC-NSW02", "Eth1/48"),
    ("HQ-ASW01", "Te1/1/1", "HQ-DSW01", "Twe1/0/1"),
    ("HQ-ASW01", "Te2/1/1", "HQ-DSW01", "Twe1/0/2"),
    ("HQ-ASW01", "Te1/1/2", "HQ-DSW02", "Twe1/0/1"),
    ("HQ-ASW02", "Te1/1/1", "HQ-DSW01", "Twe1/0/3"),
    ("HQ-ASW02", "Te1/1/2", "HQ-DSW02", "Twe1/0/3"),
    ("HQ-ASW03", "Te1/1/1", "HQ-DSW01", "Twe1/0/4"),
    ("HQ-ASW03", "Te1/1/2", "HQ-DSW02", "Twe1/0/4"),
    ("HQ-ASW04", "Te1/1/1", "HQ-DSW01", "Twe1/0/5"),
    ("HQ-ASW04", "Te3/1/1", "HQ-DSW01", "Twe1/0/6"),
    ("HQ-ASW04", "Te2/1/1", "HQ-DSW02", "Twe1/0/5"),
    ("HQ-ASW05", "Te1/1/1", "HQ-DSW01", "Twe1/0/7"),
    ("HQ-ASW05", "Te1/1/2", "HQ-DSW02", "Twe1/0/7"),
    ("HQ-ASW06", "Te1/1/1", "HQ-DSW01", "Twe1/0/8"),
    ("HQ-ASW06", "Te2/1/1", "HQ-DSW02", "Twe1/0/8"),
    ("HQ-ASW07", "Te1/1/1", "HQ-DSW01", "Twe1/0/9"),
    ("HQ-ASW07", "Te1/1/2", "HQ-DSW02", "Twe1/0/9"),
    ("HQ-ASW08", "Te1/1/1", "HQ-DSW01", "Twe1/0/10"),
    ("HQ-ASW08", "Te1/1/2", "HQ-DSW02", "Twe1/0/10"),
    ("HQ-ASW09", "Te1/1/1", "HQ-ASW05", "Te1/1/8"),
    ("PLT-DSW01", "Te1/1/4", "HQ-DSW01", "Twe1/0/20"),
    ("PLT-ASW01", "Te1/0/1", "PLT-DSW01", "Te1/1/1"),
    ("PLT-ASW02", "Te1/0/1", "PLT-DSW01", "Te1/1/2"),
    ("PLT-ASW03", "Gi1/0/48", "PLT-DSW01", "Gi1/0/47"),
    ("PLT-ASW04", "Te1/0/1", "PLT-DSW01", "Te1/1/3"),
    ("DEN-ASW02", "Gi1/1/1", "DEN-ASW01", "Gi1/1/1"),
    ("AUS-ASW02", "Gi1/1/1", "AUS-ASW01", "Gi1/1/1"),
    ("DC-NSW01", "Eth1/53", "DC-NSW02", "Eth1/53"),
    ("DC-NSW01", "Eth1/54", "DC-NSW02", "Eth1/54"),
    ("DC-NSW03", "Eth1/49", "DC-NSW01", "Eth1/49"),
    ("DC-NSW03", "Eth1/50", "DC-NSW02", "Eth1/49"),
    ("DC-NSW04", "Eth1/49", "DC-NSW01", "Eth1/50"),
    ("DC-NSW04", "Eth1/50", "DC-NSW02", "Eth1/50"),
];

/// Uplinks to things PRISM does not manage: `(device, port, neighbor, port, address)`.
const ROUTERS: &[(&str, &str, &str, &str, &str)] = &[
    ("DEN-ASW01", "Gi1/1/2", "DEN-RTR01", "GigabitEthernet0/0/1", "10.31.0.1"),
    ("AUS-ASW01", "Gi1/1/2", "AUS-RTR01", "GigabitEthernet0/0/1", "10.32.0.1"),
];

/// Bundles: `(device, channel number, members)`.
const BUNDLES: &[(&str, u16, &[&str])] = &[
    ("HQ-DSW01", 100, &["Hu1/0/25", "Hu1/0/26"]),
    ("HQ-DSW02", 100, &["Hu1/0/25", "Hu1/0/26"]),
    ("HQ-ASW01", 1, &["Te1/1/1", "Te2/1/1"]),
    ("HQ-DSW01", 1, &["Twe1/0/1", "Twe1/0/2"]),
    ("HQ-ASW04", 1, &["Te1/1/1", "Te3/1/1"]),
    ("HQ-DSW01", 5, &["Twe1/0/5", "Twe1/0/6"]),
    ("DC-NSW01", 10, &["Eth1/53", "Eth1/54"]),
    ("DC-NSW02", 10, &["Eth1/53", "Eth1/54"]),
];

fn platform_string(model: &str) -> &'static str {
    match model {
        "C9500-24Y4C" => "cisco C9500-24Y4C",
        "C9300-48P" => "cisco C9300-48P",
        "C9300-24P" => "cisco C9300-24P",
        "C9300-48UXM" => "cisco C9300-48UXM",
        "C9300L-48P-4X" => "cisco C9300L-48P-4X",
        "C9200L-48P-4G" => "cisco C9200L-48P-4G",
        "C9200L-24P-4G" => "cisco C9200L-24P-4G",
        "WS-C3850-48P" => "cisco WS-C3850-48P",
        "WS-C2960X-48FPD-L" => "cisco WS-C2960X-48FPD-L",
        "N9K-C93180YC-FX" => "N9K-C93180YC-FX",
        _ => "N9K-C93108TC-FX",
    }
}

fn os_of(model: &str) -> (OsFamily, &'static str) {
    match model {
        "WS-C2960X-48FPD-L" => (OsFamily::Ios, "15.2(7)E7"),
        "WS-C3850-48P" => (OsFamily::IosXe, "16.12.11"),
        m if m.starts_with("N9K") => (OsFamily::NxOs, "9.3(11)"),
        m if m.starts_with("C9200") => (OsFamily::IosXe, "17.09.05"),
        _ => (OsFamily::IosXe, "17.09.04a"),
    }
}

/// Every switch in the default lab, plus `extra` generated access switches for
/// load testing.
pub fn build(seed: u64, extra: usize) -> Vec<Spec> {
    let mut out: Vec<Spec> = PLANS.iter().enumerate().map(|(i, p)| device(p, seed, i)).collect();
    out.extend((0..extra).map(|i| generated(seed, i)));
    out
}

fn generated(seed: u64, i: usize) -> Spec {
    let template = &PLANS[2 + i % 6];
    let mut spec = device(template, seed ^ 0x5eed ^ (i as u64).wrapping_mul(0x9e37_79b9), i + 100);
    let host = format!("SIM-ASW{:04}", i + 1);
    spec.config = spec.config.replace(template.host, &host);
    spec.hostname = host;
    spec.site = format!("Campus {:02} / Building {}", i / 60 + 1, (i / 12) % 5 + 1);
    spec.address = format!("10.{}.{}.{}", 100 + i / 62_500, (i / 250) % 250, i % 250 + 2);
    spec.fault = Fault::None;
    spec
}

fn device(plan: &Plan, seed: u64, index: usize) -> Spec {
    let mut rng = StdRng::seed_from_u64(seed.wrapping_add(index as u64 * 7919));
    let (os, version) = os_of(plan.model);
    let version = if plan.fault == Fault::LegacySsh { "7.0(3)I7(9)" } else { version };
    let uptime = plan.uptime_days * DAY + rng.random_range(3_600..DAY);

    let mut links = Vec::new();
    let mut access: Vec<IfName> = Vec::new();
    for member in 1..=plan.members {
        let (down, up) = ports_of(plan.model, member);
        access.extend(down.iter().cloned());
        links.extend(down.into_iter().chain(up).map(|n| Link::idle(n, None)));
    }

    wire(plan.host, &mut links, &mut rng);
    let mut lines = Vec::new();
    for link in &mut links {
        if link.endpoint.is_none() && access.contains(&link.name) {
            populate(plan, os, link, &mut lines, uptime, &mut rng);
        }
    }

    let prefix = if os == OsFamily::NxOs { "FDO" } else { "FCW" };
    Spec {
        hostname: plan.host.into(),
        site: plan.site.into(),
        role: plan.role,
        os,
        version,
        model: plan.model,
        members: plan.members,
        address: plan.address.into(),
        serials: (0..plan.members).map(|_| serial(&mut rng, prefix)).collect(),
        uptime,
        fault: plan.fault,
        config: crate::template::render(
            plan.host,
            plan.address,
            os,
            version,
            plan.care.0,
            &links,
            &lines,
            &mut rng,
        ),
        links,
    }
}

fn wire(host: &str, links: &mut [Link], rng: &mut StdRng) {
    let mut connect = |name: &str, endpoint: Endpoint, rng: &mut StdRng| {
        let name = port(name);
        if let Some(l) = links.iter_mut().find(|l| l.name == name) {
            l.endpoint = Some(endpoint);
            l.load = (
                rng.random_range(20_000_000..900_000_000),
                rng.random_range(20_000_000..900_000_000),
            );
        }
    };
    for (a, ap, b, bp) in CABLES {
        let (local, remote, far) = match () {
            () if *a == host => (*ap, *bp, *b),
            () if *b == host => (*bp, *ap, *a),
            () => continue,
        };
        let peer = PLANS.iter().find(|p| p.host == far).expect("cables join known devices");
        let (os, _) = os_of(peer.model);
        connect(
            local,
            Endpoint::Network {
                name: far.to_string(),
                port: port(remote).for_os(os),
                platform: platform_string(peer.model),
                router: false,
                address: peer.address.into(),
            },
            rng,
        );
    }
    for (a, ap, name, remote, address) in ROUTERS.iter().filter(|r| r.0 == host) {
        let _ = a;
        connect(
            ap,
            Endpoint::Network {
                name: (*name).to_string(),
                port: (*remote).to_string(),
                platform: "cisco ISR4331/K9",
                router: true,
                address: (*address).to_string(),
            },
            rng,
        );
    }
}

/// Port-channel number for a member port, if it is bundled.
pub fn bundle_of(host: &str, name: &IfName) -> Option<u16> {
    BUNDLES
        .iter()
        .filter(|(h, _, _)| *h == host)
        .find(|(_, _, members)| members.iter().any(|m| port(m) == *name))
        .map(|(_, n, _)| *n)
}

/// Whether this uplink is the forwarding path to the spanning-tree root.
pub fn leads_to_root(host: &str, name: &IfName) -> bool {
    const ROOTS: [&str; 2] = ["HQ-DSW01", "DC-NSW01"];
    !ROOTS.contains(&host)
        && CABLES
            .iter()
            .filter(|c| c.0 == host || c.2 == host)
            .find_map(|(a, ap, b, bp)| {
                let (local, far) = if *a == host { (*ap, *b) } else { (*bp, *a) };
                let upstream = ROOTS.contains(&far)
                    || matches!(far, "PLT-DSW01" | "DEN-ASW01" | "AUS-ASW01" | "HQ-ASW05");
                (upstream && far != host).then(|| port(local))
            })
            .is_some_and(|first| first == *name)
}

/// What a port is meant for, as its configuration describes it.
#[derive(Debug, Clone, PartialEq)]
pub struct PortPlan {
    pub name: IfName,
    pub description: Option<String>,
    pub purpose: Purpose,
    pub parked: bool,
    pub care: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Desk,
    Printer,
    Camera,
    AccessPoint,
    Server,
    Blank,
}

fn populate(
    plan: &Plan,
    os: OsFamily,
    link: &mut Link,
    out: &mut Vec<PortPlan>,
    uptime: u64,
    rng: &mut StdRng,
) {
    let used = rng.random_bool(plan.occupancy);
    let server_room = os == OsFamily::NxOs;
    let n = link.name.port_number().unwrap_or(0);
    let purpose = if plan.role == "DISTRIBUTION" && !used {
        Purpose::Blank
    } else if server_room {
        Purpose::Server
    } else {
        match rng.random_range(0..100) {
            0..70 => Purpose::Desk,
            70..79 => Purpose::Printer,
            79..86 => Purpose::Camera,
            86..93 => Purpose::AccessPoint,
            _ => Purpose::Blank,
        }
    };
    let room =
        |rng: &mut StdRng| format!("{}{:02}", rng.random_range(1..6), rng.random_range(1..60));
    let description = match purpose {
        Purpose::Desk if rng.random_bool(0.72) => Some(match rng.random_range(0..9) {
            0 => format!("CONF ROOM {}", room(rng)),
            1 => format!("LAPTOP DOCK {}", room(rng)),
            2 => "ENTERPRISE SALES POD".into(),
            _ => format!("DESK {}", room(rng)),
        }),
        Purpose::Printer => Some(format!("PRINTER {}", room(rng))),
        Purpose::Camera => {
            Some(format!("CAMERA {}", ["LOBBY", "DOCK", "STAIR", "GATE"][rng.random_range(0..4)]))
        }
        Purpose::AccessPoint => Some(format!("AP{:02} FLOOR {}", n, rng.random_range(1..6))),
        Purpose::Server => Some(format!(
            "{}{:02} eth{}",
            ["esx", "db", "app", "nas"][rng.random_range(0..4)],
            rng.random_range(1..30),
            rng.random_range(0..2)
        )),
        _ => None,
    };

    if used && purpose != Purpose::Blank {
        link.endpoint = Some(endpoint(purpose, n, rng));
        link.load = match purpose {
            Purpose::Server => {
                (rng.random_range(1_000_000..400_000_000), rng.random_range(1_000_000..400_000_000))
            }
            Purpose::Camera => {
                (rng.random_range(3_000_000..8_000_000), rng.random_range(8_000..60_000))
            }
            _ => (rng.random_range(2_000..900_000), rng.random_range(20_000..4_000_000)),
        };
        if rng.random_bool(0.018) {
            link.half_duplex = true;
            link.bad_ppm = rng.random_range(900..24_000);
        } else if rng.random_bool(0.02) {
            link.bad_ppm = rng.random_range(150..6_000);
        }
    } else {
        // Most empty ports were used once; about a third never since the last reload.
        link.quiet = match rng.random_range(0..100) {
            0..34 => None,
            34..48 => Some(rng.random_range(3_600..20 * DAY)),
            48..62 => Some(rng.random_range(20 * DAY..90 * DAY)),
            _ => Some(rng.random_range(90 * DAY..720 * DAY)),
        }
        .filter(|q| *q < uptime);
        if rng.random_bool(0.03) {
            link.err_disabled =
                Some(["bpduguard", "psecure-violation", "link-flap"][rng.random_range(0..3)]);
            link.quiet = Some(rng.random_range(600..9 * DAY).min(uptime - 1));
        }
        link.poe_fault = !server_room && rng.random_bool(0.008);
    }
    // Better-kept switches have parked more of their unused ports.
    let parked = link.endpoint.is_none()
        && link.err_disabled.is_none()
        && link.quiet.is_none_or(|q| q > 60 * DAY)
        && rng.random_bool(plan.care.0 * 0.45);
    out.push(PortPlan { name: link.name.clone(), description, purpose, parked, care: plan.care.0 });
}

fn endpoint(purpose: Purpose, n: u16, rng: &mut StdRng) -> Endpoint {
    match purpose {
        Purpose::Printer => Endpoint::Printer { mac: mac(rng, "3c2af4") },
        Purpose::Camera => Endpoint::Camera {
            mac: mac(rng, "accc8e"),
            name: format!("cam-{:03}", rng.random_range(1..400)),
        },
        Purpose::AccessPoint => Endpoint::AccessPoint {
            mac: mac(rng, "70ea1a"),
            name: format!("AP{n:02}-F{}", rng.random_range(1..6)),
            watts: f64::from(rng.random_range(130..252)) / 10.0,
        },
        Purpose::Server => Endpoint::Server {
            mac: mac(rng, "005056"),
            name: format!("esx{:02}", rng.random_range(1..30)),
        },
        _ => match rng.random_range(0..100) {
            0..52 => {
                let phone = mac(rng, "2c31f6");
                Endpoint::Phone {
                    name: format!("SEP{}", phone.replace('.', "").to_uppercase()),
                    mac: phone,
                    pc: rng.random_bool(0.8).then(|| mac(rng, "8c0461")),
                }
            }
            52..97 => Endpoint::Pc { mac: mac(rng, "8c0461") },
            _ => Endpoint::Hub {
                macs: (0..rng.random_range(5..9)).map(|_| mac(rng, "f8b156")).collect(),
            },
        },
    }
}

/// Deterministic noise for values that should look measured.
pub fn jitter(rng: &mut impl Rng, base: u64) -> u64 {
    base / 100 * rng.random_range(85..116)
}

pub fn is_access_kind(kind: IfKind) -> bool {
    matches!(
        kind,
        IfKind::GigabitEthernet
            | IfKind::TwoGigabitEthernet
            | IfKind::TenGigabitEthernet
            | IfKind::Ethernet
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_seed_builds_the_same_estate() {
        let (a, b) = (build(7, 2), build(7, 2));
        assert_eq!(a.len(), PLANS.len() + 2);
        for (x, y) in a.iter().zip(&b) {
            assert_eq!(x.config, y.config);
            assert_eq!(x.links, y.links);
        }
        assert_ne!(build(8, 0)[2].config, a[2].config);
    }

    #[test]
    fn cables_have_two_ends_and_names_are_unique() {
        let estate = build(1, 0);
        for (a, ap, b, bp) in CABLES {
            for (host, p) in [(a, ap), (b, bp)] {
                let d = estate.iter().find(|d| d.hostname == **host).unwrap();
                let l = d
                    .links
                    .iter()
                    .find(|l| l.name == port(p))
                    .unwrap_or_else(|| panic!("{host} has {p}"));
                assert!(matches!(l.endpoint, Some(Endpoint::Network { .. })), "{host} {p}");
            }
        }
        let mut names: Vec<_> = estate.iter().map(|d| &d.hostname).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), estate.len());
    }
}
