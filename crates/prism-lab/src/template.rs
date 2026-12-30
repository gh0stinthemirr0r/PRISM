//! Running configurations for the simulated switches, good and bad.
//!
//! `care` (0 to 1) decides how much of the recommended configuration a device
//! has, so the estate contains the full range from exemplary to neglected.

use prism_core::ifname::IfName;
use prism_core::model::OsFamily;
use rand::RngExt;
use rand::rngs::StdRng;
use std::fmt::Write as _;

use crate::estate::{Endpoint, Link, PortPlan, Purpose, bundle_of};

const IDENTITY_TEMPLATE: &[&str] = &[
    "dot1x pae authenticator",
    "dot1x timeout tx-period 10",
    "mab",
    "access-session closed",
    "access-session port-control auto",
    "access-session host-mode multi-domain",
    "authentication periodic",
    "authentication timer reauthenticate server",
    "service-policy type control subscriber ISE-PMAP-DOT1X",
];

const LEGACY_IDENTITY: &[&str] = &[
    "authentication host-mode multi-domain",
    "authentication port-control auto",
    "authentication periodic",
    "authentication timer reauthenticate server",
    "mab",
    "dot1x pae authenticator",
    "dot1x timeout tx-period 10",
];

#[allow(clippy::too_many_arguments)]
pub fn render(
    host: &str,
    address: &str,
    os: OsFamily,
    version: &str,
    care: f64,
    links: &[Link],
    ports: &[PortPlan],
    rng: &mut StdRng,
) -> String {
    if os == OsFamily::NxOs {
        nxos(host, address, version, care, links, ports, rng)
    } else {
        ios(host, address, os, version, care, links, ports, rng)
    }
}

fn site_of(address: &str) -> &'static str {
    match address.split('.').nth(1) {
        Some("20") => "Plant 3, MDF",
        Some("31") => "Denver branch, suite 400",
        Some("32") => "Austin branch, floor 2",
        Some("30") => "Data Center East, row 14",
        _ => "HQ campus",
    }
}

