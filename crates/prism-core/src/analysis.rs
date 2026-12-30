//! What the facts mean: roles, idleness, health, guards and capacity.
//!
//! Conclusions carry their reasons. An operator deciding whether to shut a port
//! should see *why* PRISM thinks it is idle, and what it could not check.

use crate::time::Moment;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::ifname::IfKind;
use crate::model::*;

pub const DAY: f64 = 86_400.0;

// ────────────────────────────────── roles ───────────────────────────────────

/// Decide what a port is for from evidence, strongest first.
pub fn classify(p: &PortFacts) -> (PortRole, Vec<String>) {
    let because = |role, why: String| (role, vec![why]);
    let name = p.name.short();
    if p.name.is_management() {
        return because(PortRole::Management, format!("{name} is the out-of-band port"));
    }
    match p.name.kind {
        IfKind::Vlan => return because(PortRole::Svi, "VLAN interface".into()),
        IfKind::Loopback => return because(PortRole::Loopback, "Loopback interface".into()),
        IfKind::Tunnel | IfKind::Nve | IfKind::Bdi => {
            return because(PortRole::Tunnel, "Virtual interface".into());
        }
        IfKind::PortChannel => return because(PortRole::PortChannel, "Bundle interface".into()),
        k if !k.is_physical() => {
            return because(PortRole::Internal, "Not a front-panel port".into());
        }
        _ => {}
    }
    if let Some(channel) = &p.channel {
        return because(PortRole::ChannelMember, format!("Member of {}", channel.short()));
    }
    if p.mode == PortMode::Routed {
        return because(PortRole::Routed, "Layer 3 port".into());
    }
    if let Some(n) = p.neighbors.iter().find(|n| n.kind.is_network()) {
        return because(PortRole::Uplink, format!("{} neighbor {}", n.protocol, n.name));
    }
    if p.stp_root {
        return because(PortRole::Uplink, "Leads to the spanning-tree root".into());
    }
    if let Some(n) = p.neighbors.iter().find(|n| n.kind == NeighborKind::AccessPoint) {
        return because(PortRole::AccessPoint, format!("{} neighbor {}", n.protocol, n.name));
    }
    match p.mode {
        PortMode::Trunk if p.name.is_uplink_module() => {
            because(PortRole::Uplink, "Trunk on an uplink-module port".into())
        }
        PortMode::Trunk => because(PortRole::Trunk, "Configured as a trunk".into()),
        PortMode::Access if p.voice_vlan.is_some() => {
            because(PortRole::AccessVoice, "Access port with a voice VLAN".into())
        }
        PortMode::Access => because(PortRole::Access, "Configured as an access port".into()),
        _ if p.voice_vlan.is_some() => because(PortRole::AccessVoice, "Has a voice VLAN".into()),
        // Somebody chose a VLAN for it, so it is meant for an endpoint.
        _ if p.access_vlan.is_some_and(|v| v != 1) => {
            let vlan = p.access_vlan.unwrap_or(1);
            because(PortRole::Access, format!("In VLAN {vlan}, without an explicit mode"))
        }
        _ => because(PortRole::Unconfigured, "No explicit mode is configured".into()),
    }
}

// ─────────────────────────────────── idle ───────────────────────────────────

/// How PRISM's own past observations bound a port's last use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Observed {
    /// When PRISM first found the port down in the current unbroken run of
    /// observations without a link.
    pub down_since: Option<Moment>,
    /// Most recent observation of a live link.
    pub last_up: Option<Moment>,
    /// Most recent observation of an endpoint behind the port.
    pub last_mac: Option<Moment>,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize, TS,
)]
#[serde(rename_all = "kebab-case")]
pub enum IdleBound {
    /// Has a link right now.
    InUse,
    /// The device timed the last activity.
    Measured,
    /// Idle for this long or longer; nothing recorded what came before.
    AtLeast,
    /// Nothing the device reported says when the port was last used.
    #[default]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Idle {
    pub days: Option<f64>,
    pub bound: IdleBound,
    pub evidence: Vec<String>,
}

fn days(secs: u64) -> f64 {
    secs as f64 / DAY
}

fn since(at: Moment, now: Moment) -> f64 {
    (now - at).as_secs().max(0) as f64 / DAY
}

pub fn humanize_days(d: f64) -> String {
    if d < 1.0 / 24.0 {
        "under an hour".into()
    } else if d < 2.0 {
        format!("{:.0} h", d * 24.0)
    } else {
        format!("{d:.0} days")
    }
}

