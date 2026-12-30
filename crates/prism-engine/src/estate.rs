//! The whole network in memory: analyzed once per collection, queried many times.

use prism_core::analysis::{
    self, Forecast, Guard, GuardContext, GuardLevel, Idle, IdleBound, Issue, Observed, Reclaim,
};
use prism_core::change;
use prism_core::config::Config;
use prism_core::ifname::IfName;
use prism_core::model::*;
use prism_core::policy::{self, Compliance, Outcome, Scope, Subject};
use prism_core::query::{Field, FieldKind, Query, Record as Queryable};
use prism_core::time::{self, Day, Moment};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use ts_rs::TS;

use crate::error::{Code, Error, Result};
use crate::inventory::Overlap;
use crate::settings::Settings;
use crate::ssh::{Algorithms, Endpoint, Posture, Security};

/// What PRISM knows about a device apart from what it collects from it.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: i64,
    pub source_id: i64,
    pub source: String,
    pub hostname: String,
    pub address: String,
    pub site: String,
    pub role: String,
    pub os: OsFamily,
    pub model: Option<String>,
    pub version: Option<String>,
    pub serial: Option<String>,
    pub tags: Vec<String>,
    pub notes: String,
    pub connect_host: Option<String>,
    pub connect_port: Option<u16>,
    pub credential_id: Option<i64>,
    pub algorithms: Option<Algorithms>,
    /// What the source says about it, for example "Unreachable".
    pub reachability: Option<String>,
    pub lab: bool,
    pub security: Option<Security>,
    pub last_error: Option<Error>,
    pub last_attempt: Option<Moment>,
    pub missing_since: Option<Moment>,
}

impl Device {
    /// Where PRISM connects to. Two records with the same one are the same switch.
    pub fn endpoint(&self) -> Endpoint {
        Endpoint {
            host: self.connect_host.as_ref().unwrap_or(&self.address).to_lowercase(),
            port: self.connect_port.unwrap_or(22),
        }
    }
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Port {
    #[serde(skip)]
    pub facts: PortFacts,
    pub role: PortRole,
    pub role_reasons: Vec<String>,
    pub idle: Idle,
    pub issues: Vec<Issue>,
    pub guards: Vec<Guard>,
    pub reclaim: Reclaim,
    pub identity: Compliance,
    /// Rules this port fails, as indexes into the compiled policy.
    #[serde(skip)]
    pub failing: Vec<u16>,
}

/// How one rule came out on one device.
#[derive(Debug, Clone, Default)]
pub struct RuleResult {
    pub rule: u16,
    pub pass: u32,
    pub fail: u32,
    pub waived: u32,
    pub unknown: u32,
}

/// Everything derived from one collection.
#[derive(Debug, Clone)]
pub struct View {
    pub collected_at: Moment,
    pub facts: DeviceFacts,
    pub coverage: Coverage,
    pub ports: Vec<Port>,
    pub results: Vec<RuleResult>,
    pub score: Option<f64>,
    pub config_id: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct Record {
    pub device: Device,
    pub view: Option<Arc<View>>,
}

/// An accepted deviation from a rule.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Exception {
    pub id: i64,
    pub rule: String,
    pub device_id: Option<i64>,
    pub port: Option<String>,
    pub reason: String,
    pub created_by: String,
    pub created_at: Moment,
    pub expires_at: Moment,
}

impl Exception {
    fn covers(&self, rule: &str, device: i64, port: Option<&str>, now: Moment) -> bool {
        self.rule == rule
            && self.expires_at > now
            && self.device_id.is_none_or(|d| d == device)
            && self.port.as_deref().is_none_or(|p| Some(p) == port)
    }
}

/// What the analysis needs besides the snapshot.
pub struct Context<'a> {
    pub policy: &'a policy::Engine,
    pub settings: &'a Settings,
    pub exceptions: &'a [Exception],
    pub sightings: &'a HashMap<String, Observed>,
    pub now: Moment,
}

/// The rule id used for exceptions that protect a port from being reclaimed.
pub const KEEP_PORT: &str = "keep-port";

pub fn analyze(device: i64, snapshot: Snapshot, config: Option<&Config>, cx: &Context) -> View {
    let Snapshot { collected_at, facts, ports, coverage, .. } = snapshot;
    let mut results: Vec<RuleResult> = (0..cx.policy.rules.len())
        .map(|i| RuleResult { rule: i as u16, ..RuleResult::default() })
        .collect();
    let mut tally = |i: usize, outcome: Outcome, port: Option<&str>| {
        let r = &mut results[i];
        match outcome {
            Outcome::Pass => r.pass += 1,
            Outcome::Unknown => r.unknown += 1,
            Outcome::NotApplicable => {}
            Outcome::Fail => {
                let id = &cx.policy.rules[i].rule.id;
                if cx.exceptions.iter().any(|e| e.covers(id, device, port, cx.now)) {
                    r.waived += 1;
                } else {
                    r.fail += 1;
                    return true;
                }
            }
        }
        false
    };

    for (i, rule) in
        cx.policy.rules.iter().enumerate().filter(|(_, r)| r.rule.scope == Scope::Device)
    {
        tally(i, rule.outcome(Subject { os: facts.os, config, port: None }), None);
    }

    let none = Observed::default();
    let ports = ports
        .into_iter()
        .map(|mut p| {
            let (role, role_reasons) = analysis::classify(&p);
            let key = p.name.to_string();
            let seen = cx.sightings.get(&key).unwrap_or(&none);
            let idle = analysis::idle(&p, facts.uptime_secs, seen, cx.now);
            let issues = analysis::health(&p, role);
            let kept = cx
                .exceptions
                .iter()
                .find(|e| e.covers(KEEP_PORT, device, Some(&key), cx.now))
                .map(|e| e.reason.as_str());
            let guards = analysis::guards(
                &p,
                role,
                &idle,
                seen,
                GuardContext {
                    policy: &cx.settings.guard,
                    coverage: &coverage,
                    collected_at,
                    now: cx.now,
                    exception: kept,
                },
            );
            let reclaim = analysis::reclaim(&p, role, &idle, &guards, &cx.settings.guard);
            let subject = Subject { os: facts.os, config, port: Some((&p, role)) };
            let failing = cx
                .policy
                .rules
                .iter()
                .enumerate()
                .filter(|(_, r)| r.rule.scope == Scope::Port)
                .filter_map(|(i, r)| tally(i, r.outcome(subject), Some(&key)).then_some(i as u16))
                .collect();
            let identity = change::pack_state(cx.policy, policy::IDENTITY_PACK, subject);
            // Re-read from the stored configuration when someone asks for evidence.
            p.config = Vec::new();
            Port { facts: p, role, role_reasons, idle, issues, guards, reclaim, identity, failing }
        })
        .collect();

    results.retain(|r| r.pass + r.fail + r.waived + r.unknown > 0);
    let score = policy::score(results.iter().map(|r| {
        let outcome = match (r.fail, r.pass + r.waived) {
            (1.., _) => Outcome::Fail,
            (0, 1..) => Outcome::Pass,
            _ => Outcome::Unknown,
        };
        (cx.policy.rules[usize::from(r.rule)].rule.severity, outcome)
    }));
    View { collected_at, facts, coverage, ports, results, score, config_id: None }
}