#[allow(clippy::too_many_arguments)]
fn ios(
    host: &str,
    address: &str,
    os: OsFamily,
    version: &str,
    care: f64,
    links: &[Link],
    ports: &[PortPlan],
    rng: &mut StdRng,
) -> String {
    let xe = os == OsFamily::IosXe;
    let mut has = |p: f64| rng.random_bool((care + p).clamp(0.0, 1.0));
    let mut c = String::new();
    let mut w = |s: &str| {
        c.push_str(s);
        c.push('\n');
    };
    let short: Vec<&str> = version.split('.').collect();
    w("!");
    w(&format!(
        "version {}.{}",
        short[0],
        short.get(1).map_or("2", |s| s.split('(').next().unwrap_or(s)).trim_start_matches('0')
    ));
    if has(0.0) {
        w("no service pad");
    }
    if has(0.05) {
        w("service tcp-keepalives-in");
        w("service tcp-keepalives-out");
    }
    w("service timestamps debug datetime msec localtime show-timezone");
    w(if has(0.1) {
        "service timestamps log datetime msec localtime show-timezone"
    } else {
        "service timestamps log uptime"
    });
    if has(0.15) {
        w("service password-encryption");
    }
    w("!");
    w(&format!("hostname {host}"));
    w("!");
    if has(0.0) {
        w("logging buffered 64000 informational");
    } else {
        w("logging buffered 4096");
    }
    let secret_ok = has(0.25);
    w(if secret_ok {
        "enable secret 9 $9$LabOnlyNotReal$0000000000000000000000000000000000000000000"
    } else {
        "enable password 7 0000LABONLY0000"
    });
    w("!");
    w(if secret_ok {
        "username prism privilege 15 secret 9 $9$LabOnlyNotReal$1111111111111111111111111111111111111111111"
    } else {
        "username prism privilege 15 password 7 0000LABONLY1111"
    });
    if has(0.3) {
        w("aaa new-model");
        w("!");
        w("aaa group server radius ISE");
        w(" server name ISE-PSN-1");
        w(" server name ISE-PSN-2");
        w("!");
        w("aaa authentication login default group tacacs+ local");
        w("aaa authentication dot1x default group ISE");
        w("aaa authorization network default group ISE");
        w("aaa accounting update newinfo periodic 2880");
        w("aaa session-id common");
    }
    if has(0.0) {
        w("login block-for 60 attempts 5 within 60");
    }
    w("clock timezone CST -6 0");
    w("switch 1 provision ws-lab");
    if has(0.05) {
        w("no ip source-route");
    }
    w("ip domain name lab.example");
    if has(-0.05) {
        w("ip dhcp snooping vlan 20,30,40,120");
        w("no ip dhcp snooping information option");
        w("ip dhcp snooping");
        if has(-0.1) {
            w("ip arp inspection vlan 20,30,40");
        }
    }
    // The plant still has VTP the way it came, and then the VLANs are not shown here.
    if site_of(address) != "Plant 3, MDF" {
        w("vtp domain LAB");
        w("vtp mode transparent");
    }
    if has(-0.1) {
        w("login on-success log");
    }
    if has(0.1) {
        w("no vstack");
    }
    if xe {
        w("!");
        w("crypto pki trustpoint TP-self-signed-1");
        w(" enrollment selfsigned");
        w(" subject-name cn=IOS-Self-Signed-Certificate-1");
        w(" revocation-check none");
        w("!");
        w("template WIRED_DOT1X_CLOSED");
        for l in IDENTITY_TEMPLATE {
            w(&format!(" {l}"));
        }
        w(" switchport mode access");
        w("!");
        w("policy-map type control subscriber ISE-PMAP-DOT1X");
        w(" event session-started match-all");
        w("  10 class always do-until-failure");
        w("   10 authenticate using dot1x priority 10");
        w(" event authentication-failure match-first");
        w("  10 class always do-until-failure");
        w("   10 authenticate using mab priority 20");
    }
    w("!");
    w("dot1x system-auth-control");
    w("spanning-tree mode rapid-pvst");
    w("spanning-tree extend system-id");
    if has(-0.05) {
        w("errdisable recovery cause bpduguard");
        w("errdisable recovery cause psecure-violation");
        w("errdisable recovery interval 300");
    }
    w("!");
    for (id, name) in VLANS {
        w(&format!("vlan {id}"));
        w(&format!(" name {name}"));
        w("!");
    }
    interfaces(&mut w, host, address, os, links, ports, rng);
    let mut has = |p: f64| rng.random_bool((care + p).clamp(0.0, 1.0));
    w(if has(0.05) { "no ip http server" } else { "ip http server" });
    if has(-0.2) {
        w("no ip http secure-server");
    } else {
        w("ip http secure-server");
        if has(-0.1) {
            w("ip http access-class ipv4 MGMT-ONLY");
        }
    }
    w("ip ssh time-out 60");
    if has(0.2) {
        w("ip ssh version 2");
    }
    w("!");
    w("ip access-list standard MGMT-ONLY");
    w(" 10 permit 10.0.0.0 0.255.255.255");
    w(" 20 deny   any log");
    w("!");
    if has(0.1) {
        w("logging host 10.10.5.20");
    }
    if has(0.0) {
        w("snmp-server group NMS v3 priv ");
        w("snmp-server user nmsuser NMS v3 auth sha LabOnlyAuth priv aes 128 LabOnlyPriv");
        w("snmp-server host 10.10.5.21 version 3 priv nmsuser");
    } else {
        w("snmp-server community public RO");
        if !has(0.3) {
            w("snmp-server community labwrite RW");
        }
        w("snmp-server host 10.10.5.21 version 2c public");
    }
    if has(0.0) {
        w(&format!("snmp-server location {}", site_of(address)));
        w("snmp-server contact Network Operations, ext. 4400");
    }
    if xe {
        w("!");
        w("radius server ISE-PSN-1");
        w(" address ipv4 10.10.5.11 auth-port 1812 acct-port 1813");
        w(" key 7 0000LABONLY2222");
        w("!");
        w("radius server ISE-PSN-2");
        w(" address ipv4 10.10.5.12 auth-port 1812 acct-port 1813");
        w(" key 7 0000LABONLY2222");
    }
    w("!");
    if has(0.0) {
        w("banner login ^C");
        w("Authorized use only. This is a simulated lab device.");
        w("^C");
        w("!");
    }
    w("line con 0");
    w(" logging synchronous");
    w(" stopbits 1");
    let (telnet, timeout, acl) = (!has(0.2), has(0.0), has(-0.1));
    for range in ["0 4", "5 15"] {
        w(&format!("line vty {range}"));
        if acl {
            w(" access-class MGMT-ONLY in");
        }
        w(if timeout { " exec-timeout 10 0" } else { " exec-timeout 0 0" });
        w(" logging synchronous");
        w(if telnet { " transport input telnet ssh" } else { " transport input ssh" });
    }
    w("!");
    if has(0.05) {
        w("ntp server 10.10.5.1");
        if has(0.1) {
            w("ntp server 10.10.5.2");
        }
        if has(-0.25) {
            w("ntp authentication-key 1 md5 0000LABONLY3333 7");
            w("ntp authenticate");
            w("ntp trusted-key 1");
        }
    }
    w("!");
    w("end");
    c
}