/// How long a port has been without a link, and how PRISM knows.
///
/// A switch sends its own frames (CDP, LLDP, spanning tree) out of every live
/// port, so "last output" stops moving when the link drops. That makes it a sound
/// clock for idleness. "Never" only covers the time since the last reload.
pub fn idle(p: &PortFacts, uptime: Option<u64>, seen: &Observed, now: Moment) -> Idle {
    if p.status == PortStatus::Connected {
        return Idle {
            days: Some(0.0),
            bound: IdleBound::InUse,
            evidence: vec!["Link is up".into()],
        };
    }
    let mut out = Idle::default();
    let mut lower: Option<f64> = None;
    let raise = |lower: Option<f64>, d: f64| Some(lower.map_or(d, |l| l.max(d)));

    if let Some(Age::Ago(s)) = p.last_flap {
        out.evidence.push(format!("Link last changed {} ago", humanize_days(days(s))));
        lower = raise(lower, days(s));
        out.bound = IdleBound::Measured;
    }
    match (p.last_input, p.last_output) {
        (None, None) => {}
        (input, output) => {
            let newest = [input, output]
                .into_iter()
                .filter_map(|a| if let Some(Age::Ago(s)) = a { Some(s) } else { None })
                .min();
            match (newest, uptime) {
                (Some(s), _) => {
                    out.evidence.push(format!("Last traffic {} ago", humanize_days(days(s))));
                    lower = raise(lower, days(s));
                    out.bound = IdleBound::Measured;
                }
                (None, Some(up)) => {
                    out.evidence.push(format!(
                        "No traffic since the device started {} ago",
                        humanize_days(days(up))
                    ));
                    lower = raise(lower, days(up));
                    if out.bound == IdleBound::Unknown {
                        out.bound = IdleBound::AtLeast;
                    }
                }
                (None, None) => {}
            }
        }
    }
    if let Some(at) = seen.down_since {
        let d = since(at, now);
        // A single observation says nothing about duration.
        if d >= 1.0 / 24.0 {
            out.evidence.push(format!("PRISM has seen it down for {}", humanize_days(d)));
            // The device clock wins when it reaches further back.
            if lower.is_none_or(|l| d > l) {
                out.bound = IdleBound::AtLeast;
            }
            lower = raise(lower, d);
        }
    }

    // A sighting of life after the claimed idle start overrules the claim.
    let sightings = [(seen.last_up, "a live link"), (seen.last_mac, "an endpoint")];
    for (at, what) in sightings {
        let Some(at) = at else { continue };
        let d = since(at, now);
        if lower.is_none_or(|l| d < l) {
            out.evidence.push(format!("PRISM saw {what} {} ago", humanize_days(d)));
            lower = Some(d);
            out.bound = IdleBound::Measured;
        }
    }

    out.days = lower;
    if lower.is_none() {
        out.bound = IdleBound::Unknown;
        out.evidence.push("The device did not report when this port was last used".into());
    }
    out
}

// ────────────────────────────────── health ──────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Issue {
    pub id: String,
    pub severity: Severity,
    pub title: String,
    pub detail: String,
}

/// What the switch calls a reason to shut a port, and what it means for whoever has to go
/// there. NX-OS spells some of them differently.
const SHUT_BY: &[(&str, &str)] = &[
    ("bpduguard", "Another switch was plugged in"),
    ("psecure", "A device that is not allowed was plugged in"),
    ("security", "A device that is not allowed was plugged in"),
    ("linkflap", "The link kept going up and down"),
    ("udld", "The link works in one direction only"),
    ("loopback", "The port hears itself, so there is a loop"),
    ("storm", "There was too much broadcast traffic"),
    ("inlinepower", "Power over Ethernet failed"),
    ("gbic", "The transceiver is not supported"),
    ("sfp", "The transceiver is not supported"),
    ("channelmisconfig", "The two ends of the bundle do not agree"),
    ("dhcprate", "There were too many DHCP requests"),
    ("arpinspection", "There were too many ARP packets"),
];

fn why_shut(reason: Option<&str>) -> String {
    let Some(reason) = reason else { return "The switch did not say why".into() };
    let plain: String =
        reason.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_lowercase();
    match SHUT_BY.iter().find(|(word, _)| plain.contains(word)) {
        Some((_, meaning)) => format!("{meaning} ({reason})"),
        None => format!("The switch says {reason}"),
    }
}