// ─────────────────────────────── searching ──────────────────────────────────

pub struct PortRef<'a> {
    pub device: &'a Device,
    pub view: &'a View,
    pub port: &'a Port,
    pub policy: &'a policy::Engine,
}

const fn field(
    name: &'static str,
    kind: FieldKind,
    help: &'static str,
    values: &'static [&'static str],
) -> Field {
    Field { name, kind, help, values }
}

const STATUSES: &[&str] = &["connected", "not-connected", "admin-down", "err-disabled", "unknown"];
const ROLES: &[&str] = &[
    "access",
    "access-voice",
    "access-point",
    "uplink",
    "trunk",
    "channel-member",
    "port-channel",
    "routed",
    "svi",
    "loopback",
    "tunnel",
    "management",
    "internal",
    "unconfigured",
];
const RECLAIMS: &[&str] = &["ready", "review", "waiting", "blocked", "parked", "not-applicable"];
const GUARDS: &[&str] = &[
    "neighbor",
    "poe",
    "session",
    "stp-root",
    "exception",
    "keyword",
    "vlan",
    "recent-mac",
    "no-evidence",
    "coverage",
    "stale",
];
const IDENTITIES: &[&str] = &["compliant", "partial", "non-compliant", "not-applicable", "unknown"];
const SYSTEMS: &[&str] = &["ios", "ios-xe", "nx-os", "unknown"];
const SEVERITIES: &[&str] = &["critical", "high", "medium", "low", "info"];

fn severity_key(s: Option<Severity>) -> &'static str {
    s.map_or("none", Severity::as_str)
}

impl Port {
    pub fn severity(&self) -> Option<Severity> {
        self.issues.iter().map(|i| i.severity).max()
    }
    fn errors(&self) -> Option<f64> {
        self.facts.counters.map(|c| (c.in_errors + c.out_errors) as f64)
    }
    fn vlan(&self) -> Option<u16> {
        if self.facts.mode == PortMode::Trunk {
            self.facts.native_vlan
        } else {
            self.facts.access_vlan
        }
    }
    /// Busiest direction as a percentage of the port's speed.
    pub fn utilization(&self) -> Option<f64> {
        let c = self.facts.counters?;
        let speed = f64::from(self.facts.speed_mbps?) * 1e6;
        (speed > 0.0 && self.facts.status == PortStatus::Connected)
            .then(|| c.in_bps.max(c.out_bps) as f64 / speed * 100.0)
    }
}

impl Queryable for PortRef<'_> {
    const FIELDS: &'static [Field] = &[
        field("device", FieldKind::Text, "Switch hostname", &[]),
        field("site", FieldKind::Text, "Site of the switch", &[]),
        field("address", FieldKind::Text, "Management address", &[]),
        field("os", FieldKind::Choice, "Operating system", SYSTEMS),
        field("model", FieldKind::Text, "Hardware model", &[]),
        field("tag", FieldKind::Text, "Device tag", &[]),
        field("port", FieldKind::Text, "Interface name, short or long", &[]),
        field("description", FieldKind::Text, "Port description", &[]),
        field("status", FieldKind::Choice, "Link state", STATUSES),
        field("role", FieldKind::Choice, "What the port is used for", ROLES),
        field("vlan", FieldKind::Number, "Access VLAN, or native VLAN of a trunk", &[]),
        field("voice", FieldKind::Number, "Voice VLAN", &[]),
        field("speed", FieldKind::Number, "Speed in Mb/s", &[]),
        field("idle", FieldKind::Number, "Days without a link", &[]),
        field("reclaim", FieldKind::Choice, "Whether the port can be taken back", RECLAIMS),
        field("guard", FieldKind::Choice, "What speaks against taking the port back", GUARDS),
        field("identity", FieldKind::Choice, "802.1X and MAB state", IDENTITIES),
        field("rule", FieldKind::Text, "A policy rule the port fails", &[]),
        field("issue", FieldKind::Text, "A health problem on the port", &[]),
        field("severity", FieldKind::Choice, "Worst health problem", SEVERITIES),
        field("neighbor", FieldKind::Text, "Name or platform of what is connected", &[]),
        field("mac", FieldKind::Text, "A MAC address learned on the port", &[]),
        field("macs", FieldKind::Number, "How many MAC addresses it has learned", &[]),
        field("watts", FieldKind::Number, "Power drawn, in watts", &[]),
        field("errors", FieldKind::Number, "Input and output errors", &[]),
        field("util", FieldKind::Number, "Busiest direction, % of speed", &[]),
        field("channel", FieldKind::Text, "Port channel it belongs to", &[]),
    ];

    fn text(&self, f: usize, test: &mut dyn FnMut(&str) -> bool) -> bool {
        let (d, p) = (self.device, self.port);
        match Self::FIELDS[f].name {
            "device" => test(&d.hostname),
            "site" => test(&d.site),
            "address" => test(&d.address),
            "os" => test(self.view.facts.os.as_str()),
            "model" => d.model.as_deref().is_some_and(test),
            "tag" => d.tags.iter().any(|t| test(t)),
            "port" => test(&p.facts.name.short()) || test(&p.facts.name.to_string()),
            "description" => p.facts.description.as_deref().is_some_and(test),
            "status" => test(p.facts.status.as_str()),
            "role" => test(p.role.as_str()),
            "reclaim" => test(p.reclaim.as_str()),
            "guard" => p.guards.iter().any(|g| test(&g.id)),
            "identity" => test(p.identity.as_str()),
            "rule" => p.failing.iter().any(|&i| test(&self.policy.rules[usize::from(i)].rule.id)),
            "issue" => p.issues.iter().any(|i| test(&i.id) || test(&i.title)),
            "severity" => p.severity().is_some_and(|s| test(s.as_str())),
            "neighbor" => p
                .facts
                .neighbors
                .iter()
                .any(|n| test(&n.name) || n.platform.as_deref().is_some_and(&mut *test)),
            "mac" => p.facts.macs.iter().any(|m| test(&m.mac)),
            "channel" => p.facts.channel.as_ref().is_some_and(|c| test(&c.short())),
            _ => false,
        }
    }

    fn number(&self, f: usize) -> Option<f64> {
        let p = self.port;
        match Self::FIELDS[f].name {
            "vlan" => p.vlan().map(f64::from),
            "voice" => p.facts.voice_vlan.map(f64::from),
            "speed" => p.facts.speed_mbps.map(f64::from),
            "idle" => p.idle.days,
            "macs" => Some(p.facts.macs.len() as f64),
            "watts" => p.facts.poe.as_ref().map(|w| w.watts),
            "errors" => p.errors(),
            "util" => p.utilization(),
            _ => None,
        }
    }

    fn anything(&self, test: &mut dyn FnMut(&str) -> bool) -> bool {
        let p = &self.port.facts;
        test(&self.device.hostname)
            || test(&p.name.short())
            || test(&p.name.to_string())
            || p.description.as_deref().is_some_and(&mut *test)
            || p.neighbors.iter().any(|n| test(&n.name))
            || p.macs.iter().any(|m| test(&m.mac))
            || test(&self.device.site)
            || test(&self.device.address)
    }
}