pub const VLANS: &[(u16, &str)] = &[
    (10, "MGMT"),
    (20, "USERS"),
    (30, "PRINTERS"),
    (40, "CAMERAS"),
    (50, "WIRELESS-AP"),
    (120, "VOICE"),
    (666, "PARKING"),
    (999, "NATIVE-UNUSED"),
];

fn trunk_vlans(os: OsFamily) -> &'static str {
    if os == OsFamily::NxOs { "10,20,30,40,50,100-110" } else { "10,20,30,40,50,120" }
}

fn interfaces(
    w: &mut impl FnMut(&str),
    host: &str,
    address: &str,
    os: OsFamily,
    links: &[Link],
    ports: &[PortPlan],
    rng: &mut StdRng,
) {
    let mut channels: Vec<u16> = links.iter().filter_map(|l| bundle_of(host, &l.name)).collect();
    channels.sort_unstable();
    channels.dedup();
    for ch in channels {
        let far = links
            .iter()
            .find(|l| bundle_of(host, &l.name) == Some(ch))
            .and_then(|l| match &l.endpoint {
                Some(Endpoint::Network { name, .. }) => Some(name.clone()),
                _ => None,
            })
            .unwrap_or_default();
        w(&format!("interface Port-channel{ch}"));
        w(&format!(" description TO {far}"));
        w(" switchport trunk native vlan 999");
        w(&format!(" switchport trunk allowed vlan {}", trunk_vlans(os)));
        w(" switchport mode trunk");
        w("!");
    }
    if os == OsFamily::Ios {
        w("interface FastEthernet0");
    } else {
        w("interface GigabitEthernet0/0");
        w(" vrf forwarding Mgmt-vrf");
    }
    w(" no ip address");
    w(" shutdown");
    w("!");

    for link in links {
        w(&format!("interface {}", link.name));
        if let Some(Endpoint::Network { name, port, .. }) = &link.endpoint {
            w(&format!(
                " description UPLINK {name} {}",
                IfName::parse(port).map_or(port.clone(), |p| p.short())
            ));
            w(" switchport trunk native vlan 999");
            w(&format!(" switchport trunk allowed vlan {}", trunk_vlans(os)));
            w(" switchport mode trunk");
            if let Some(ch) = bundle_of(host, &link.name) {
                w(&format!(" channel-group {ch} mode active"));
            } else {
                w(" ip dhcp snooping trust");
            }
        } else if let Some(p) = ports.iter().find(|p| p.name == link.name) {
            access_port(w, os, p, rng);
        }
        w("!");
    }
    if os == OsFamily::IosXe {
        w("interface AppGigabitEthernet1/0/1");
        w("!");
    }
    w("interface Vlan1");
    w(" no ip address");
    w(" shutdown");
    w("!");
    w("interface Vlan10");
    w(" description MANAGEMENT");
    w(&format!(" ip address {address} 255.255.255.0"));
    w(" no ip redirects");
    w(" no ip proxy-arp");
    w("!");
    let gateway = address.rsplit_once('.').map(|(net, _)| format!("{net}.1")).unwrap_or_default();
    w(&format!("ip default-gateway {gateway}"));
}

fn access_port(w: &mut impl FnMut(&str), os: OsFamily, p: &PortPlan, rng: &mut StdRng) {
    if p.purpose == Purpose::Blank && p.description.is_none() && !p.parked {
        // Straight out of the box.
        return;
    }
    if let Some(d) = &p.description {
        w(&format!(" description {d}"));
    }
    if p.parked {
        w(" switchport access vlan 666");
        w(" switchport mode access");
        w(" shutdown");
        return;
    }
    let vlan = match p.purpose {
        Purpose::Printer => 30,
        Purpose::Camera => 40,
        Purpose::AccessPoint => 50,
        _ => 20,
    };
    w(&format!(" switchport access vlan {vlan}"));
    if p.purpose == Purpose::AccessPoint {
        w(" switchport mode access");
        w(" spanning-tree portfast");
        return;
    }
    let level: f64 = rng.random_range(0.0..1.0);
    let templated = os == OsFamily::IosXe && level < p.care * 0.35;
    if !templated {
        w(" switchport mode access");
    }
    if p.purpose == Purpose::Desk {
        w(" switchport voice vlan 120");
    }
    let mut keep = |chance: f64| rng.random_bool((p.care + chance).clamp(0.0, 1.0));
    if templated {
        w(" source template WIRED_DOT1X_CLOSED");
    } else if level < p.care * 0.82 {
        for l in if os == OsFamily::Ios { LEGACY_IDENTITY } else { IDENTITY_TEMPLATE } {
            w(&format!(" {l}"));
        }
    } else if level < p.care * 0.95 + 0.03 {
        // Somebody pasted most of it.
        for l in if os == OsFamily::Ios { LEGACY_IDENTITY } else { IDENTITY_TEMPLATE } {
            if keep(-0.35) {
                w(&format!(" {l}"));
            }
        }
    }
    if keep(-0.1) {
        w(" storm-control broadcast level 1.00");
    }
    if keep(0.15) {
        w(" spanning-tree portfast");
    }
    if keep(0.0) {
        w(" spanning-tree bpduguard enable");
    }
}