/// 1162854 as 1,162,854.
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Problems visible in the port's own state and counters.
pub fn health(p: &PortFacts, role: PortRole) -> Vec<Issue> {
    let mut out = Vec::new();
    let mut add = |id: &str, severity, title: &str, detail: String| {
        out.push(Issue { id: id.into(), severity, title: title.into(), detail });
    };
    let up = p.status == PortStatus::Connected;

    if p.status == PortStatus::ErrDisabled {
        let why = why_shut(p.err_reason.as_deref());
        add("err-disabled", Severity::High, "Shut by the switch", why);
    }
    if up && p.duplex == Some(Duplex::Half) {
        add(
            "half-duplex",
            Severity::Medium,
            "Half duplex",
            "Usually a mismatched or fixed setting at one end".into(),
        );
    }
    if let (true, Some(nominal), Some(speed)) = (up, p.name.kind.nominal_mbps(), p.speed_mbps)
        && speed < nominal
        && speed <= 100
        && nominal >= 1000
    {
        add(
            "low-speed",
            Severity::Low,
            "Negotiated below 1 Gb/s",
            format!("Running at {speed} Mb/s on a {nominal} Mb/s port; check the cable"),
        );
    }
    if let Some(c) = p.counters {
        let received = c.in_packets.max(1) as f64;
        let bad = c.crc.max(c.in_errors) as f64;
        let ratio = bad / received;
        if c.in_packets >= 1_000 && ratio >= 0.0001 {
            let severity = if ratio >= 0.01 { Severity::High } else { Severity::Medium };
            add(
                "input-errors",
                severity,
                "Input errors",
                format!(
                    "{} bad of {} frames received ({:.3}%), {} CRC",
                    grouped(c.in_errors.max(c.crc)),
                    grouped(c.in_packets),
                    ratio * 100.0,
                    grouped(c.crc)
                ),
            );
        }
        let sent = c.out_packets.max(1) as f64;
        if c.out_packets >= 10_000 && c.out_drops as f64 / sent >= 0.001 {
            add(
                "output-drops",
                Severity::Low,
                "Output drops",
                format!(
                    "{} frames dropped of {} sent",
                    grouped(c.out_drops),
                    grouped(c.out_packets)
                ),
            );
        }
    }
    if let Some(poe) = &p.poe
        && matches!(poe.state, PoeState::Fault | PoeState::Denied)
    {
        let what = if poe.state == PoeState::Fault { "PoE fault" } else { "PoE denied" };
        add("poe-fault", Severity::Medium, what, "The powered device is not getting power".into());
    }
    let refused = p.sessions.iter().filter(|s| !s.authorized).count();
    if refused > 0 {
        add(
            "unauthorized",
            Severity::Medium,
            "Endpoint not authorized",
            format!("{refused} of {} sessions failed authentication", p.sessions.len()),
        );
    }
    if role.is_edge() && p.macs.len() > 4 {
        add(
            "many-endpoints",
            Severity::Low,
            "Several endpoints on one access port",
            format!("{} MAC addresses; possibly an unmanaged switch", p.macs.len()),
        );
    }
    out.sort_by_key(|i| std::cmp::Reverse(i.severity));
    out
}

// ────────────────────────────────── guards ──────────────────────────────────

/// Site rules for what must not be touched without a person deciding.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
pub struct GuardPolicy {
    pub protected_vlans: Vec<u16>,
    pub protected_keywords: Vec<String>,
    /// A port must have been idle at least this long to be reclaimed.
    pub min_idle_days: u32,
    /// Endpoints seen within this window count as recent use.
    pub mac_recency_days: u32,
    /// Facts older than this cannot justify a change.
    pub stale_after_hours: u32,
}

impl Default for GuardPolicy {
    fn default() -> Self {
        let words = "uplink trunk isl interswitch mgmt management oob ise dnac dna catalyst \
                     reserved critical ap access-point wireless camera cctv security voip phone \
                     voice server esxi vmware san storage iscsi firewall fw asa router rtr gateway \
                     core distribution spine leaf ups hvac bms badge elevator";
        Self {
            protected_vlans: vec![1002, 1003, 1004, 1005],
            protected_keywords: words.split_whitespace().map(String::from).collect(),
            min_idle_days: 90,
            mac_recency_days: 30,
            stale_after_hours: 24,
        }
    }
}