/// How current the data about a device is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum Freshness {
    Current,
    /// Older than the limit in settings.
    Stale,
    /// The last attempt failed, but there is older data.
    Failing,
    Failed,
    Never,
}

impl Freshness {
    fn as_str(self) -> &'static str {
        match self {
            Self::Current => "current",
            Self::Stale => "stale",
            Self::Failing => "failing",
            Self::Failed => "failed",
            Self::Never => "never",
        }
    }
}

impl Record {
    pub fn freshness(&self, stale_hours: u32, now: Moment) -> Freshness {
        match (&self.view, &self.device.last_error) {
            (Some(_), Some(_)) => Freshness::Failing,
            (None, Some(_)) => Freshness::Failed,
            (None, None) => Freshness::Never,
            (Some(v), None) if now - v.collected_at > time::hours(stale_hours.into()) => {
                Freshness::Stale
            }
            _ => Freshness::Current,
        }
    }
    fn edge(&self) -> impl Iterator<Item = &Port> {
        self.view.iter().flat_map(|v| &v.ports).filter(|p| p.role.is_edge())
    }
}

pub struct DeviceRef<'a> {
    pub record: &'a Record,
    pub freshness: Freshness,
}

impl Queryable for DeviceRef<'_> {
    const FIELDS: &'static [Field] = &[
        field("device", FieldKind::Text, "Hostname", &[]),
        field("address", FieldKind::Text, "Management address", &[]),
        field("site", FieldKind::Text, "Site", &[]),
        field("role", FieldKind::Text, "Role in the network, such as ACCESS", &[]),
        field("os", FieldKind::Choice, "Operating system", SYSTEMS),
        field("model", FieldKind::Text, "Hardware model", &[]),
        field("version", FieldKind::Text, "Software version", &[]),
        field("serial", FieldKind::Text, "Serial number", &[]),
        field("tag", FieldKind::Text, "Tag", &[]),
        field("source", FieldKind::Text, "Where the device came from", &[]),
        field(
            "data",
            FieldKind::Choice,
            "How current its data is",
            &["current", "stale", "failing", "failed", "never"],
        ),
        field("score", FieldKind::Number, "Policy score, 0 to 100", &[]),
        field("ports", FieldKind::Number, "Edge ports", &[]),
        field("free", FieldKind::Number, "Edge ports without a link", &[]),
        field("reclaimable", FieldKind::Number, "Ports ready to be taken back", &[]),
        field("uptime", FieldKind::Number, "Days since the last reload", &[]),
        field(
            "security",
            FieldKind::Choice,
            "Strength of the SSH session",
            &["quantum-safe", "modern", "weak"],
        ),
        field("vlan", FieldKind::Number, "A VLAN the device carries", &[]),
    ];

    fn text(&self, f: usize, test: &mut dyn FnMut(&str) -> bool) -> bool {
        let d = &self.record.device;
        match Self::FIELDS[f].name {
            "device" => test(&d.hostname),
            "address" => test(&d.address),
            "site" => test(&d.site),
            "role" => test(&d.role),
            "os" => test(d.os.as_str()),
            "model" => d.model.as_deref().is_some_and(test),
            "version" => d.version.as_deref().is_some_and(test),
            "serial" => d.serial.as_deref().is_some_and(test),
            "tag" => d.tags.iter().any(|t| test(t)),
            "source" => test(&d.source),
            "data" => test(self.freshness.as_str()),
            "security" => d.security.as_ref().is_some_and(|s| test(posture_key(s.posture))),
            _ => false,
        }
    }

    fn number(&self, f: usize) -> Option<f64> {
        let r = self.record;
        let v = r.view.as_ref()?;
        match Self::FIELDS[f].name {
            "score" => v.score,
            "ports" => Some(r.edge().count() as f64),
            "free" => {
                Some(r.edge().filter(|p| p.facts.status != PortStatus::Connected).count() as f64)
            }
            "reclaimable" => Some(r.edge().filter(|p| p.reclaim == Reclaim::Ready).count() as f64),
            "uptime" => v.facts.uptime_secs.map(|s| s as f64 / analysis::DAY),
            _ => None,
        }
    }

    fn anything(&self, test: &mut dyn FnMut(&str) -> bool) -> bool {
        let d = &self.record.device;
        [&d.hostname, &d.address, &d.site, &d.role].into_iter().any(|t| test(t))
            || [&d.model, &d.version, &d.serial].into_iter().flatten().any(|t| test(t))
            || d.tags.iter().any(|t| test(t))
    }
}

pub fn posture_key(p: Posture) -> &'static str {
    match p {
        Posture::QuantumSafe => "quantum-safe",
        Posture::Modern => "modern",
        Posture::Weak => "weak",
    }
}

// ────────────────────────────── answers ─────────────────────────────────────