fn nxos(
    host: &str,
    address: &str,
    version: &str,
    care: f64,
    links: &[Link],
    ports: &[PortPlan],
    rng: &mut StdRng,
) -> String {
    let mut c = String::new();
    let _ = writeln!(
        c,
        "\n!Command: show running-config\n!Running configuration last done at: Tue Mar  3 09:12:44 2026\n"
    );
    let mut w = |s: &str| {
        c.push_str(s);
        c.push('\n');
    };
    let mut has = |p: f64| rng.random_bool((care + p).clamp(0.0, 1.0));
    w(&format!("version {version} Bios:version 05.47"));
    w(&format!("hostname {host}"));
    w("vdc DC id 1");
    w("  limit-resource vlan minimum 16 maximum 4094");
    w("");
    w("feature tacacs+");
    if !has(0.2) {
        w("feature telnet");
    }
    w("feature interface-vlan");
    w("feature lacp");
    w("feature lldp");
    w("");
    w(
        "username admin password 5 $5$LabOnlyNotReal$222222222222222222222222222222222222222222  role network-admin",
    );
    w(
        "username prism password 5 $5$LabOnlyNotReal$333333333333333333333333333333333333333333  role network-admin",
    );
    if has(0.0) {
        w("banner motd ^C");
        w("Authorized use only. This is a simulated lab device.");
        w("^C");
    }
    if has(0.0) {
        w("no ip source-route");
    }
    w("ip domain-name lab.example");
    if has(0.1) {
        w("ntp server 10.10.5.1 use-vrf management");
        w("ntp server 10.10.5.2 use-vrf management");
    }
    if has(0.0) {
        w("logging server 10.10.5.20 5 use-vrf management");
    }
    w("clock timezone CST -6 0");
    if !has(0.2) {
        w("snmp-server community public group network-operator");
    }
    w("snmp-server location Data Center East, row 14");
    w("vlan 1,10,20,30,40,50,100-110,999");
    for (id, name) in VLANS.iter().filter(|(id, _)| *id < 100 || *id == 999) {
        w(&format!("vlan {id}"));
        w(&format!("  name {name}"));
    }
    w("");
    w("vrf context management");
    w("  ip route 0.0.0.0/0 10.30.0.1");
    w("");
    let mut channels: Vec<u16> = links.iter().filter_map(|l| bundle_of(host, &l.name)).collect();
    channels.sort_unstable();
    channels.dedup();
    for ch in channels {
        w(&format!("interface port-channel{ch}"));
        w("  description VPC PEER LINK");
        w("  switchport mode trunk");
        w("  switchport trunk native vlan 999");
        w("");
    }
    for link in links {
        w(&format!("interface {}", link.name.for_os(OsFamily::NxOs)));
        if let Some(Endpoint::Network { name, port, .. }) = &link.endpoint {
            w(&format!(
                "  description UPLINK {name} {}",
                IfName::parse(port).map_or(port.clone(), |p| p.short())
            ));
            w("  switchport mode trunk");
            w("  switchport trunk native vlan 999");
            if let Some(ch) = bundle_of(host, &link.name) {
                w(&format!("  channel-group {ch} mode active"));
            } else {
                w(&format!("  switchport trunk allowed vlan {}", trunk_vlans(OsFamily::NxOs)));
            }
            w("  no shutdown");
        } else if let Some(p) = ports.iter().find(|p| p.name == link.name) {
            if let Some(d) = &p.description {
                w(&format!("  description {d}"));
            }
            if p.purpose != Purpose::Blank {
                w(&format!(
                    "  switchport access vlan {}",
                    100 + link.name.port_number().unwrap_or(0) % 11
                ));
                if p.care > 0.6 {
                    w("  spanning-tree port type edge");
                    w("  spanning-tree bpduguard enable");
                }
            }
            if p.parked {
                w("  shutdown");
            }
        }
        w("");
    }
    w("interface mgmt0");
    w("  vrf member management");
    w(&format!("  ip address {address}/24"));
    w("line console");
    w("line vty");
    w("  exec-timeout 15");
    w("  access-class MGMT-ONLY in");
    c
}