/// Whole-word match, so `LAPTOP` does not contain `ap` and `THOUSAND` does not
/// contain `san`. A trailing number still counts: `AP07`, `UPLINK2`.
pub fn protected_word<'a>(description: &str, keywords: &'a [String]) -> Option<&'a str> {
    let text = description.to_ascii_lowercase();
    let words: Vec<&str> =
        text.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    keywords.iter().map(String::as_str).find(|k| {
        let parts: Vec<String> = k
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_ascii_lowercase)
            .collect();
        !parts.is_empty()
            && words.windows(parts.len()).any(|w| {
                w.iter().zip(&parts).all(|(word, part)| {
                    word.strip_prefix(part.as_str())
                        .is_some_and(|rest| rest.chars().all(|c| c.is_ascii_digit()))
                })
            })
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum GuardLevel {
    /// Worth knowing.
    Note,
    /// A person must look before this goes ahead.
    Review,
    /// PRISM will not do this.
    Block,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Guard {
    pub id: String,
    pub level: GuardLevel,
    pub reason: String,
}

/// Everything a guard decision depends on besides the port itself.
#[derive(Debug, Clone, Copy)]
pub struct GuardContext<'a> {
    pub policy: &'a GuardPolicy,
    pub coverage: &'a Coverage,
    pub collected_at: Moment,
    pub now: Moment,
    /// Reason text of an active exception covering this port.
    pub exception: Option<&'a str>,
}

/// Reasons to hesitate, or refuse, before taking a port out of service.
pub fn guards(
    p: &PortFacts,
    role: PortRole,
    idle: &Idle,
    seen: &Observed,
    cx: GuardContext,
) -> Vec<Guard> {
    let mut out = Vec::new();
    let mut add = |id: &str, level, reason: String| {
        out.push(Guard { id: id.into(), level, reason });
    };

    if role.is_infrastructure() {
        add("infrastructure", GuardLevel::Block, format!("Port role is {}", role.as_str()));
    } else if !role.is_edge() {
        add("not-a-port", GuardLevel::Block, "Not a front-panel access port".into());
    }
    if p.stp_root {
        add("stp-root", GuardLevel::Block, "Leads to the spanning-tree root".into());
    }
    if let Some(n) = p.neighbors.first() {
        let level = if n.kind.is_network() { GuardLevel::Block } else { GuardLevel::Review };
        add("neighbor", level, format!("{} neighbor {} is present", n.protocol, n.name));
    }
    if p.status == PortStatus::Connected {
        add("link-up", GuardLevel::Block, "The port has a link right now".into());
    }
    if p.sessions.iter().any(|s| s.authorized) {
        add("session", GuardLevel::Block, "An authenticated session is active".into());
    }
    if let Some(poe) = p.poe.as_ref().filter(|x| x.state == PoeState::Delivering) {
        let what = poe.device.as_deref().unwrap_or("a device");
        add("poe", GuardLevel::Block, format!("Powering {what} ({:.1} W)", poe.watts));
    }
    if let Some(reason) = cx.exception {
        add("exception", GuardLevel::Block, format!("Exception on record: {reason}"));
    }
    if let Some(word) =
        p.description.as_deref().and_then(|d| protected_word(d, &cx.policy.protected_keywords))
    {
        add("keyword", GuardLevel::Review, format!("Description mentions “{word}”"));
    }
    for vlan in [p.access_vlan, p.voice_vlan].into_iter().flatten() {
        if cx.policy.protected_vlans.contains(&vlan) {
            add("vlan", GuardLevel::Review, format!("VLAN {vlan} is protected"));
        }
    }
    if let Some(at) = seen.last_mac {
        let d = since(at, cx.now);
        if d < f64::from(cx.policy.mac_recency_days) && p.status != PortStatus::Connected {
            add(
                "recent-mac",
                GuardLevel::Review,
                format!("An endpoint was here {} ago", humanize_days(d)),
            );
        }
    }
    let age_hours = (cx.now - cx.collected_at).as_mins() as f64 / 60.0;
    if age_hours > f64::from(cx.policy.stale_after_hours) {
        add(
            "stale",
            GuardLevel::Block,
            format!(
                "What is known is {} old; read the switch again first",
                humanize_days(age_hours / 24.0)
            ),
        );
    }
    let unseen: Vec<&str> = [Probe::RunningConfig, Probe::Cdp, Probe::EtherChannel]
        .into_iter()
        .filter(|probe| !observed(cx.coverage, *probe))
        .map(Probe::label)
        .collect();
    if !unseen.is_empty() {
        add("coverage", GuardLevel::Review, format!("Could not check: {}", unseen.join(", ")));
    }
    if idle.bound == IdleBound::Unknown {
        add("no-evidence", GuardLevel::Review, "Nothing shows when it was last used".into());
    }
    out.sort_by_key(|g| std::cmp::Reverse(g.level));
    out
}

// ────────────────────────────────── reclaim ─────────────────────────────────

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize, TS,
)]
#[serde(rename_all = "kebab-case")]
pub enum Reclaim {
    /// Idle long enough, with evidence, and nothing objects.
    Ready,
    /// Idle long enough, but a person should look first.
    Review,
    /// Idle, though not for long enough yet.
    Waiting,
    /// Must not be reclaimed.
    Blocked,
    /// Already shut down.
    Parked,
    /// In use, or not an access port.
    #[default]
    NotApplicable,
}