#[derive(Debug, Clone, Default, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(optional_fields = nullable)]
pub struct Search {
    pub query: String,
    pub sort: Option<String>,
    pub descending: bool,
    pub offset: usize,
    pub limit: usize,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PortRow {
    pub device_id: i64,
    pub device: String,
    pub site: String,
    pub name: String,
    pub port: String,
    pub description: Option<String>,
    pub status: PortStatus,
    pub role: PortRole,
    pub vlan: Option<u16>,
    pub voice: Option<u16>,
    pub trunk: bool,
    pub speed: Option<u32>,
    pub watts: Option<f64>,
    pub idle_days: Option<f64>,
    pub idle_bound: IdleBound,
    pub reclaim: Reclaim,
    pub severity: Option<Severity>,
    pub issue: Option<String>,
    pub identity: Compliance,
    pub failing: usize,
    pub neighbor: Option<String>,
    pub neighbor_kind: Option<NeighborKind>,
    pub macs: usize,
    pub util: Option<f64>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Facet {
    pub value: String,
    pub count: u32,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PortPage {
    pub total: usize,
    pub rows: Vec<PortRow>,
    /// Counts over everything that matched, by field.
    pub facets: BTreeMap<String, Vec<Facet>>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DeviceRow {
    pub id: i64,
    pub hostname: String,
    pub address: String,
    pub site: String,
    pub role: String,
    pub os: OsFamily,
    pub model: Option<String>,
    pub version: Option<String>,
    pub serial: Option<String>,
    pub members: usize,
    pub tags: Vec<String>,
    pub source: String,
    pub lab: bool,
    pub data: Freshness,
    pub collected_at: Option<Moment>,
    pub error: Option<String>,
    pub score: Option<f64>,
    pub ports: usize,
    pub used: usize,
    pub reclaimable: usize,
    pub uptime_days: Option<f64>,
    pub security: Option<Posture>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DevicePage {
    pub total: usize,
    pub rows: Vec<DeviceRow>,
    pub facets: BTreeMap<String, Vec<Facet>>,
}

/// One port on the wall: name, status, role, reclaim, identity, worst issue,
/// idle days (-1 unknown), VLAN, watts, speed, utilization %.
#[derive(Debug, Clone, Serialize, TS)]
pub struct WallPort(
    String,
    PortStatus,
    PortRole,
    Reclaim,
    Compliance,
    Option<Severity>,
    f32,
    u16,
    f32,
    u32,
    f32,
);

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct WallDevice {
    pub id: i64,
    pub hostname: String,
    pub site: String,
    pub model: Option<String>,
    pub os: OsFamily,
    pub data: Freshness,
    pub score: Option<f64>,
    pub ports: Vec<WallPort>,
}

#[derive(Debug, Clone, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SiteSummary {
    pub site: String,
    pub devices: u32,
    pub ports: u32,
    pub used: u32,
    pub reclaimable: u32,
    pub parked: u32,
    pub poe_watts: f64,
    pub score: Option<f64>,
    pub forecast: Option<Forecast>,
}

/// Unused ports: what could be taken back, where, and what speaks against the rest.
#[derive(Debug, Clone, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ReclaimSummary {
    pub sites: Vec<ReclaimSite>,
    /// Why ports need a look or are protected. A port counts once for each reason.
    pub reasons: Vec<ReclaimReason>,
    /// Edge ports without a link that are not shut down, by how long they have been idle:
    /// under 30, 60, 90, 180 and 365 days, longer, and unknown.
    pub idle: [u32; 7],
    pub min_idle_days: u32,
}

#[derive(Debug, Clone, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ReclaimSite {
    pub site: String,
    pub ready: u32,
    pub review: u32,
    pub waiting: u32,
    pub blocked: u32,
    pub parked: u32,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ReclaimReason {
    /// The search `guard:<id>` finds these ports.
    pub id: String,
    pub level: GuardLevel,
    pub ports: u32,
    /// How it reads on one of them.
    pub example: String,
}

/// Something worth a person's time, with the search that shows it.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Attention {
    pub id: String,
    pub severity: Severity,
    pub title: String,
    pub detail: String,
    pub count: u32,
    /// Where to go: a page and the query to open it with.
    pub page: String,
    pub query: String,
}

/// The few that matter most. A list that names everything helps nobody.
pub fn most_urgent(mut all: Vec<Attention>) -> Vec<Attention> {
    all.sort_by(|a, b| b.severity.cmp(&a.severity).then_with(|| b.count.cmp(&a.count)));
    all.truncate(8);
    all
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Trend {
    pub name: String,
    pub points: Vec<TrendPoint>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TrendPoint {
    #[ts(type = "string")]
    pub day: Day,
    pub value: f64,
    /// Invented for the lab, not measured.
    pub simulated: bool,
}

#[derive(Debug, Clone, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    pub devices: u32,
    pub data: BTreeMap<String, u32>,
    pub ports: u32,
    pub status: BTreeMap<String, u32>,
    pub roles: BTreeMap<String, u32>,
    pub reclaim: BTreeMap<String, u32>,
    pub identity: BTreeMap<String, u32>,
    pub security: BTreeMap<String, u32>,
    pub findings: BTreeMap<String, u32>,
    /// Unused edge ports by how long: 0-30, 30-60, 60-90, 90-180, 180-365, longer, unknown.
    pub idle: [u32; 7],
    pub edge_ports: u32,
    pub edge_used: u32,
    pub score: Option<f64>,
    pub poe_watts: f64,
    pub sites: Vec<SiteSummary>,
    pub attention: Vec<Attention>,
    pub trends: Vec<Trend>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TopologyNode {
    pub id: String,
    pub device_id: Option<i64>,
    pub name: String,
    pub site: String,
    pub kind: NeighborKind,
    pub platform: Option<String>,
    pub data: Option<Freshness>,
    pub score: Option<f64>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TopologyLink {
    pub from: String,
    pub to: String,
    /// `Te1/1/1 ↔ Te1/0/3`, one per cable.
    pub cables: Vec<String>,
    pub speed: u64,
    pub util: Option<f64>,
    /// Only one side reported it.
    pub one_sided: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Topology {
    pub nodes: Vec<TopologyNode>,
    pub links: Vec<TopologyLink>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RuleSummary {
    pub rule: String,
    pub pack: String,
    pub pack_name: String,
    pub title: String,
    pub severity: Severity,
    pub scope: Scope,
    pub fixable: bool,
    pub devices: u32,
    pub fail: u32,
    pub pass: u32,
    pub waived: u32,
    pub unknown: u32,
}

#[derive(Default)]
pub struct Estate {
    pub devices: BTreeMap<i64, Arc<Record>>,
    /// Goes up with every change, so the interface knows when to ask again.
    pub revision: u64,
}

fn compare(a: &SortKey, b: &SortKey) -> std::cmp::Ordering {
    match (a, b) {
        (SortKey::Number(x), SortKey::Number(y)) => x.total_cmp(y),
        (SortKey::Text(x), SortKey::Text(y)) => x.cmp(y),
        // Whatever is unknown goes last, in both directions.
        (SortKey::None, SortKey::None) => std::cmp::Ordering::Equal,
        (SortKey::None, _) => std::cmp::Ordering::Greater,
        (_, SortKey::None) => std::cmp::Ordering::Less,
        (SortKey::Number(_), SortKey::Text(_)) => std::cmp::Ordering::Less,
        (SortKey::Text(_), SortKey::Number(_)) => std::cmp::Ordering::Greater,
    }
}

enum SortKey {
    None,
    Number(f64),
    Text(String),
}

impl SortKey {
    fn number(v: Option<f64>) -> Self {
        v.map_or(Self::None, Self::Number)
    }
    fn text(v: Option<&str>) -> Self {
        v.filter(|t| !t.is_empty()).map_or(Self::None, |t| Self::Text(t.to_lowercase()))
    }
}

/// Sort, then cut out one page.
fn page<T>(mut keyed: Vec<(SortKey, T)>, s: &Search) -> Vec<T> {
    keyed.sort_by(|(a, _), (b, _)| {
        let order = compare(a, b);
        let unknown = matches!(a, SortKey::None) || matches!(b, SortKey::None);
        if s.descending && !unknown { order.reverse() } else { order }
    });
    let limit = if s.limit == 0 { 100 } else { s.limit.min(5000) };
    keyed.into_iter().skip(s.offset).take(limit).map(|(_, t)| t).collect()
}

fn bump(map: &mut HashMap<&'static str, HashMap<String, u32>>, facet: &'static str, value: &str) {
    if !value.is_empty() {
        let counts = map.entry(facet).or_default();
        match counts.get_mut(value) {
            Some(n) => *n += 1,
            None => {
                counts.insert(value.to_string(), 1);
            }
        }
    }
}

fn finish_facets(map: HashMap<&'static str, HashMap<String, u32>>) -> BTreeMap<String, Vec<Facet>> {
    map.into_iter()
        .map(|(name, counts)| {
            let mut list: Vec<Facet> =
                counts.into_iter().map(|(value, count)| Facet { value, count }).collect();
            list.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.value.cmp(&b.value)));
            list.truncate(40);
            (name.to_string(), list)
        })
        .collect()
}

pub fn parse_query<R: Queryable>(text: &str) -> Result<Query> {
    Query::parse::<R>(text)
        .map_err(|e| Error::invalid(e.message.clone()).detail(format!("{}-{}", e.start, e.end)))
}

impl Estate {
    /// For each source, how many of its devices another source has too: reached at the same
    /// place, or with the same serial number.
    pub fn overlaps(&self) -> HashMap<i64, Vec<Overlap>> {
        let mut holders: HashMap<String, BTreeMap<i64, &str>> = HashMap::new();
        let keys = |d: &Device| {
            let serial = d.serial.as_deref().map(str::trim).filter(|s| !s.is_empty());
            [Some(d.endpoint().to_string()), serial.map(|s| format!("serial {s}"))]
        };
        for d in self.devices.values().map(|r| &r.device) {
            for key in keys(d).into_iter().flatten() {
                holders.entry(key).or_default().insert(d.source_id, &d.source);
            }
        }
        let mut found: HashMap<i64, BTreeMap<&str, u32>> = HashMap::new();
        for d in self.devices.values().map(|r| &r.device) {
            let others: BTreeMap<i64, &str> = keys(d)
                .iter()
                .flatten()
                .flat_map(|k| &holders[k])
                .filter(|(id, _)| **id != d.source_id)
                .map(|(id, name)| (*id, *name))
                .collect();
            for name in others.values() {
                *found.entry(d.source_id).or_default().entry(name).or_default() += 1;
            }
        }
        let list = |m: BTreeMap<&str, u32>| {
            m.into_iter()
                .map(|(source, devices)| Overlap { source: source.into(), devices })
                .collect()
        };
        found.into_iter().map(|(id, m)| (id, list(m))).collect()
    }

    pub fn get(&self, id: i64) -> Result<Arc<Record>> {
        self.devices.get(&id).cloned().ok_or_else(|| Error::missing("device"))
    }

    pub fn put(&mut self, record: Record) {
        self.devices.insert(record.device.id, Arc::new(record));
        self.revision += 1;
    }

    pub fn remove(&mut self, id: i64) {
        self.devices.remove(&id);
        self.revision += 1;
    }

    fn views(&self) -> impl Iterator<Item = (&Arc<Record>, &Arc<View>)> {
        self.devices.values().filter_map(|r| r.view.as_ref().map(|v| (r, v)))
    }

    /// Every port that matches, in device and port order.
    pub fn select<'a>(
        &'a self,
        q: &'a Query,
        policy: &'a policy::Engine,
    ) -> impl Iterator<Item = PortRef<'a>> {
        self.views()
            .flat_map(move |(r, v)| {
                v.ports.iter().map(move |port| PortRef { device: &r.device, view: v, port, policy })
            })
            .filter(move |p| q.matches(p))
    }

    pub fn ports(&self, s: &Search, policy: &policy::Engine) -> Result<PortPage> {
        let q = parse_query::<PortRef>(&s.query)?;
        let mut facets = HashMap::new();
        let mut hits: Vec<(SortKey, PortRef)> = Vec::new();
        for p in self.select(&q, policy) {
            bump(&mut facets, "status", p.port.facts.status.as_str());
            bump(&mut facets, "role", p.port.role.as_str());
            bump(&mut facets, "reclaim", p.port.reclaim.as_str());
            bump(&mut facets, "identity", p.port.identity.as_str());
            bump(&mut facets, "severity", severity_key(p.port.severity()));
            bump(&mut facets, "site", &p.device.site);
            let key = match s.sort.as_deref().unwrap_or("device") {
                "description" => SortKey::text(p.port.facts.description.as_deref()),
                "status" => SortKey::text(Some(p.port.facts.status.as_str())),
                "role" => SortKey::text(Some(p.port.role.as_str())),
                "vlan" => SortKey::number(p.port.vlan().map(f64::from)),
                "speed" => SortKey::number(p.port.facts.speed_mbps.map(f64::from)),
                "watts" => {
                    SortKey::number(p.port.facts.poe.as_ref().map(|w| w.watts).filter(|w| *w > 0.0))
                }
                "idle" => SortKey::number(p.port.idle.days),
                "reclaim" => SortKey::Number(p.port.reclaim as u8 as f64),
                "identity" => SortKey::text(Some(p.port.identity.as_str())),
                "severity" => SortKey::number(p.port.severity().map(|s| s as u8 as f64)),
                "failing" => SortKey::Number(p.port.failing.len() as f64),
                "neighbor" => {
                    SortKey::text(p.port.facts.neighbors.first().map(|n| n.name.as_str()))
                }
                "macs" => SortKey::Number(p.port.facts.macs.len() as f64),
                "util" => SortKey::number(p.port.utilization()),
                "site" => SortKey::text(Some(&p.device.site)),
                // Already in device order, because the map is; keep natural port order within it.
                _ => SortKey::text(Some(&p.device.hostname)),
            };
            hits.push((key, p));
        }
        let total = hits.len();
        let rows = page(hits, s).iter().map(port_row).collect();
        Ok(PortPage { total, rows, facets: finish_facets(facets) })
    }

    pub fn devices(&self, s: &Search, stale_hours: u32, now: Moment) -> Result<DevicePage> {
        let q = parse_query::<DeviceRef>(&s.query)?;
        let mut facets = HashMap::new();
        let mut hits = Vec::new();
        for r in self.devices.values() {
            let hit = DeviceRef { record: r, freshness: r.freshness(stale_hours, now) };
            if !q.matches(&hit) {
                continue;
            }
            let row = device_row(&hit);
            bump(&mut facets, "site", &row.site);
            bump(&mut facets, "role", &row.role);
            bump(&mut facets, "os", row.os.as_str());
            bump(&mut facets, "data", row.data.as_str());
            bump(&mut facets, "model", row.model.as_deref().unwrap_or(""));
            bump(&mut facets, "security", row.security.map_or("", posture_key));
            let key = match s.sort.as_deref().unwrap_or("device") {
                "address" => SortKey::text(Some(&sortable_address(&row.address))),
                "site" => SortKey::text(Some(&row.site)),
                "role" => SortKey::text(Some(&row.role)),
                "model" => SortKey::text(row.model.as_deref()),
                "version" => SortKey::text(row.version.as_deref()),
                "data" => SortKey::Number(row.data as u8 as f64),
                "collected" => SortKey::number(row.collected_at.map(|t| t.millis() as f64)),
                "score" => SortKey::number(row.score),
                "ports" => SortKey::Number(row.ports as f64),
                "used" => {
                    SortKey::number((row.ports > 0).then_some(row.used as f64 / row.ports as f64))
                }
                "reclaimable" => SortKey::Number(row.reclaimable as f64),
                "uptime" => SortKey::number(row.uptime_days),
                "security" => SortKey::text(row.security.map(posture_key)),
                _ => SortKey::text(Some(&row.hostname)),
            };
            hits.push((key, row));
        }
        Ok(DevicePage { total: hits.len(), rows: page(hits, s), facets: finish_facets(facets) })
    }

    pub fn wall(
        &self,
        query: &str,
        policy: &policy::Engine,
        stale_hours: u32,
        now: Moment,
    ) -> Result<Vec<WallDevice>> {
        let q = parse_query::<PortRef>(query)?;
        let mut out: Vec<WallDevice> = Vec::new();
        for r in self.devices.values() {
            let ports: Vec<WallPort> = r
                .view
                .iter()
                .flat_map(|v| {
                    v.ports.iter().map(move |port| PortRef {
                        device: &r.device,
                        view: v,
                        port,
                        policy,
                    })
                })
                .filter(|p| p.port.facts.name.kind.is_physical() && q.matches(p))
                .map(|p| {
                    let f = &p.port.facts;
                    WallPort(
                        f.name.short(),
                        f.status,
                        p.port.role,
                        p.port.reclaim,
                        p.port.identity,
                        p.port.severity(),
                        p.port.idle.days.map_or(-1.0, |d| d.round() as f32),
                        p.port.vlan().unwrap_or(0),
                        f.poe.as_ref().map_or(0.0, |w| w.watts as f32),
                        f.speed_mbps.unwrap_or(0),
                        p.port.utilization().map_or(0.0, |u| (u * 10.0).round() as f32 / 10.0),
                    )
                })
                .collect();
            if ports.is_empty() && !q.is_empty() {
                continue;
            }
            out.push(WallDevice {
                id: r.device.id,
                hostname: r.device.hostname.clone(),
                site: r.device.site.clone(),
                model: r.device.model.clone(),
                os: r.device.os,
                data: r.freshness(stale_hours, now),
                score: r.view.as_ref().and_then(|v| v.score),
                ports,
            });
        }
        out.sort_by(|a, b| (&a.site, &a.hostname).cmp(&(&b.site, &b.hostname)));
        Ok(out)
    }

    pub fn sites(&self) -> Vec<SiteSummary> {
        let mut sites: BTreeMap<&str, (SiteSummary, Vec<f64>)> = BTreeMap::new();
        for r in self.devices.values() {
            let (s, scores) = sites.entry(&r.device.site).or_default();
            s.devices += 1;
            scores.extend(r.view.as_ref().and_then(|v| v.score));
            for p in r.edge() {
                s.ports += 1;
                s.used += u32::from(p.facts.status == PortStatus::Connected);
                s.reclaimable += u32::from(p.reclaim == Reclaim::Ready);
                s.parked += u32::from(p.reclaim == Reclaim::Parked);
            }
            s.poe_watts += r
                .view
                .iter()
                .flat_map(|v| &v.ports)
                .filter_map(|p| p.facts.poe.as_ref())
                .map(|w| w.watts)
                .sum::<f64>();
        }
        sites
            .into_iter()
            .map(|(site, (s, scores))| SiteSummary {
                site: site.to_string(),
                score: (!scores.is_empty())
                    .then(|| scores.iter().sum::<f64>() / scores.len() as f64),
                ..s
            })
            .collect()
    }

    pub fn reclaim(&self, min_idle_days: u32) -> ReclaimSummary {
        let mut sites: BTreeMap<&str, ReclaimSite> = BTreeMap::new();
        let mut reasons: BTreeMap<&str, ReclaimReason> = BTreeMap::new();
        let mut idle = [0; 7];
        for r in self.devices.values() {
            for p in r.edge() {
                let s = sites.entry(&r.device.site).or_default();
                match p.reclaim {
                    Reclaim::Ready => s.ready += 1,
                    Reclaim::Review => s.review += 1,
                    Reclaim::Waiting => s.waiting += 1,
                    Reclaim::Blocked => s.blocked += 1,
                    Reclaim::Parked => s.parked += 1,
                    Reclaim::NotApplicable => continue,
                }
                if p.reclaim != Reclaim::Parked {
                    idle[idle_bucket(p.idle.days)] += 1;
                }
                if !matches!(p.reclaim, Reclaim::Review | Reclaim::Blocked) {
                    continue;
                }
                for g in p.guards.iter().filter(|g| g.level != GuardLevel::Note && g.id != "stale")
                {
                    let reason = reasons.entry(&g.id).or_insert_with(|| ReclaimReason {
                        id: g.id.clone(),
                        level: g.level,
                        ports: 0,
                        example: g.reason.clone(),
                    });
                    reason.ports += 1;
                    reason.level = reason.level.max(g.level);
                }
            }
        }
        let mut reasons: Vec<ReclaimReason> = reasons.into_values().collect();
        reasons.sort_by_key(|r| std::cmp::Reverse((r.level, r.ports)));
        ReclaimSummary {
            sites: sites
                .into_iter()
                .map(|(site, s)| ReclaimSite { site: site.to_string(), ..s })
                .collect(),
            reasons,
            idle,
            min_idle_days,
        }
    }

    pub fn rules(&self, policy: &policy::Engine) -> Vec<RuleSummary> {
        let mut totals: Vec<RuleResult> = vec![RuleResult::default(); policy.rules.len()];
        let mut devices = vec![0u32; policy.rules.len()];
        for (_, v) in self.views() {
            for r in &v.results {
                let t = &mut totals[usize::from(r.rule)];
                t.pass += r.pass;
                t.fail += r.fail;
                t.waived += r.waived;
                t.unknown += r.unknown;
                devices[usize::from(r.rule)] += u32::from(r.fail > 0);
            }
        }
        let mut out: Vec<RuleSummary> = policy
            .rules
            .iter()
            .zip(totals)
            .zip(devices)
            .map(|((r, t), devices)| RuleSummary {
                rule: r.rule.id.clone(),
                pack: policy.packs[r.pack].id.clone(),
                pack_name: policy.packs[r.pack].name.clone(),
                title: r.rule.title.clone(),
                severity: r.rule.severity,
                scope: r.rule.scope,
                fixable: !r.rule.fix.is_empty(),
                devices,
                fail: t.fail,
                pass: t.pass,
                waived: t.waived,
                unknown: t.unknown,
            })
            .collect();
        out.sort_by(|a, b| {
            ((b.fail > 0), b.severity, b.devices, b.fail).cmp(&(
                (a.fail > 0),
                a.severity,
                a.devices,
                a.fail,
            ))
        });
        out
    }

    pub fn overview(&self, policy: &policy::Engine, settings: &Settings, now: Moment) -> Overview {
        let mut o = Overview {
            devices: self.devices.len() as u32,
            sites: self.sites(),
            ..Overview::default()
        };
        let add = |map: &mut BTreeMap<String, u32>, key: &str| {
            *map.entry(key.to_string()).or_default() += 1
        };
        let mut scores = Vec::new();
        let mut failures: BTreeMap<Code, u32> = BTreeMap::new();
        for r in self.devices.values() {
            add(&mut o.data, r.freshness(settings.guard.stale_after_hours, now).as_str());
            if let Some(s) = &r.device.security {
                add(&mut o.security, posture_key(s.posture));
            }
            if let Some(e) = &r.device.last_error {
                *failures.entry(e.code).or_default() += 1;
            }
            let Some(v) = &r.view else { continue };
            scores.extend(v.score);
            for p in v.ports.iter().filter(|p| p.facts.name.kind.is_physical()) {
                o.ports += 1;
                add(&mut o.status, p.facts.status.as_str());
                add(&mut o.roles, p.role.as_str());
                o.poe_watts += p.facts.poe.as_ref().map_or(0.0, |w| w.watts);
                if !p.role.is_edge() {
                    continue;
                }
                o.edge_ports += 1;
                add(&mut o.reclaim, p.reclaim.as_str());
                add(&mut o.identity, p.identity.as_str());
                if p.facts.status == PortStatus::Connected {
                    o.edge_used += 1;
                } else {
                    o.idle[idle_bucket(p.idle.days)] += 1;
                }
            }
        }
        o.score = (!scores.is_empty()).then(|| scores.iter().sum::<f64>() / scores.len() as f64);
        let rules = self.rules(policy);
        for r in rules.iter().filter(|r| r.fail > 0) {
            add(&mut o.findings, r.severity.as_str());
        }
        o.attention = self.attention(&rules, &o, failures);
        o
    }

    fn attention(
        &self,
        rules: &[RuleSummary],
        o: &Overview,
        failures: BTreeMap<Code, u32>,
    ) -> Vec<Attention> {
        let item =
            |id: &str, severity, title: String, detail: &str, count, page: &str, query: &str| {
                Attention {
                    id: id.into(),
                    severity,
                    title,
                    detail: detail.into(),
                    count,
                    page: page.into(),
                    query: query.into(),
                }
            };
        let n = |count: u32, one: &str, many: &str| {
            format!("{count} {}", if count == 1 { one } else { many })
        };
        let mut out = Vec::new();
        for r in rules.iter().filter(|r| r.fail > 0 && r.severity >= Severity::High).take(4) {
            let on = n(r.devices, "switch", "switches");
            out.push(item(
                &r.rule,
                r.severity,
                r.title.clone(),
                &format!("Fails on {on}"),
                r.devices,
                "compliance",
                &r.rule,
            ));
        }
        let err = o.status.get("err-disabled").copied().unwrap_or(0);
        if err > 0 {
            let title = n(err, "port is", "ports are");
            out.push(item(
                "err-disabled",
                Severity::High,
                format!("{title} err-disabled"),
                "The switch shut them down to protect the network",
                err,
                "ports",
                "status:err-disabled",
            ));
        }
        let mut problems: BTreeMap<&str, (Severity, &str, u32)> = BTreeMap::new();
        for i in self
            .views()
            .flat_map(|(_, v)| &v.ports)
            .flat_map(|p| &p.issues)
            .filter(|i| i.id != "err-disabled")
        {
            problems.entry(&i.id).or_insert((i.severity, &i.title, 0)).2 += 1;
        }
        for (id, (severity, title, count)) in
            problems.into_iter().filter(|(_, p)| p.0 >= Severity::Medium)
        {
            out.push(item(
                id,
                severity,
                title.to_string(),
                &format!("On {}", n(count, "port", "ports")),
                count,
                "ports",
                &format!("issue:{id}"),
            ));
        }
        let failed: u32 = failures.values().sum();
        if failed > 0 {
            let why: Vec<String> =
                failures.iter().map(|(c, n)| format!("{n} {}", c.label())).collect();
            let title = format!("{} could not be read", n(failed, "device", "devices"));
            out.push(item(
                "collection",
                Severity::Medium,
                title,
                &why.join(", "),
                failed,
                "devices",
                "data:failed,failing",
            ));
        }
        let ready = o.reclaim.get("ready").copied().unwrap_or(0);
        if ready > 0 {
            let title = format!("{} can be taken back", n(ready, "unused port", "unused ports"));
            out.push(item(
                "reclaim",
                Severity::Low,
                title,
                "Idle long enough, with nothing protecting them",
                ready,
                "reclaim",
                "",
            ));
        }
        most_urgent(out)
    }

    pub fn topology(&self, stale_hours: u32, now: Moment) -> Topology {
        let by_name: HashMap<String, &Arc<Record>> =
            self.devices.values().map(|r| (r.device.hostname.to_lowercase(), r)).collect();
        let mut nodes: BTreeMap<String, TopologyNode> = BTreeMap::new();
        for r in self.devices.values() {
            let id = r.device.hostname.to_lowercase();
            nodes.insert(
                id.clone(),
                TopologyNode {
                    id,
                    device_id: Some(r.device.id),
                    name: r.device.hostname.clone(),
                    site: r.device.site.clone(),
                    kind: NeighborKind::Switch,
                    platform: r.device.model.clone(),
                    data: Some(r.freshness(stale_hours, now)),
                    score: r.view.as_ref().and_then(|v| v.score),
                },
            );
        }
        struct Edge {
            cables: BTreeMap<(String, String), BTreeSet<String>>,
            speed: u64,
            util: Option<f64>,
        }
        let mut links: BTreeMap<(String, String), Edge> = BTreeMap::new();
        for (r, v) in self.views() {
            let from = r.device.hostname.to_lowercase();
            for p in v.ports.iter().filter(|p| p.facts.name.kind.is_physical()) {
                for n in p.facts.neighbors.iter().filter(|n| n.kind.is_network()) {
                    let to = n.name.to_lowercase();
                    if to == from {
                        continue;
                    }
                    nodes.entry(to.clone()).or_insert_with(|| TopologyNode {
                        id: to.clone(),
                        device_id: None,
                        name: n.name.clone(),
                        site: r.device.site.clone(),
                        kind: n.kind,
                        platform: n.platform.clone(),
                        data: None,
                        score: None,
                    });
                    let mine = p.facts.name.short();
                    let theirs = n.port.as_deref().map_or("?".to_string(), |t| {
                        IfName::parse(t).map_or_else(|| t.to_string(), |n| n.short())
                    });
                    let forward = from <= to;
                    let key = if forward {
                        (from.clone(), to.clone())
                    } else {
                        (to.clone(), from.clone())
                    };
                    let cable = if forward { (mine, theirs) } else { (theirs, mine) };
                    let edge = links.entry(key).or_insert(Edge {
                        cables: BTreeMap::new(),
                        speed: 0,
                        util: None,
                    });
                    let sides = edge.cables.entry(cable).or_default();
                    if sides.is_empty() {
                        edge.speed += u64::from(p.facts.speed_mbps.unwrap_or(0));
                    }
                    sides.insert(from.clone());
                    if let Some(u) = p.utilization() {
                        edge.util = Some(edge.util.map_or(u, |x| x.max(u)));
                    }
                }
            }
        }
        let known = |id: &str| by_name.get(id).is_some_and(|r| r.view.is_some());
        let links = links
            .into_iter()
            .map(|((from, to), e)| TopologyLink {
                one_sided: known(&from) && known(&to) && e.cables.values().any(|s| s.len() < 2),
                cables: e.cables.keys().map(|(a, b)| format!("{a} ↔ {b}")).collect(),
                speed: e.speed,
                util: e.util,
                from,
                to,
            })
            .collect();
        Topology { nodes: nodes.into_values().collect(), links }
    }
}

/// Where an idle time belongs among under 30, 60, 90, 180 and 365 days, longer, and unknown.
fn idle_bucket(days: Option<f64>) -> usize {
    days.map_or(6, |d| {
        [30.0, 60.0, 90.0, 180.0, 365.0].iter().take_while(|limit| d >= **limit).count()
    })
}

/// `10.2.10.9` before `10.10.1.1`.
fn sortable_address(a: &str) -> String {
    a.split('.').map(|o| format!("{o:0>3}")).collect::<Vec<_>>().join(".")
}

fn device_row(d: &DeviceRef) -> DeviceRow {
    let (r, dev) = (d.record, &d.record.device);
    DeviceRow {
        id: dev.id,
        hostname: dev.hostname.clone(),
        address: dev.address.clone(),
        site: dev.site.clone(),
        role: dev.role.clone(),
        os: dev.os,
        model: dev.model.clone(),
        version: dev.version.clone(),
        serial: dev.serial.clone(),
        members: r.view.as_ref().map_or(1, |v| v.facts.members.len().max(1)),
        tags: dev.tags.clone(),
        source: dev.source.clone(),
        lab: dev.lab,
        data: d.freshness,
        collected_at: r.view.as_ref().map(|v| v.collected_at),
        error: dev.last_error.as_ref().map(|e| e.message.clone()),
        score: r.view.as_ref().and_then(|v| v.score),
        ports: r.edge().count(),
        used: r.edge().filter(|p| p.facts.status == PortStatus::Connected).count(),
        reclaimable: r.edge().filter(|p| p.reclaim == Reclaim::Ready).count(),
        uptime_days: r
            .view
            .as_ref()
            .and_then(|v| v.facts.uptime_secs)
            .map(|s| s as f64 / analysis::DAY),
        security: dev.security.as_ref().map(|s| s.posture),
    }
}

fn port_row(p: &PortRef) -> PortRow {
    let f = &p.port.facts;
    let worst = p.port.issues.iter().max_by_key(|i| i.severity);
    let neighbor = f.neighbors.first();
    PortRow {
        device_id: p.device.id,
        device: p.device.hostname.clone(),
        site: p.device.site.clone(),
        name: f.name.to_string(),
        port: f.name.short(),
        description: f.description.clone(),
        status: f.status,
        role: p.port.role,
        vlan: p.port.vlan(),
        voice: f.voice_vlan,
        trunk: f.mode == PortMode::Trunk,
        speed: f.speed_mbps,
        watts: f.poe.as_ref().map(|w| w.watts).filter(|w| *w > 0.0),
        idle_days: p.port.idle.days,
        idle_bound: p.port.idle.bound,
        reclaim: p.port.reclaim,
        severity: worst.map(|i| i.severity),
        issue: worst.map(|i| i.title.clone()),
        identity: p.port.identity,
        failing: p.port.failing.len(),
        neighbor: neighbor.map(|n| n.name.clone()),
        neighbor_kind: neighbor.map(|n| n.kind),
        macs: f.macs.len(),
        util: p.port.utilization(),
    }
}

/// The reasons that stop a port from being changed, strongest first.
pub fn blocking(guards: &[Guard]) -> Option<&Guard> {
    guards.iter().find(|g| g.level == GuardLevel::Block)
}