impl Reclaim {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::Review => "review",
            Self::Waiting => "waiting",
            Self::Blocked => "blocked",
            Self::Parked => "parked",
            Self::NotApplicable => "not-applicable",
        }
    }
}

pub fn reclaim(
    p: &PortFacts,
    role: PortRole,
    idle: &Idle,
    guards: &[Guard],
    policy: &GuardPolicy,
) -> Reclaim {
    if !role.is_edge() || p.status == PortStatus::Connected {
        return Reclaim::NotApplicable;
    }
    if p.status == PortStatus::AdminDown {
        return Reclaim::Parked;
    }
    // Staleness is about the collection, not the port: it holds up a change, but the
    // port is still a candidate worth listing.
    if guards.iter().any(|g| g.level == GuardLevel::Block && g.id != "stale") {
        return Reclaim::Blocked;
    }
    match idle.days {
        // No evidence is a question for a person, never a green light.
        None => Reclaim::Review,
        Some(d) if d < f64::from(policy.min_idle_days) => Reclaim::Waiting,
        Some(_) if guards.iter().any(|g| g.level == GuardLevel::Review) => Reclaim::Review,
        Some(_) => Reclaim::Ready,
    }
}

// ───────────────────────────────── capacity ─────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Forecast {
    /// Percentage points of utilization gained per 30 days.
    pub per_month: f64,
    /// Days until 90 % of edge ports are in use, if growing.
    pub days_to_90: Option<f64>,
    pub samples: u32,
    pub span_days: f64,
    /// Share of the variation the trend explains, 0 to 1.
    pub fit: f64,
}

pub const FORECAST_MIN_SAMPLES: usize = 5;
pub const FORECAST_MIN_DAYS: f64 = 14.0;

/// Least-squares trend over real measurements of `(day, utilization %)`. Returns
/// `None` until there is enough history to say anything; v1 invented 1.5 % a month.
pub fn forecast(points: &[(f64, f64)]) -> Option<Forecast> {
    let first = points.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
    let last = points.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
    let span = last - first;
    if points.len() < FORECAST_MIN_SAMPLES || span < FORECAST_MIN_DAYS {
        return None;
    }
    let n = points.len() as f64;
    let (mx, my) =
        (points.iter().map(|p| p.0).sum::<f64>() / n, points.iter().map(|p| p.1).sum::<f64>() / n);
    let sxx: f64 = points.iter().map(|p| (p.0 - mx).powi(2)).sum();
    let sxy: f64 = points.iter().map(|p| (p.0 - mx) * (p.1 - my)).sum();
    let syy: f64 = points.iter().map(|p| (p.1 - my).powi(2)).sum();
    let slope = sxy / sxx;
    let now = my + slope * (last - mx);
    let days_to_90 = (slope > 1e-6 && now < 90.0).then_some((90.0 - now) / slope);
    Some(Forecast {
        per_month: slope * 30.0,
        days_to_90: days_to_90.filter(|d| *d <= 3650.0),
        samples: points.len() as u32,
        span_days: span,
        fit: if syy < 1e-9 { 1.0 } else { (sxy * sxy) / (sxx * syy) },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ifname::IfName;
    use crate::time::{self, Moment};

    fn port(name: &str) -> PortFacts {
        let mut p = PortFacts::new(IfName::parse(name).unwrap());
        p.status = PortStatus::NotConnected;
        p.mode = PortMode::Access;
        p
    }
    fn neighbor(kind: NeighborKind) -> Neighbor {
        Neighbor {
            protocol: "CDP".into(),
            name: "X1".into(),
            port: None,
            platform: None,
            address: None,
            kind,
        }
    }
    fn full_coverage() -> Coverage {
        Probe::ALL.into_iter().map(|p| (p, ProbeState::Observed)).collect()
    }
    fn verdict(p: &PortFacts, uptime: Option<u64>, coverage: &Coverage) -> (Reclaim, Vec<Guard>) {
        let (now, policy, seen) = (Moment::now(), GuardPolicy::default(), Observed::default());
        let (role, _) = classify(p);
        let i = idle(p, uptime, &seen, now);
        let cx =
            GuardContext { policy: &policy, coverage, collected_at: now, now, exception: None };
        let g = guards(p, role, &i, &seen, cx);
        (reclaim(p, role, &i, &g, &policy), g)
    }
    const YEAR: u64 = 365 * 86_400;

    #[test]
    fn a_shut_port_says_why_in_plain_words() {
        assert_eq!(why_shut(Some("bpduguard")), "Another switch was plugged in (bpduguard)");
        assert_eq!(
            why_shut(Some("BPDUGuard errDisabled")),
            why_shut(Some("BPDUGuard errDisabled"))
        );
        assert!(why_shut(Some("linkFlapErrDisabled")).starts_with("The link kept going"));
        assert!(why_shut(Some("link-flap")).starts_with("The link kept going"));
        assert_eq!(why_shut(Some("vmps")), "The switch says vmps");
        assert_eq!(why_shut(None), "The switch did not say why");
        assert_eq!(["0", "999", "1,000", "1,162,854"], [0, 999, 1000, 1_162_854].map(grouped));
    }

    #[test]
    fn roles_come_from_evidence() {
        let mut p = port("Gi1/0/1");
        assert_eq!(classify(&p).0, PortRole::Access);
        p.voice_vlan = Some(120);
        assert_eq!(classify(&p).0, PortRole::AccessVoice);
        p.neighbors.push(neighbor(NeighborKind::Phone));
        assert_eq!(classify(&p).0, PortRole::AccessVoice, "a phone is an endpoint");
        p.neighbors.push(neighbor(NeighborKind::Switch));
        assert_eq!(classify(&p).0, PortRole::Uplink);
        p.channel = IfName::parse("Po1");
        assert_eq!(classify(&p).0, PortRole::ChannelMember);
        let mut quiet = port("Gi1/0/2");
        (quiet.mode, quiet.access_vlan) = (PortMode::Dynamic, Some(1));
        assert_eq!(classify(&quiet).0, PortRole::Unconfigured);
        quiet.access_vlan = Some(101);
        assert_eq!(classify(&quiet).0, PortRole::Access, "a chosen VLAN is a purpose");
        assert_eq!(classify(&port("Vlan20")).0, PortRole::Svi);
        assert_eq!(classify(&port("Gi0/0")).0, PortRole::Management);
        assert_eq!(classify(&port("Ap1/0/1")).0, PortRole::Internal);
    }

    #[test]
    fn no_evidence_is_unknown_and_never_ready() {
        // v1 scored exactly this port 100/100 and marked it safe to shut.
        let p = port("Gi1/0/1");
        let i = idle(&p, Some(YEAR), &Observed::default(), Moment::now());
        assert_eq!((i.days, i.bound), (None, IdleBound::Unknown));
        let (r, g) = verdict(&p, Some(YEAR), &full_coverage());
        assert_eq!(r, Reclaim::Review);
        assert!(g.iter().any(|g| g.id == "no-evidence"));
    }

    #[test]
    fn never_only_reaches_back_to_the_last_reload() {
        let mut p = port("Gi1/0/1");
        (p.last_input, p.last_output) = (Some(Age::Never), Some(Age::Never));
        let recent = idle(&p, Some(3 * 86_400), &Observed::default(), Moment::now());
        assert_eq!((recent.days, recent.bound), (Some(3.0), IdleBound::AtLeast));
        assert_eq!(verdict(&p, Some(3 * 86_400), &full_coverage()).0, Reclaim::Waiting);
        assert_eq!(verdict(&p, Some(YEAR), &full_coverage()).0, Reclaim::Ready);
        assert_eq!(idle(&p, None, &Observed::default(), Moment::now()).bound, IdleBound::Unknown);
    }

    #[test]
    fn prisms_own_memory_extends_and_corrects_the_device() {
        let now = Moment::now();
        let mut p = port("Gi1/0/1");
        (p.last_input, p.last_output) = (Some(Age::Never), Some(Age::Never));
        // Reloaded two days ago, but PRISM has watched it stay down for 200.
        let seen = Observed { down_since: Some(now - time::days(200)), ..Default::default() };
        let i = idle(&p, Some(2 * 86_400), &seen, now);
        assert_eq!((i.days.unwrap().round(), i.bound), (200.0, IdleBound::AtLeast));
        // The device claims a year, but PRISM saw a link last week.
        let seen = Observed { last_up: Some(now - time::days(7)), ..Default::default() };
        let i = idle(&p, Some(YEAR), &seen, now);
        assert_eq!((i.days.unwrap().round(), i.bound), (7.0, IdleBound::Measured));
    }

    #[test]
    fn protected_words_match_words_not_fragments() {
        let k = GuardPolicy::default().protected_keywords;
        for safe in
            ["LAPTOP DOCK 4", "ENTERPRISE DESK", "THOUSAND OAKS", "USER PORT", "Mapping room"]
        {
            assert_eq!(protected_word(safe, &k), None, "{safe}");
        }
        for (d, w) in [
            ("AP07 LOBBY", "ap"),
            ("UPLINK2 to core", "uplink"),
            ("Access Point 4", "access-point"),
            ("hq-ise-01", "ise"),
            ("CAMERA-LOT", "camera"),
        ] {
            assert_eq!(protected_word(d, &k), Some(w), "{d}");
        }
    }

    #[test]
    fn guards_stop_what_must_not_be_shut() {
        let mut p = port("Gi1/0/1");
        (p.last_input, p.last_output) = (Some(Age::Never), Some(Age::Never));
        let cov = full_coverage();
        assert_eq!(verdict(&p, Some(YEAR), &cov).0, Reclaim::Ready);

        let mut q = p.clone();
        q.poe = Some(Poe {
            state: PoeState::Delivering,
            watts: 6.0,
            max_watts: None,
            device: None,
            class: None,
        });
        assert_eq!(verdict(&q, Some(YEAR), &cov).0, Reclaim::Blocked);
        let mut q = p.clone();
        q.description = Some("CAMERA 4".into());
        assert_eq!(verdict(&q, Some(YEAR), &cov).0, Reclaim::Review);
        let mut q = p.clone();
        q.status = PortStatus::AdminDown;
        assert_eq!(verdict(&q, Some(YEAR), &cov).0, Reclaim::Parked);
        let mut q = p.clone();
        q.mode = PortMode::Trunk;
        assert_eq!(verdict(&q, Some(YEAR), &cov).0, Reclaim::NotApplicable);

        // If the switch would not show its neighbors, a person has to look.
        let mut blind = cov.clone();
        blind.insert(Probe::Cdp, ProbeState::Failed);
        let (r, g) = verdict(&p, Some(YEAR), &blind);
        assert_eq!(r, Reclaim::Review);
        assert!(g.iter().any(|g| g.id == "coverage" && g.reason.contains("CDP")));
    }

    #[test]
    fn each_guard_alone_goes_as_far_as_it_should() {
        use GuardLevel::{Block, Review};
        let now = Moment::now();
        let policy = GuardPolicy { protected_vlans: vec![666], ..GuardPolicy::default() };
        let coverage = full_coverage();
        let judge = |p: &PortFacts, seen: Observed, exception: Option<&str>, hours: i64| {
            let role = classify(p).0;
            let i = idle(p, Some(YEAR), &seen, now);
            let collected_at = now - time::hours(hours);
            let cx =
                GuardContext { policy: &policy, coverage: &coverage, collected_at, now, exception };
            let g = guards(p, role, &i, &seen, cx);
            let state = reclaim(p, role, &i, &g, &policy);
            (g.iter().map(|g| (g.id.clone(), g.level)).collect::<Vec<_>>(), state)
        };
        let unused = || {
            let mut p = port("Gi1/0/1");
            (p.last_input, p.last_output) = (Some(Age::Never), Some(Age::Never));
            p
        };
        let nothing = Observed::default();
        let list = |g: &[(&str, GuardLevel)]| -> Vec<(String, GuardLevel)> {
            g.iter().map(|(id, level)| ((*id).to_string(), *level)).collect()
        };
        assert_eq!(judge(&unused(), nothing, None, 0), (vec![], Reclaim::Ready));

        type Case<'a> = (fn(&mut PortFacts), &'a [(&'a str, GuardLevel)], Reclaim);
        fn session(authorized: bool) -> AuthSession {
            let text = |t: &str| t.to_string();
            AuthSession {
                mac: text("0011.2233.4455"),
                method: text("mab"),
                domain: text("DATA"),
                authorized,
            }
        }
        let cases: [Case; 11] = [
            (|p| p.status = PortStatus::Connected, &[("link-up", Block)], Reclaim::NotApplicable),
            (
                |p| p.neighbors.push(neighbor(NeighborKind::Phone)),
                &[("neighbor", Review)],
                Reclaim::Review,
            ),
            (
                |p| p.neighbors.push(neighbor(NeighborKind::Switch)),
                &[("infrastructure", Block), ("neighbor", Block)],
                Reclaim::NotApplicable,
            ),
            (
                |p| p.stp_root = true,
                &[("infrastructure", Block), ("stp-root", Block)],
                Reclaim::NotApplicable,
            ),
            (|p| p.sessions.push(session(true)), &[("session", Block)], Reclaim::Blocked),
            (|p| p.sessions.push(session(false)), &[], Reclaim::Ready),
            (|p| p.description = Some("AP07".into()), &[("keyword", Review)], Reclaim::Review),
            (|p| p.access_vlan = Some(666), &[("vlan", Review)], Reclaim::Review),
            (|p| p.voice_vlan = Some(666), &[("vlan", Review)], Reclaim::Review),
            (|p| p.mode = PortMode::Trunk, &[("infrastructure", Block)], Reclaim::NotApplicable),
            (
                |p| p.name = IfName::parse("Vlan20").unwrap(),
                &[("not-a-port", Block)],
                Reclaim::NotApplicable,
            ),
        ];
        for (change, expected, state) in cases {
            let mut p = unused();
            change(&mut p);
            assert_eq!(judge(&p, nothing, None, 0), (list(expected), state), "{p:?}");
        }
        assert_eq!(
            judge(&unused(), nothing, Some("Spare for the fair"), 0),
            (list(&[("exception", Block)]), Reclaim::Blocked)
        );
        let seen = Observed { last_mac: Some(now - time::days(20)), ..nothing };
        assert_eq!(judge(&unused(), seen, None, 0).0, list(&[("recent-mac", Review)]));
        // Old facts hold up a change. The port stays a candidate, and is shown as one.
        assert_eq!(judge(&unused(), nothing, None, 24), (vec![], Reclaim::Ready));
        assert_eq!(
            judge(&unused(), nothing, None, 25),
            (list(&[("stale", Block)]), Reclaim::Ready)
        );
    }

    #[test]
    fn health_ignores_noise_and_catches_real_errors() {
        let mut p = port("Gi1/0/1");
        p.status = PortStatus::Connected;
        p.speed_mbps = Some(1000);
        p.counters =
            Some(Counters { in_packets: 10_000_000, crc: 3, in_errors: 3, ..Default::default() });
        assert!(health(&p, PortRole::Access).is_empty(), "3 in ten million is noise");
        p.counters =
            Some(Counters { in_packets: 10_000, crc: 400, in_errors: 420, ..Default::default() });
        p.duplex = Some(Duplex::Half);
        let issues = health(&p, PortRole::Access);
        assert_eq!(issues[0].id, "input-errors");
        assert_eq!(issues[0].severity, Severity::High);
        assert!(issues.iter().any(|i| i.id == "half-duplex"));
    }

    #[test]
    fn forecasts_need_history() {
        assert!(forecast(&[(0.0, 50.0), (1.0, 51.0)]).is_none());
        assert!(
            forecast(&(0..10).map(|d| (f64::from(d), 50.0)).collect::<Vec<_>>()).is_none(),
            "9 days"
        );
        let points: Vec<_> = (0..60).map(|d| (f64::from(d), 60.0 + f64::from(d) * 0.1)).collect();
        let f = forecast(&points).unwrap();
        assert!((f.per_month - 3.0).abs() < 1e-6);
        assert!((f.days_to_90.unwrap() - 241.0).abs() < 1.0);
        assert!(f.fit > 0.999);
        let flat: Vec<_> = (0..60).map(|d| (f64::from(d), 60.0)).collect();
        assert_eq!(forecast(&flat).unwrap().days_to_90, None);
    }
}
