//! Planning changes: intent in, exact commands and a proven way back out.
//!
//! Nothing here talks to a device. A plan is a pure function of the intent and the
//! configuration it was made against, so it can be reviewed, hashed, approved and
//! rehearsed before anything is sent.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use ts_rs::TS;

use crate::analysis::{Guard, GuardLevel, classify};
use crate::config::{self, Config, ConfigDiff, DiffOp, EffectiveLine, Node, starts_ci};
use crate::ifname::{IfKind, IfName};
use crate::model::*;
use crate::policy::{self, Compliance, Engine, Outcome, Params, Scope, Subject};
use crate::redact;
use crate::script::{self, Script};
use crate::snapshot::reconfigured;

// ────────────────────────────────── intent ──────────────────────────────────

/// What an operator wants to achieve. The commands follow from it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum Intent {
    /// Take idle ports out of service.
    Park {
        /// Move the port to this VLAN first.
        #[serde(default)]
        vlan: Option<u16>,
        /// Written to the description, so the next person knows what happened.
        #[serde(default)]
        note: String,
    },
    /// Put parked ports back into service.
    Enable,
    Configure {
        settings: PortSettings,
    },
    /// Apply the fixes of policy rules where they fail.
    Remediate {
        rules: Vec<String>,
    },
    /// Commands written by the operator.
    Custom {
        commands: Vec<String>,
        /// Enter them inside each selected port instead of globally.
        per_port: bool,
    },
    /// Go back to an earlier configuration, or part of one.
    Restore {
        #[ts(type = "number")]
        version: i64,
        /// Section headers to restore. Empty means everything.
        #[serde(default)]
        sections: Vec<String>,
    },
    /// Take back what an earlier plan did.
    Undo {
        #[ts(type = "number")]
        plan: i64,
    },
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(optional_fields = nullable)]
pub struct PortSettings {
    /// An empty string removes the description.
    pub description: Option<String>,
    pub enabled: Option<bool>,
    pub mode: Option<PortMode>,
    pub access_vlan: Option<u16>,
    /// 0 removes the voice VLAN.
    pub voice_vlan: Option<u16>,
    /// `auto` or a value in Mb/s.
    pub speed: Option<String>,
    pub duplex: Option<Duplex>,
    pub poe: Option<bool>,
    pub portfast: Option<bool>,
    pub bpdu_guard: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
pub struct PlanOptions {
    /// Include ports whose guards ask for a person to look. The operator has.
    pub include_review: bool,
    /// Include uplinks, trunks and other infrastructure ports.
    pub include_infrastructure: bool,
}

// ─────────────────────────────────── plan ───────────────────────────────────

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize, TS,
)]
#[serde(rename_all = "kebab-case")]
pub enum RiskLevel {
    #[default]
    Low,
    Medium,
    High,
    Critical,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RiskReason {
    pub points: u32,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Risk {
    pub level: RiskLevel,
    pub score: u32,
    pub reasons: Vec<RiskReason>,
}

impl Risk {
    pub fn from_reasons(mut reasons: Vec<RiskReason>) -> Self {
        reasons.sort_by_key(|r| std::cmp::Reverse(r.points));
        let score = reasons.iter().map(|r| r.points).sum::<u32>().min(100);
        let level = match score {
            0..=19 => RiskLevel::Low,
            20..=44 => RiskLevel::Medium,
            45..=69 => RiskLevel::High,
            _ => RiskLevel::Critical,
        };
        Self { level, score, reasons }
    }
}

/// A port, or part of the intent, that the plan leaves alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Skipped {
    pub target: String,
    pub reason: String,
}

/// How a policy pack's verdict would change on this device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PolicyEffect {
    pub rule: String,
    pub title: String,
    pub fixed: u32,
    pub broken: u32,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DevicePlan {
    /// Every port whose configuration this changes.
    pub ports: Vec<String>,
    pub commands: Vec<String>,
    pub rollback: Vec<String>,
    pub diff: ConfigDiff,
    /// Fingerprint of everything this plan touches, as it was when planned.
    pub baseline: String,
    pub risk: Risk,
    pub effects: Vec<PolicyEffect>,
    pub skipped: Vec<Skipped>,
    /// Site parameters that need a value first.
    pub needs: Vec<String>,
    /// Reasons this plan cannot run at all.
    pub blockers: Vec<String>,
}

impl DevicePlan {
    /// The device already is the way the intent wants it.
    pub fn is_noop(&self) -> bool {
        self.diff.is_empty()
    }

    /// Something is missing or in the way, so it cannot run as it is.
    pub fn is_stuck(&self) -> bool {
        !(self.needs.is_empty() && self.blockers.is_empty())
    }
}

pub struct Target<'a> {
    pub facts: &'a PortFacts,
    pub role: PortRole,
    pub guards: &'a [Guard],
}

pub struct PlanRequest<'a> {
    pub intent: &'a Intent,
    pub options: PlanOptions,
    pub os: OsFamily,
    /// Address PRISM uses to reach the device; losing it means losing the device.
    pub address: &'a str,
    pub config: &'a Config,
    /// Every port of the device, for blast radius and policy effects.
    pub all_ports: &'a [Target<'a>],
    /// Ports the operator selected.
    pub selected: &'a BTreeSet<IfName>,
    pub engine: &'a Engine,
    pub params: &'a Params,
    /// The configuration to go back to, for [`Intent::Restore`].
    pub restore: Option<&'a Config>,
    /// The way back that was reviewed with the earlier plan, for [`Intent::Undo`].
    pub undo: Option<&'a [String]>,
    pub today: &'a str,
}

// ────────────────────────────── command safety ──────────────────────────────

/// Commands PRISM never sends, with the reason. They destroy state, leave configuration mode,
/// cannot be undone, or are never shown and so cannot be checked. `*` is any word, and `$` is
/// where the command ends.
const FORBIDDEN: &[(&str, &str)] = &[
    ("reload", "restarts the device"),
    ("write erase", "erases the startup configuration"),
    ("erase", "erases storage"),
    ("delete", "deletes files"),
    ("format", "formats storage"),
    ("squeeze", "rewrites storage"),
    ("copy", "copies files outside a change"),
    ("write", "saving is PRISM's job, after verification"),
    ("configure", "enters another configuration mode"),
    ("end", "leaves configuration mode, so later lines would run as exec commands"),
    ("do", "runs exec commands from configuration mode"),
    ("tclsh", "starts a script interpreter"),
    ("guestshell", "starts a shell"),
    ("run", "starts a shell"),
    ("bash", "starts a shell"),
    ("debug", "can overload the control plane"),
    ("crypto key zeroize", "destroys the keys SSH depends on"),
    ("crypto key generate", "replaces the keys SSH depends on"),
    ("crypto pki authenticate", "asks questions that a person has to answer"),
    ("crypto pki enroll", "asks questions that a person has to answer"),
    ("crypto pki export", "asks questions that a person has to answer"),
    ("crypto pki import", "asks questions that a person has to answer"),
    ("no crypto pki", "destroys certificates"),
    ("config-register", "changes how the device boots"),
    ("boot", "changes how the device boots"),
    ("license", "changes licensing"),
    ("event manager", "installs scripts on the device"),
    ("no username", "can lock every administrator out"),
    ("no aaa", "can lock every administrator out"),
    ("no enable", "can lock every administrator out"),
    ("no ip ssh", "can lock PRISM and every administrator out"),
    ("no feature ssh", "can lock PRISM and every administrator out"),
    ("no ip routing", "removes every route"),
    ("no router", "removes a routing process"),
    ("no spanning-tree vlan $", "turns loop protection off"),
    ("no spanning-tree vlan * $", "turns loop protection off"),
    ("no vlan", "removes a VLAN from the whole switch"),
    ("vtp", "can overwrite the VLANs of every switch in the domain"),
    ("macro apply", MACRO),
    ("macro auto", MACRO),
    ("macro global", MACRO),
    ("macro trace", MACRO),
    ("macro name", "makes the device take the lines after it as text"),
    ("spanning-tree mst * root", MACRO),
    ("spanning-tree vlan * root", MACRO),
    ("switchport host", MACRO),
];

const MACRO: &str = "stands for other commands, and only those are shown. Enter them instead";

/// Features of NX-OS that have no configuration of their own to lose.
const BARE_FEATURES: [&str; 5] =
    ["bash-shell", "http-server", "scp-server", "sftp-server", "telnet"];

/// Why PRISM will not send a command, if it will not.
pub fn forbidden(command: &str, os: OsFamily) -> Option<&'static str> {
    let words: Vec<String> = command.split_whitespace().map(str::to_ascii_lowercase).collect();
    if command.chars().any(|c| c.is_control()) {
        return Some("contains a control character");
    }
    if words.first().is_some_and(|w| w.len() >= 3 && "banner".starts_with(w.as_str()))
        && !config::is_whole_banner(command)
    {
        return Some(
            "needs its whole text on one line, as in \"banner login ~text~\". Otherwise the device reads later commands as text",
        );
    }
    let is = |entry: &str| {
        // IOS accepts abbreviations: `rel`, `del`, `wr er` and `conf t` all work. After `no`
        // they have to be longer, so that `no switchport …` is not taken for something else.
        let shortest = if entry.starts_with("no ") { 4 } else { 3 };
        let mut words = words.iter();
        entry.split(' ').all(|part| match (part, words.next()) {
            ("$", word) => word.is_none(),
            (_, None) => false,
            ("*", _) => true,
            (_, Some(w)) => {
                w == part
                    || w.len() >= shortest && part.starts_with(w.as_str())
                    || part == "write" && w == "wr"
            }
        })
    };
    if let Some((_, why)) = FORBIDDEN.iter().find(|(entry, _)| is(entry)) {
        return Some(why);
    }
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    match words[..] {
        ["no", "feature", name, ..] if !BARE_FEATURES.contains(&name) => {
            Some("removes everything that was configured for the feature")
        }
        ["no", "vrf", "definition" | "context", ..] | ["no", "ip", "vrf", ..]
            if config::opens_section(&words[1..].join(" ")) =>
        {
            Some("removes the addresses of every interface in the VRF")
        }
        ["snmp-server", "user", ..] if os != OsFamily::NxOs => Some(
            "is never shown in the configuration, so PRISM could not check it. Enter it in a terminal",
        ),
        _ => None,
    }
}

/// Free text that ends up inside a command line.
pub fn clean_text(text: &str, max: usize) -> String {
    // `?` triggers inline help on the CLI, even in the middle of a line.
    let cleaned: String =
        text.chars().map(|c| if c.is_control() || c == '?' { ' ' } else { c }).collect();
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max).collect()
}

// ───────────────────────────────── planning ─────────────────────────────────

struct Builder<'a> {
    req: &'a PlanRequest<'a>,
    commands: Vec<String>,
    /// Commands PRISM cannot judge, because it does not know them.
    unknown: BTreeSet<String>,
    plan: DevicePlan,
}

impl Builder<'_> {
    fn skip(&mut self, target: impl Into<String>, reason: impl Into<String>) {
        self.plan.skipped.push(Skipped { target: target.into(), reason: reason.into() });
    }

    /// Take over what was typed, or say what is wrong with it.
    fn read(&mut self, source: &str, script: Script) -> Vec<String> {
        let place = if source.is_empty() { String::new() } else { format!("{source}: ") };
        self.plan.blockers.extend(script.problems.iter().map(|p| format!("{place}{p}")));
        self.unknown.extend(script.unknown);
        script.commands
    }

    fn enter(&mut self, name: &IfName, lines: Vec<String>) {
        if lines.is_empty() {
            return;
        }
        self.commands.push(format!("interface {}", name.for_os(self.req.os)));
        self.commands.extend(lines.into_iter().map(|l| format!(" {l}")));
        self.commands.push("exit".into());
    }
}

/// Turn an intent into a plan for one device.
pub fn plan_device(req: &PlanRequest) -> DevicePlan {
    let mut b = Builder {
        req,
        commands: Vec::new(),
        unknown: BTreeSet::new(),
        plan: DevicePlan::default(),
    };
    match req.intent {
        Intent::Park { vlan, note } => park(&mut b, *vlan, note),
        Intent::Enable => enable(&mut b),
        Intent::Configure { settings } => configure(&mut b, settings),
        Intent::Remediate { rules } => remediate(&mut b, rules),
        Intent::Custom { commands, per_port } => custom(&mut b, commands, *per_port),
        Intent::Restore { sections, .. } => restore(&mut b, sections),
        Intent::Undo { .. } => match req.undo {
            Some(commands) => b.commands = commands.to_vec(),
            None => b.plan.blockers.push("The earlier plan did not change this device".into()),
        },
    }
    finish(b)
}

/// Ports the intent applies to, after guards. Skips are recorded, not silent.
fn allowed<'a>(b: &mut Builder<'a>, parking: bool) -> Vec<&'a Target<'a>> {
    let req = b.req;
    let mut out = Vec::new();
    for t in req.all_ports.iter().filter(|t| req.selected.contains(&t.facts.name)) {
        let name = t.facts.name.short();
        if parking {
            if let Some(g) = t.guards.iter().find(|g| g.level == GuardLevel::Block) {
                b.skip(name, g.reason.clone());
                continue;
            }
            if let Some(g) = t.guards.iter().find(|g| g.level == GuardLevel::Review)
                && !req.options.include_review
            {
                b.skip(name, format!("Needs review: {}", g.reason));
                continue;
            }
        } else if !t.role.is_edge() && !req.options.include_infrastructure {
            b.skip(
                name,
                format!("Port role is {}; include infrastructure to change it", t.role.as_str()),
            );
            continue;
        }
        out.push(t);
    }
    out
}

fn park(b: &mut Builder, vlan: Option<u16>, note: &str) {
    for t in allowed(b, true) {
        if t.facts.has_config("shutdown") {
            b.skip(t.facts.name.short(), "Already shut down");
            continue;
        }
        let was = t.facts.description.as_deref().map(|d| format!(" (was {d})")).unwrap_or_default();
        let note = if note.trim().is_empty() { String::new() } else { format!(" {note}") };
        let mut lines = vec![format!(
            "description {}",
            clean_text(&format!("PARKED {}{note}{was}", b.req.today), 200)
        )];
        if let Some(v) = vlan {
            lines.push(format!("switchport access vlan {v}"));
        }
        lines.push("shutdown".into());
        b.enter(&t.facts.name, lines);
    }
}

fn enable(b: &mut Builder) {
    for t in allowed(b, false) {
        if t.facts.has_config("shutdown") {
            b.enter(&t.facts.name, vec!["no shutdown".into()]);
        } else {
            b.skip(t.facts.name.short(), "Already enabled");
        }
    }
}

fn configure(b: &mut Builder, s: &PortSettings) {
    let nx = b.req.os == OsFamily::NxOs;
    for t in allowed(b, false) {
        let mut lines = Vec::new();
        match s.description.as_deref().map(|d| clean_text(d, 200)) {
            Some(d) if d.is_empty() => lines.push("no description".into()),
            Some(d) => lines.push(format!("description {d}")),
            None => {}
        }
        match s.mode {
            Some(PortMode::Access) => lines.push("switchport mode access".into()),
            Some(PortMode::Trunk) => lines.push("switchport mode trunk".into()),
            _ => {}
        }
        if let Some(v) = s.access_vlan {
            lines.push(format!("switchport access vlan {v}"));
        }
        match s.voice_vlan {
            Some(0) => lines.push("no switchport voice vlan".into()),
            Some(v) => lines.push(format!("switchport voice vlan {v}")),
            None => {}
        }
        match s.speed.as_deref() {
            Some("auto") => lines.push("no speed".into()),
            Some(v) if v.chars().all(|c| c.is_ascii_digit()) => lines.push(format!("speed {v}")),
            Some(v) => b.plan.blockers.push(format!("{v:?} is not a valid speed")),
            None => {}
        }
        match s.duplex {
            Some(Duplex::Auto) => lines.push("no duplex".into()),
            Some(Duplex::Full) => lines.push("duplex full".into()),
            Some(Duplex::Half) => lines.push("duplex half".into()),
            None => {}
        }
        match s.poe {
            Some(true) => lines.push("no power inline".into()),
            Some(false) => lines.push("power inline never".into()),
            None => {}
        }
        match (s.portfast, nx) {
            (Some(true), false) => lines.push("spanning-tree portfast".into()),
            (Some(false), false) => lines.push("no spanning-tree portfast".into()),
            (Some(true), true) => lines.push("spanning-tree port type edge".into()),
            (Some(false), true) => lines.push("no spanning-tree port type".into()),
            _ => {}
        }
        match s.bpdu_guard {
            Some(true) => lines.push("spanning-tree bpduguard enable".into()),
            Some(false) => lines.push("no spanning-tree bpduguard".into()),
            None => {}
        }
        match s.enabled {
            Some(true) => lines.push("no shutdown".into()),
            Some(false) => lines.push("shutdown".into()),
            None => {}
        }
        b.enter(&t.facts.name, lines);
    }
}

/// Enforcement goes last: a port must know its policy and fallback before it
/// starts refusing traffic.
fn enforcement_last(line: &str) -> u8 {
    let l = line.to_ascii_lowercase();
    if l.contains("port-control auto") {
        2
    } else if l.contains("access-session closed") {
        1
    } else {
        0
    }
}

fn remediate(b: &mut Builder, wanted: &[String]) {
    let req = b.req;
    let mut needs = BTreeSet::new();
    let mut fixes = Vec::new();
    for id in wanted {
        let Some(rule) = req.engine.find(id) else {
            b.skip(id.clone(), "This rule is not enabled");
            continue;
        };
        if rule.rule.fix.is_empty() {
            b.skip(id.clone(), "This rule has no automatic fix; it needs a site decision");
            continue;
        }
        match policy::resolve(&rule.rule.fix, req.params) {
            Ok(commands) if rule.rule.scope == Scope::Port => {
                let script = script::read_for_port(&commands, req.os);
                fixes.push((rule, on_port(b.read(&rule.rule.title, script))));
            }
            Ok(commands) => fixes.push((rule, commands)),
            Err(missing) => needs.extend(missing),
        }
    }
    b.plan.needs = needs.into_iter().collect();

    // Device-wide rules, entered inside failing sections where they have them.
    let device = Subject { os: req.os, config: Some(req.config), port: None };
    for (rule, commands) in fixes.iter().filter(|(r, _)| r.rule.scope == Scope::Device) {
        let verdict = rule.explain(device);
        if verdict.outcome != Outcome::Fail {
            continue;
        }
        let mut lines = Vec::new();
        for section in &verdict.sections {
            lines.push(section.clone());
            lines.extend(commands.iter().map(|c| format!(" {c}")));
        }
        let lines = if lines.is_empty() { commands } else { &lines };
        let commands = b.read(&rule.rule.title, script::read(lines, req.os));
        b.commands.extend(commands);
    }

    let port_fixes: Vec<_> = fixes.iter().filter(|(r, _)| r.rule.scope == Scope::Port).collect();
    if port_fixes.is_empty() {
        return;
    }
    for t in allowed(b, false) {
        let subject = Subject { port: Some((t.facts, t.role)), ..device };
        let mut lines: Vec<String> = Vec::new();
        for (rule, commands) in &port_fixes {
            if rule.outcome(subject) == Outcome::Fail {
                lines.extend(commands.iter().filter(|c| !t.facts.has_config(c)).cloned());
            }
        }
        lines.sort_by_key(|l| enforcement_last(l));
        lines.dedup();
        b.enter(&t.facts.name, lines);
    }
}

/// Without the space that stands for being on a port.
fn on_port(lines: Vec<String>) -> Vec<String> {
    lines.into_iter().map(|l| l.strip_prefix(' ').map(str::to_string).unwrap_or(l)).collect()
}

fn custom(b: &mut Builder, commands: &[String], per_port: bool) {
    let read = if per_port { script::read_for_port } else { script::read };
    let script = read(commands, b.req.os);
    if script == Script::default() {
        b.plan.blockers.push("There are no commands to run".into());
        return;
    }
    let commands = b.read("", script);
    if !per_port {
        b.commands = commands;
        return;
    }
    let commands = on_port(commands);
    for t in allowed(b, false) {
        b.enter(&t.facts.name, commands.clone());
    }
}

fn restore(b: &mut Builder, sections: &[String]) {
    let Some(old) = b.req.restore else {
        b.plan.blockers.push("That configuration version no longer exists".into());
        return;
    };
    let target = if sections.is_empty() {
        old.clone()
    } else {
        b.req.config.with_sections_from(old, sections)
    };
    match b.req.config.transition(&target) {
        Ok(commands) => b.commands = commands,
        Err(refused) => {
            for r in refused {
                b.plan.blockers.push(format!("{}: {}", r.section, r.reason));
            }
        }
    }
}

fn finish(b: Builder) -> DevicePlan {
    let Builder { req, commands, unknown, mut plan } = b;
    let commands: Vec<String> = commands.iter().flat_map(|c| config::fitted(c)).collect();
    // An undo repeats lines that were reviewed as the way back, such as removing a
    // VLAN the plan itself created.
    if !matches!(req.intent, Intent::Undo { .. }) {
        for c in &commands {
            let shown = redact::line(c.trim());
            if let Some(why) = forbidden(c, req.os) {
                plan.blockers.push(format!("“{shown}” is not allowed: it {why}"));
            } else if redact::is_plain_password(c) {
                plan.blockers.push(format!(
                    "“{shown}” has a password as it was typed. A switch shows it in another form, \
                     so PRISM could not check the change. Enter that form, such as “secret 9 $9$…”"
                ));
            }
        }
    }
    for c in commands.iter().filter(|c| c.trim().len() > config::LONGEST) {
        let start: String = redact::line(c.trim()).chars().take(40).collect();
        plan.blockers.push(format!(
            "“{start}…” is longer than the {} characters that a switch takes",
            config::LONGEST
        ));
    }
    let after = req.config.apply(&commands);
    plan.diff = req.config.diff(&after);
    plan.blockers.extend(absent(req, &after));
    plan.blockers.extend(severed(req, &after));
    plan.baseline = baseline(req.config, &plan.diff);
    if !plan.diff.is_empty() {
        plan.ports = touched(req, &plan.diff).map(|t| t.facts.name.short()).collect();
        match way_back(req.config, &after) {
            Ok(rollback) => plan.rollback = rollback,
            Err(reasons) => plan.blockers.extend(reasons),
        }
        plan.commands = commands;
        plan.risk = assess(req, &plan, &after, &unknown);
        plan.effects = effects(req, &after);
    }
    let mut seen = BTreeSet::new();
    plan.blockers.retain(|b| seen.insert(b.clone()));
    plan
}

/// The ports with a section in `diff`.
fn touched<'a>(req: &PlanRequest<'a>, diff: &ConfigDiff) -> impl Iterator<Item = &'a Target<'a>> {
    let names: BTreeSet<IfName> = diff
        .sections
        .iter()
        .filter_map(|s| s.path.first())
        .filter_map(|h| h.strip_prefix("interface "))
        .filter_map(IfName::parse)
        .collect();
    req.all_ports.iter().filter(move |t| names.contains(&t.facts.name))
}

/// Commands that lead from `after` back to `before`, followed once on paper to prove it.
fn way_back(before: &Config, after: &Config) -> Result<Vec<String>, Vec<String>> {
    let commands = after.transition(before).map_err(|refused| {
        let why = |r: config::UnsafeTransition| {
            format!("No safe way back for {}: {}", r.section, r.reason)
        };
        refused.into_iter().map(why).collect::<Vec<_>>()
    })?;
    let left = after.apply(&commands).normalized().diff(&before.normalized());
    let astray: Vec<String> = left
        .sections
        .iter()
        .filter_map(|s| {
            // Clearing an interface keeps its header.
            let line = s.lines.iter().find(|l| !starts_ci(l.text.trim(), "interface "))?;
            let place = s.path.first().map_or(line.text.trim(), String::as_str);
            Some(format!(
                "No safe way back for {place}: taking the change back would not restore it"
            ))
        })
        .collect();
    if astray.is_empty() { Ok(commands) } else { Err(astray) }
}

/// Ports the commands name although the device has none of that name. It would refuse them,
/// or on a stack prepare a member that is not there.
fn absent(req: &PlanRequest, after: &Config) -> Vec<String> {
    after
        .interfaces()
        .map(|(mut name, _)| {
            name.sub = None;
            name
        })
        .filter(|n| n.kind.is_physical() && req.config.interface(n).is_none())
        .map(|n| format!("This switch has no port {}", n.short()))
        .collect()
}

/// Interfaces that carry the address PRISM connects to.
fn management(req: &PlanRequest) -> Vec<IfName> {
    req.config
        .interfaces()
        .filter(|(_, n)| {
            n.value("ip address").is_some_and(|v| v.split(['/', ' ']).next() == Some(req.address))
        })
        .map(|(name, _)| name)
        .collect()
}

// ───────────────────────────── PRISM's own access ───────────────────────────

/// Changes that take away the path PRISM uses. Nothing could undo them from here.
fn severed(req: &PlanRequest, after: &Config) -> Vec<String> {
    const FROM_THE_CONSOLE: &str = "If this went wrong, nothing could undo it from here, so make \
                                    this change from the console";
    let mut out = Vec::new();
    let path = |c: &Config, name: &IfName| -> Vec<String> {
        const DECIDES: [&str; 6] =
            ["ip address", "shutdown", "vrf ", "ip vrf ", "ip access-group", "no switchport"];
        let mut lines: Vec<String> = c
            .effective_interface(name)
            .into_iter()
            .map(|l| l.text.to_ascii_lowercase())
            .filter(|l| DECIDES.iter().any(|d| l.starts_with(d)))
            .collect();
        lines.sort();
        lines
    };
    let own = management(req);
    if let Some(lost) = own.iter().find(|m| path(req.config, m) != path(after, m)) {
        out.push(format!(
            "{} carries the address PRISM uses to reach this device. {FROM_THE_CONSOLE}",
            lost.short()
        ));
    }
    for m in own.iter().filter(|m| matches!(m.kind, IfKind::Vlan | IfKind::Loopback)) {
        let vlan = if m.kind == IfKind::Vlan { m.path.first().copied() } else { None };
        if reaches_network(req, req.config, vlan) && !reaches_network(req, after, vlan) {
            let what = vlan.map_or("any link to the network".to_string(), |v| format!("VLAN {v}"));
            out.push(format!(
                "No connected uplink would carry {what}, which PRISM needs to reach this device. \
                 {FROM_THE_CONSOLE}"
            ));
        }
    }
    if has_default_route(req.config) && !has_default_route(after) {
        out.push(format!(
            "The device would have no default route, and PRISM may depend on it. {FROM_THE_CONSOLE}"
        ));
    }
    if req.os != OsFamily::NxOs {
        let (was, will) = (logins(req.config), logins(after));
        // How a line without a setting behaves depends on the release, so it only counts
        // where the change leaves it as it is.
        let sure = |(n, now): (&u16, &Option<bool>)| {
            now.unwrap_or_else(|| was.get(n).is_some_and(Option::is_none))
        };
        if was.values().any(|w| *w != Some(false)) && !will.iter().any(sure) {
            out.push(
                "No VTY line would accept SSH any more, so neither PRISM nor anyone else could \
                 sign in"
                    .into(),
            );
        }
        let old_ssh = |c: &Config| c.section("ip ssh version 1").is_some();
        if old_ssh(after) && !old_ssh(req.config) {
            out.push("PRISM only signs in with SSH version 2, so it could not come back".into());
        }
    }
    out
}

/// For each VTY line, whether it accepts SSH. `None` leaves that to the release.
fn logins(config: &Config) -> BTreeMap<u16, Option<bool>> {
    let mut out = BTreeMap::new();
    for node in &config.nodes {
        let accepts = node.value("transport input").map(|v| {
            v.split(' ').any(|w| ["ssh", "all"].iter().any(|a| w.eq_ignore_ascii_case(a)))
        });
        for span in config::spans(&node.text).into_iter().filter(|s| s.is_vty()) {
            out.extend(span.numbers().map(|n| (n, accepts)));
        }
    }
    out
}

fn has_default_route(config: &Config) -> bool {
    let is = |n: &Node| {
        let l = &n.text;
        starts_ci(l, "ip default-gateway ")
            || starts_ci(l, "ip route ")
                && (l.contains(" 0.0.0.0 0.0.0.0 ") || l.contains(" 0.0.0.0/0 "))
    };
    config
        .nodes
        .iter()
        .any(|n| is(n) || starts_ci(&n.text, "vrf context ") && n.children.iter().any(is))
}

/// Whether a connected link towards other devices carries `vlan`, or anything at all.
fn reaches_network(req: &PlanRequest, config: &Config, vlan: Option<u16>) -> bool {
    use PortRole::*;
    req.all_ports.iter().filter(|t| t.facts.status == PortStatus::Connected).any(|t| {
        // A member of a channel has the settings of the channel, and a `shutdown` of its own.
        let own = config.effective_interface(&t.facts.name);
        let channel = t.facts.channel.as_ref().map(|c| (c, config.effective_interface(c)));
        let up = |lines: &[EffectiveLine]| !lines.iter().any(|l| l.text == "shutdown");
        if !up(&own) || !channel.as_ref().is_none_or(|(_, lines)| up(lines)) {
            return false;
        }
        match t.role {
            Routed => true,
            Uplink | Trunk | ChannelMember => {
                let (name, lines) =
                    channel.filter(|(_, l)| !l.is_empty()).unwrap_or((&t.facts.name, own));
                let same = lines == req.config.effective_interface(name);
                let now = reconfigured(&PortFacts::new(name.clone()), lines);
                vlan.is_none_or(|v| match now.mode {
                    PortMode::Access => now.access_vlan.unwrap_or(1) == v,
                    PortMode::Trunk => {
                        now.trunk_vlans.is_none_or(|l| config::parse_vlan_list(&l).contains(&v))
                    }
                    PortMode::Routed => false,
                    // Both ends agree on what it is, so it stays what it was if left alone.
                    _ => same,
                })
            }
            _ => false,
        }
    })
}

// ─────────────────────────────────── risk ───────────────────────────────────

fn assess(
    req: &PlanRequest,
    plan: &DevicePlan,
    after: &Config,
    unknown: &BTreeSet<String>,
) -> Risk {
    let mut reasons = Vec::new();
    let mut add = |points: u32, text: String| reasons.push(RiskReason { points, text });

    let touched: Vec<&Target> = touched(req, &plan.diff).collect();
    let lines = |op: DiffOp| {
        plan.diff
            .sections
            .iter()
            .flat_map(|s| &s.lines)
            .filter(move |l| l.op == op)
            .map(|l| l.text.trim())
    };

    if let Some(m) = management(req).iter().find(|m| touched.iter().any(|t| t.facts.name == **m)) {
        add(50, format!("{} carries the address PRISM uses to reach this device", m.short()));
    }
    // What each change is about: the section it is in, or the line itself.
    let subjects: Vec<&str> = plan
        .diff
        .sections
        .iter()
        .flat_map(|s| match s.path.first() {
            Some(header) => vec![header.as_str()],
            None => s.lines.iter().map(|l| l.text.trim()).collect(),
        })
        .collect();
    let about =
        |prefixes: &[&str]| subjects.iter().any(|s| prefixes.iter().any(|p| starts_ci(s, p)));
    let filters = login_filters(req.config).chain(login_filters(after)).any(|acl| {
        subjects.iter().any(|s| {
            let words: Vec<&str> = s.split_whitespace().collect();
            matches!(words[..], ["ip", "access-list", _, name, ..] | ["access-list", name, ..]
                if name.eq_ignore_ascii_case(acl))
        })
    });
    if filters
        || about(&[
            "line ",
            "aaa ",
            "username ",
            "tacacs",
            "radius",
            "ip ssh ",
            "enable ",
            "login ",
        ])
    {
        add(20, "Changes how administrators sign in".into());
    }
    if about(&["ip route ", "ip default-gateway ", "router ", "ip routing"]) {
        add(20, "Changes where the device sends traffic".into());
    }
    let vlan = |s: &&str| {
        config::strip_words(s, "vlan").is_some_and(|v| v.starts_with(|c: char| c.is_ascii_digit()))
    };
    let alone = ["vtp mode transparent", "vtp mode off"].iter().any(|l| req.config.has_global(l));
    if req.os != OsFamily::NxOs && !alone && subjects.iter().any(vlan) {
        add(20, "VTP is on, so other switches may take over the change to the VLANs".into());
    }

    let mut live = 0u32;
    let mut powered = 0u32;
    for t in touched {
        let name = t.facts.name.short();
        if t.role.is_infrastructure() && t.role != PortRole::AccessPoint {
            let to =
                t.facts.neighbors.first().map(|n| format!(" to {}", n.name)).unwrap_or_default();
            add(35, format!("{name} is infrastructure: {}{to}", t.role.as_str()));
        } else if t.role == PortRole::AccessPoint {
            add(15, format!("{name} feeds an access point"));
        }
        if t.facts.status == PortStatus::Connected {
            live += 1;
        }
        if t.facts.poe.as_ref().is_some_and(|p| p.state == PoeState::Delivering) {
            powered += 1;
        }
        // The classic outage: forgetting `add` replaces the whole list.
        let vlans = |c: &Config| {
            c.interface(&t.facts.name)
                .and_then(|n| n.value("switchport trunk allowed vlan"))
                .map(config::parse_vlan_list)
        };
        let (old, new) = (vlans(req.config), vlans(after));
        let lost: BTreeSet<u16> = match (&old, &new) {
            (Some(o), Some(n)) => o.difference(n).copied().collect(),
            _ => BTreeSet::new(),
        };
        if !lost.is_empty() {
            add(30, format!("{name} stops carrying VLANs {}", config::format_vlan_list(&lost)));
        } else if t.facts.mode == PortMode::Trunk && old.is_none() && new.is_some() {
            add(30, format!("{name} stops carrying every VLAN that is not listed"));
        }
    }
    let shuts = lines(DiffOp::Add).filter(|l| *l == "shutdown").count() as u32;
    let enforces = lines(DiffOp::Add).any(|l| enforcement_last(l) > 0);
    if live > 0 && shuts > 0 {
        add((10 + live * 5).min(40), format!("Disconnects up to {live} live port(s)"));
    } else if live > 0 && enforces {
        add(
            (15 + live).min(35),
            format!(
                "{live} live port(s) start enforcing authentication; unknown endpoints lose access"
            ),
        );
    } else if live > 0 {
        add((2 + live / 4).min(12), format!("Touches {live} live port(s)"));
    }
    if powered > 0 && shuts > 0 {
        add(10, format!("Cuts power to {powered} device(s)"));
    }
    if plan.diff.sections.iter().any(|s| s.path.is_empty()) {
        add(8, "Changes device-wide configuration".into());
    }
    if matches!(req.intent, Intent::Custom { .. }) {
        add(10, "Commands were written by hand".into());
    }
    if !unknown.is_empty() {
        let mut shown: Vec<String> = unknown.iter().take(3).map(|c| format!("“{c}”")).collect();
        if unknown.len() > shown.len() {
            shown.push(format!("{} more", unknown.len() - shown.len()));
        }
        add(15, format!("PRISM does not know {}, so check what that does", shown.join(", ")));
    }
    Risk::from_reasons(reasons)
}

/// Access lists that decide who may open a session.
fn login_filters(config: &Config) -> impl Iterator<Item = &str> {
    config
        .nodes
        .iter()
        .filter(|n| starts_ci(&n.text, "line "))
        .filter_map(|n| n.value("access-class")?.split(' ').next())
}

/// Compare policy verdicts before and after, for every rule and port.
fn effects(req: &PlanRequest, after: &Config) -> Vec<PolicyEffect> {
    let mut out = Vec::new();
    let touched_ports: Vec<(&Target, PortFacts, PortRole)> = req
        .all_ports
        .iter()
        .filter_map(|t| {
            let new = after.effective_interface(&t.facts.name);
            if new == t.facts.config {
                return None;
            }
            // A port can be meant for something else afterwards, and then other rules apply.
            let facts = reconfigured(t.facts, new);
            let role = classify(&facts).0;
            Some((t, facts, role))
        })
        .collect();

    for rule in &req.engine.rules {
        let (mut fixed, mut broken) = (0, 0);
        let mut tally = |was: Outcome, now: Outcome| match (was, now) {
            (Outcome::Fail, Outcome::Pass | Outcome::NotApplicable) => fixed += 1,
            (Outcome::Pass | Outcome::NotApplicable, Outcome::Fail) => broken += 1,
            _ => {}
        };
        let before = Subject { os: req.os, config: Some(req.config), port: None };
        let next = Subject { config: Some(after), ..before };
        if rule.rule.scope == Scope::Device {
            tally(rule.outcome(before), rule.outcome(next));
        } else {
            for (t, facts, role) in &touched_ports {
                tally(
                    rule.outcome(Subject { port: Some((t.facts, t.role)), ..before }),
                    rule.outcome(Subject { port: Some((facts, *role)), ..next }),
                );
            }
        }
        if fixed + broken > 0 {
            out.push(PolicyEffect {
                rule: rule.rule.id.clone(),
                title: rule.rule.title.clone(),
                fixed,
                broken,
            });
        }
    }
    out
}

// ─────────────────────────── before and after a run ─────────────────────────

/// Fingerprint of the parts of `config` that `diff` touches. If this has moved
/// since the plan was approved, someone else changed the device.
pub fn baseline(config: &Config, diff: &ConfigDiff) -> String {
    let config = config.normalized();
    let mut hash = Sha256::new();
    let mut headers: BTreeSet<&str> = BTreeSet::new();
    for s in &diff.sections {
        match s.path.first() {
            Some(header) => drop(headers.insert(header)),
            // A section that is not there yet must still not be there.
            None => headers.extend(s.lines.iter().map(|l| l.text.as_str())),
        }
    }
    for h in headers.into_iter().filter(|h| !h.starts_with(' ') && config::opens_section(h)) {
        hash.update(h.to_ascii_lowercase());
        hash.update([0]);
        hash.update(config.slice(&[h.to_string()]).render());
        hash.update([0]);
    }
    if diff.sections.iter().any(|s| s.path.is_empty()) {
        hash.update(config.globals().render());
    }
    hex::encode(hash.finalize())
}

/// Check a device's own configuration against what the plan promised. Returns the
/// lines that are missing or still there; empty means verified.
pub fn verify(diff: &ConfigDiff, observed: &Config) -> Vec<String> {
    let observed = observed.normalized();
    // A device may show one section as several, such as `line vty 0 15`.
    let observed = observed.focused(diff.sections.iter().flat_map(|s| match s.path.first() {
        Some(header) => vec![header],
        None => s.lines.iter().map(|l| &l.text).collect(),
    }));
    let mut out = Vec::new();
    for section in &diff.sections {
        let place: String = section.path.iter().map(|h| format!("{h}: ")).collect();
        let base: Vec<Option<&Node>> = match section.path.split_first() {
            None => Vec::new(),
            Some((first, inner)) => {
                let found = observed.addressed(first).into_iter();
                found
                    .map(|n| inner.iter().try_fold(n?, |n, h| config::lookup(&n.children, h)))
                    .collect()
            }
        };
        // A new sub-tree is indented one space per level. This holds what the device has at
        // each level, once for every section addressed. `None` is something it does not have.
        let mut levels = vec![base];
        for l in &section.lines {
            let text = l.text.trim();
            let depth = l.text.len() - l.text.trim_start().len();
            levels.truncate(depth + 1);
            let found: Vec<Option<&Node>> = if depth == 0 && section.path.is_empty() {
                observed.addressed(text)
            } else {
                let above = levels.last().into_iter().flatten();
                above.map(|n| config::lookup(&(*n)?.children, text)).collect()
            };
            let problem = match l.op {
                DiffOp::Add if found.iter().any(Option::is_none) => {
                    let hidden = config::restates_default(text, observed.os)
                        || depth == 0
                            && section.path.is_empty()
                            && config::is_spread(&observed.nodes, text);
                    (!hidden).then_some("is not in the running configuration")
                }
                // A cleared interface keeps its header, so only its lines have to go.
                DiffOp::Remove if found.iter().any(Option::is_some) => (!text
                    .starts_with("interface "))
                .then_some("is still in the running configuration"),
                _ => None,
            };
            if let Some(problem) = problem {
                out.push(format!("{place}“{text}” {problem}"));
            }
            levels.push(found);
        }
    }
    out
}

/// Split devices into a canary, a first tenth and the rest, so a bad change is
/// caught on one switch and not on all of them. Lowest risk goes first.
pub fn waves(devices: &[(i64, u32)]) -> Vec<Vec<i64>> {
    let mut order = devices.to_vec();
    order.sort_by_key(|(id, risk)| (*risk, *id));
    let ids: Vec<i64> = order.into_iter().map(|(id, _)| id).collect();
    let n = ids.len();
    if n <= 1 {
        return if n == 0 { vec![] } else { vec![ids] };
    }
    let second = 1 + (n / 10).max(1).min(n - 1);
    let mut out = vec![ids[..1].to_vec(), ids[1..second].to_vec()];
    if second < n {
        out.push(ids[second..].to_vec());
    }
    out
}

/// Pack-level verdict for a port, used by previews.
pub fn pack_state(engine: &Engine, pack: &str, subject: Subject) -> Compliance {
    Compliance::of(
        engine.rules.iter().filter(|r| engine.packs[r.pack].id == pack).map(|r| r.outcome(subject)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::{self, GuardContext, GuardPolicy, Observed};
    use crate::time::Moment;
    use proptest::prelude::*;
    use std::sync::LazyLock;

    const CONFIG: &str = "\
hostname HQ-ASW01
line con 0
 stopbits 1
line vty 0 4
 transport input telnet ssh
line vty 5 15
 transport input ssh
interface GigabitEthernet1/0/1
 description OLD PRINTER
 switchport access vlan 20
 switchport mode access
interface GigabitEthernet1/0/2
 description LOBBY
 switchport access vlan 20
 switchport mode access
interface GigabitEthernet1/0/3
 switchport mode access
 shutdown
interface TenGigabitEthernet1/1/1
 switchport trunk allowed vlan 10,20,30
 switchport mode trunk
interface Vlan10
 ip address 10.10.0.11 255.255.255.0
";

    struct Fixture {
        config: Config,
        ports: Vec<(PortFacts, PortRole, Vec<Guard>)>,
        engine: Engine,
    }

    fn fixture() -> Fixture {
        fixture_of(Config::parse(CONFIG, OsFamily::IosXe))
    }

    fn fixture_of(config: Config) -> Fixture {
        let coverage: Coverage =
            Probe::ALL.into_iter().map(|p| (p, ProbeState::Observed)).collect();
        let (now, policy, seen) = (Moment::now(), GuardPolicy::default(), Observed::default());
        let ports = config
            .interfaces()
            .map(|(name, node)| {
                let mut p =
                    reconfigured(&PortFacts::new(name.clone()), config.effective_lines(node));
                if p.status != PortStatus::AdminDown {
                    p.status = match name.short().as_str() {
                        "Gi1/0/2" | "Te1/1/1" => PortStatus::Connected,
                        _ => PortStatus::NotConnected,
                    };
                }
                (p.last_input, p.last_output) = (Some(Age::Never), Some(Age::Never));
                let role = analysis::classify(&p).0;
                let idle = analysis::idle(&p, Some(400 * 86_400), &seen, now);
                let cx = GuardContext {
                    policy: &policy,
                    coverage: &coverage,
                    collected_at: now,
                    now,
                    exception: None,
                };
                let guards = analysis::guards(&p, role, &idle, &seen, cx);
                (p, role, guards)
            })
            .collect();
        Fixture { config, ports, engine: Engine::compile(policy::builtin_packs()).unwrap() }
    }

    fn run(
        f: &Fixture,
        intent: Intent,
        ports: &[&str],
        options: PlanOptions,
        params: &Params,
    ) -> DevicePlan {
        run_undo(f, intent, ports, options, params, None)
    }

    fn run_undo(
        f: &Fixture,
        intent: Intent,
        ports: &[&str],
        options: PlanOptions,
        params: &Params,
        undo: Option<&[String]>,
    ) -> DevicePlan {
        let targets: Vec<Target> = f
            .ports
            .iter()
            .map(|(facts, role, guards)| Target { facts, role: *role, guards })
            .collect();
        let selected = ports.iter().map(|p| IfName::parse(p).unwrap()).collect();
        plan_device(&PlanRequest {
            intent: &intent,
            options,
            os: OsFamily::IosXe,
            address: "10.10.0.11",
            config: &f.config,
            all_ports: &targets,
            selected: &selected,
            engine: &f.engine,
            params,
            restore: None,
            undo,
            today: "2026-12-22",
        })
    }

    #[test]
    fn parking_is_reversible_and_leaves_live_ports_alone() {
        let f = fixture();
        let intent = Intent::Park { vlan: Some(999), note: "CHG123".into() };
        let p = run(
            &f,
            intent,
            &["Gi1/0/1", "Gi1/0/2", "Gi1/0/3", "Te1/1/1"],
            PlanOptions::default(),
            &Params::new(),
        );
        assert_eq!(p.ports, ["Gi1/0/1"]);
        assert_eq!(p.skipped.len(), 3, "{:?}", p.skipped);
        assert!(
            p.commands
                .contains(&" description PARKED 2026-12-22 CHG123 (was OLD PRINTER)".to_string())
        );
        assert_eq!(p.commands[p.commands.len() - 2], " shutdown");
        let after = f.config.apply(&p.commands);
        assert!(verify(&p.diff, &after).is_empty());
        assert!(!verify(&p.diff, &f.config).is_empty(), "an unchanged device is not verified");
        assert!(after.apply(&p.rollback).normalized().diff(&f.config.normalized()).is_empty());
        assert_eq!(p.risk.level, RiskLevel::Low, "{:?}", p.risk);
        assert!(p.blockers.is_empty());
    }

    #[test]
    fn what_needs_a_look_is_only_parked_once_someone_had_one() {
        let text = CONFIG.replace("OLD PRINTER", "CAMERA 4");
        let f = fixture_of(Config::parse(&text, OsFamily::IosXe));
        let park = |include_review: bool| {
            let options = PlanOptions { include_review, ..PlanOptions::default() };
            let intent = Intent::Park { vlan: None, note: String::new() };
            run(&f, intent, &["Gi1/0/1", "Gi1/0/2"], options, &Params::new())
        };
        let skipped = |p: &DevicePlan| -> Vec<(String, String)> {
            p.skipped.iter().map(|s| (s.target.clone(), s.reason.clone())).collect()
        };
        let live = ("Gi1/0/2".to_string(), "The port has a link right now".to_string());
        let p = park(false);
        assert!(p.commands.is_empty(), "{:?}", p.commands);
        let camera = "Needs review: Description mentions “camera”".to_string();
        assert_eq!(skipped(&p), [("Gi1/0/1".to_string(), camera), live.clone()]);
        let p = park(true);
        assert_eq!(p.ports, ["Gi1/0/1"]);
        assert_eq!(skipped(&p), [live], "no option takes a port in use out of service");
    }

    #[test]
    fn what_cannot_be_taken_back_is_not_done() {
        let extra = "banner motd ^C\nKeep out.\nReally.\n^C\nip access-list extended E\n \
                     10 permit ip any any\nusername ann secret 9 $9$x\n";
        let f = fixture_of(Config::parse(&format!("{CONFIG}{extra}"), OsFamily::IosXe));
        for (text, why) in [
            // PRISM could not type several lines again.
            ("no banner motd", "A banner with several lines has to be entered by a person."),
            ("ip access-list extended E\n 5 deny ip host 10.1.1.1 any", "Line order changes"),
            // Entering the old line again would leave the view.
            ("username ann view V", "taking the change back would not restore it"),
        ] {
            let p = typed(&f, text);
            assert_eq!(p.blockers.len(), 1, "{text}: {:?}", p.blockers);
            assert!(p.blockers[0].starts_with("No safe way back for "), "{:?}", p.blockers);
            assert!(p.blockers[0].contains(why), "{text}: {:?}", p.blockers);
            assert!(p.rollback.is_empty(), "{:?}", p.rollback);
        }
    }

    #[test]
    fn an_undo_costs_what_the_change_gained_and_no_more() {
        // Nobody has ever configured this port. Parking gives it a VLAN, and when that is
        // taken back it must not count as a port at somebody's desk.
        let text = format!("{CONFIG}interface GigabitEthernet1/0/4\ninterface Vlan30\n");
        let f = fixture_of(Config::parse(&text, OsFamily::IosXe));
        let intent = Intent::Park { vlan: Some(999), note: String::new() };
        let ports = ["Gi1/0/1", "Gi1/0/4"];
        let there = run(&f, intent, &ports, PlanOptions::default(), &Params::new());
        assert_eq!(there.ports, ports);
        assert!(there.effects.iter().any(|e| e.fixed > 0), "{:?}", there.effects);

        let parked = fixture_of(f.config.apply(&there.commands));
        let undo = Intent::Undo { plan: 1 };
        let options = PlanOptions::default();
        let back = run_undo(&parked, undo, &[], options, &Params::new(), Some(&there.rollback));
        let sum = |p: &DevicePlan, turned: bool| -> Vec<(String, u32, u32)> {
            let one = |e: &PolicyEffect| {
                let (fixed, broken) =
                    if turned { (e.broken, e.fixed) } else { (e.fixed, e.broken) };
                (e.rule.clone(), fixed, broken)
            };
            p.effects.iter().map(one).collect()
        };
        assert_eq!(sum(&there, false), sum(&back, true));
    }

    #[test]
    fn remediation_orders_enforcement_last_and_asks_for_missing_values() {
        let f = fixture();
        let rules: Vec<String> = f
            .engine
            .rules
            .iter()
            .filter(|r| f.engine.packs[r.pack].id == policy::IDENTITY_PACK)
            .map(|r| r.rule.id.clone())
            .collect();
        let intent = Intent::Remediate { rules };
        let p = run(&f, intent.clone(), &["Gi1/0/2"], PlanOptions::default(), &Params::new());
        assert_eq!(p.needs, ["identity_policy"]);

        let params = Params::from([("identity_policy".into(), "ISE-PMAP".into())]);
        let p = run(&f, intent, &["Gi1/0/2"], PlanOptions::default(), &params);
        assert_eq!(p.commands[p.commands.len() - 2], " access-session port-control auto");
        assert!(
            p.risk.reasons.iter().any(|r| r.text.contains("enforcing authentication")),
            "{:?}",
            p.risk
        );
        assert_eq!(p.effects.iter().map(|e| e.fixed).sum::<u32>(), 9, "{:?}", p.effects);
    }

    #[test]
    fn section_fixes_only_touch_failing_sections() {
        let f = fixture();
        let intent = Intent::Remediate { rules: vec!["vty-no-telnet".into()] };
        let p = run(&f, intent, &[], PlanOptions::default(), &Params::new());
        assert_eq!(p.commands, ["line vty 0 4", " transport input ssh", "exit"]);
        assert!(p.risk.reasons.iter().any(|r| r.text.contains("sign in")));
    }

    #[test]
    fn replacing_a_trunk_list_is_called_out() {
        let f = fixture();
        let options = PlanOptions { include_infrastructure: true, ..Default::default() };
        let intent = Intent::Custom {
            commands: vec!["switchport trunk allowed vlan 40".into()],
            per_port: true,
        };
        let p = run(&f, intent.clone(), &["Te1/1/1"], options, &Params::new());
        assert!(p.risk.level >= RiskLevel::High, "{:?}", p.risk);
        assert!(p.risk.reasons.iter().any(|r| r.text.contains("VLANs 10,20,30")), "{:?}", p.risk);
        let p = run(&f, intent, &["Te1/1/1"], PlanOptions::default(), &Params::new());
        assert!(p.commands.is_empty() && p.skipped.len() == 1);
    }

    #[test]
    fn touching_the_management_interface_is_high_risk() {
        let f = fixture();
        let intent = Intent::Custom {
            commands: vec!["interface Vlan10".into(), " shutdown".into()],
            per_port: false,
        };
        let p = run(&f, intent, &[], PlanOptions::default(), &Params::new());
        assert!(p.risk.reasons[0].text.contains("uses to reach this device"), "{:?}", p.risk);
        assert!(p.risk.level >= RiskLevel::High);
        assert!(p.blockers.iter().any(|b| b.contains("from the console")), "{:?}", p.blockers);

        // Its description is harmless.
        let intent = Intent::Custom {
            commands: vec!["interface Vlan10".into(), " description MGMT".into()],
            per_port: false,
        };
        let p = run(&f, intent, &[], PlanOptions::default(), &Params::new());
        assert!(p.blockers.is_empty(), "{:?}", p.blockers);
        assert!(p.risk.reasons[0].text.contains("uses to reach this device"));
    }

    fn typed(f: &Fixture, text: &str) -> DevicePlan {
        let commands = text.lines().map(str::to_string).collect();
        let intent = Intent::Custom { commands, per_port: false };
        run(f, intent, &[], PlanOptions::default(), &Params::new())
    }

    #[test]
    fn typed_text_is_planned_the_way_the_device_takes_it() {
        let f = fixture();
        // Short forms used to be planned as unknown lines, with a way back that left the
        // port shut.
        let p = typed(&f, "int gi1/0/1\nshut");
        assert_eq!(p.commands, ["interface GigabitEthernet1/0/1", " shutdown", "exit"]);
        assert_eq!(p.rollback, ["interface GigabitEthernet1/0/1", " no shutdown", "exit"]);
        assert_eq!(p.ports, ["Gi1/0/1"]);
        assert!(p.blockers.is_empty(), "{:?}", p.blockers);

        // A range is every port in it, not a section with that name.
        let p = typed(&f, "interface range Gi1/0/1 - 2, Te1/1/1\n description TEST");
        assert_eq!(p.ports, ["Gi1/0/1", "Gi1/0/2", "Te1/1/1"]);
        assert!(p.risk.reasons.iter().any(|r| r.text.contains("Te1/1/1 is infrastructure")));

        // A line that is not indented any more has left the section.
        let p = typed(&f, "line vty 0 4\n exec-timeout 5 0\nntp server 10.0.0.50");
        assert_eq!(p.commands[2..], ["exit", "ntp server 10.0.0.50"]);
        assert!(p.rollback.contains(&"no ntp server 10.0.0.50".to_string()));

        // `line vty 0 15` is `line vty 0 4` and `line vty 5 15` on this device.
        let p = typed(&f, "line vty 0 15\n exec-timeout 5 0");
        assert_eq!(p.diff.sections.len(), 2, "{:?}", p.diff);
        assert!(!p.rollback.iter().any(|c| c.starts_with("no ")), "{:?}", p.rollback);
        assert!(p.blockers.is_empty(), "{:?}", p.blockers);

        let p = typed(&f, "interface Gi1/0/1\n sp 100");
        assert!(p.blockers[0].contains("Write it out"), "{:?}", p.blockers);
        let p = typed(&f, "frobnicate all");
        assert!(p.risk.reasons.iter().any(|r| r.text.contains("does not know “frobnicate all”")));
        assert_eq!(typed(&f, "conf t\n!\nend\nwr").blockers, ["There are no commands to run"]);
    }

    #[test]
    fn a_plan_never_takes_away_the_way_in() {
        let text = format!("{CONFIG}ip default-gateway 10.10.0.1\nip ssh version 2\n");
        let f = fixture_of(Config::parse(&text, OsFamily::IosXe));
        for (text, part) in [
            ("line vty 0 15\n transport input none", "No VTY line would accept SSH"),
            ("li vty 0 15\ntransport input telnet", "No VTY line"),
            ("line vty 0 4\n tr in none\nline vty 5 15\n transport input telnet", "No VTY line"),
            ("line vty 0 15\n no transport input", "No VTY line"),
            ("ip ssh version 1", "SSH version 2"),
            ("no ip default-gateway 10.10.0.1", "no default route"),
            ("interface Te1/1/1\n shutdown", "carry VLAN 10"),
            ("interface Te1/1/1\n switchport trunk allowed vlan 20,30", "carry VLAN 10"),
            ("interface Te1/1/1\n switchport trunk allowed vlan remove 10", "carry VLAN 10"),
            ("interface Te1/1/1\n switchport mode access", "carry VLAN 10"),
            ("default interface Te1/1/1", "carry VLAN 10"),
            ("interface Vlan10\n ip address 10.10.0.12 255.255.255.0", "carries the address"),
            ("no interface Vlan10", "carries the address"),
        ] {
            let p = typed(&f, text);
            assert_eq!(p.blockers.len(), 1, "{text}: {:?}", p.blockers);
            assert!(p.blockers[0].contains(part), "{text}: {:?}", p.blockers);
        }
        for fine in [
            "line vty 0 4\n transport input telnet",
            "line vty 0 15\n transport input ssh telnet",
            "line con 0\n transport input none",
            "no ip default-gateway 10.10.0.1\nip default-gateway 10.10.0.2",
            "interface Te1/1/1\n switchport trunk allowed vlan 10",
            "interface Te1/1/1\n switchport trunk allowed vlan remove 20",
            "interface Te1/1/1\n no switchport trunk allowed vlan",
            "interface Gi1/0/2\n shutdown",
        ] {
            let p = typed(&f, fine);
            assert!(p.blockers.is_empty() && !p.is_noop(), "{fine}: {:?}", p.blockers);
        }
    }

    #[test]
    fn a_change_to_who_may_sign_in_is_called_out() {
        let extra = "ip access-list standard MGMT\n 10 permit 10.0.0.0 0.255.255.255\n";
        let text = CONFIG.replace(" stopbits 1\n", " access-class MGMT in\n") + extra;
        let f = fixture_of(Config::parse(&text, OsFamily::IosXe));
        let says = |text: &str| {
            let p = typed(&f, text);
            p.risk.reasons.iter().any(|r| r.text.contains("sign in"))
        };
        for text in [
            "line con 0\n exec-timeout 1 0",
            "ip access-list standard MGMT\n 20 permit 172.16.0.0 0.15.255.255",
            "login block-for 60 attempts 3 within 30",
            "username x secret y",
        ] {
            assert!(says(text), "{text}");
        }
        assert!(!says("ip access-list standard OTHER\n 10 permit any"));
        assert!(!says("ntp server 10.0.0.1"));
    }

    #[test]
    fn a_port_the_switch_does_not_have_is_not_invented() {
        let f = fixture();
        let p = typed(&f, "interface range Gi1/0/1 - 2, Gi2/0/1\n description X");
        assert_eq!(p.blockers, ["This switch has no port Gi2/0/1"]);
        let p =
            typed(&f, "interface Loopback7\n description X\ninterface Te1/1/1.30\n description Y");
        assert!(p.blockers.is_empty(), "{:?}", p.blockers);
    }

    #[test]
    fn a_section_that_appeared_meanwhile_counts_as_drift() {
        let f = fixture();
        let p = typed(&f, "vlan 30,40\n name NEW");
        assert!(p.rollback.iter().any(|c| c.starts_with("no vlan")), "{:?}", p.rollback);
        assert_eq!(baseline(&f.config, &p.diff), p.baseline);
        // The way back would delete the VLAN someone else has made.
        let theirs = f.config.apply(&["vlan 40", " name THEIRS"]);
        assert_ne!(baseline(&theirs, &p.diff), p.baseline);
        let other = f.config.apply(&["vlan 50", " name THEIRS"]);
        assert_eq!(baseline(&other, &p.diff), p.baseline);
    }

    #[test]
    fn sections_are_verified_however_the_device_shows_them() {
        let f = fixture();
        let shown = |t: &str| Config::parse(t, OsFamily::IosXe);
        let p = typed(&f, "vlan 30-32\n name X");
        for text in [
            "vlan 30-32\n name X\n",
            "vlan 30,31,32\n name X\n",
            "vlan 30\n name X\nvlan 31\n name X\nvlan 32\n name X\n",
        ] {
            assert_eq!(verify(&p.diff, &shown(text)), [""; 0], "{text}");
        }
        for text in ["vlan 30-31\n name X\n", "vlan 30-32\n", "vlan 30\nvlan 31-32\n name X\n"] {
            assert!(!verify(&p.diff, &shown(text)).is_empty(), "{text}");
        }

        let p = typed(&f, "line vty 0 15\n exec-timeout 5 0\n transport input ssh");
        let whole = "line vty 0 15\n exec-timeout 5 0\n transport input ssh\n";
        assert_eq!(verify(&p.diff, &shown(whole)), [""; 0]);
        let half = "line vty 0 4\n exec-timeout 5 0\n transport input ssh\nline vty 5 15\n transport input ssh\n";
        assert_eq!(verify(&p.diff, &shown(half)).len(), 1);
    }

    #[test]
    fn fixes_that_ship_with_prism_are_written_in_full() {
        for rule in policy::builtin_packs().iter().flat_map(|p| &p.rules) {
            let os = rule.os.first().copied().unwrap_or(OsFamily::IosXe);
            // Fixes for sections are read inside one. Every such rule is about `line`.
            let line = matches!(rule.check, policy::Check::Sections { .. });
            let (lines, script) = match rule.scope {
                Scope::Port => (rule.fix.clone(), script::read_for_port(&rule.fix, os)),
                Scope::Device if line => {
                    let inside = rule.fix.iter().map(|c| format!(" {c}"));
                    let lines: Vec<String> =
                        std::iter::once("line vty 0 4".to_string()).chain(inside).collect();
                    let script = script::read(&lines, os);
                    (lines, script)
                }
                Scope::Device => (rule.fix.clone(), script::read(&rule.fix, os)),
            };
            if rule.fix.is_empty() {
                continue;
            }
            assert_eq!(script.problems, [""; 0], "{}", rule.id);
            assert!(script.unknown.is_empty(), "{}: {:?}", rule.id, script.unknown);
            let words = |l: &[String]| -> Vec<String> {
                l.iter().map(|c| c.trim().to_string()).filter(|c| c != "exit").collect()
            };
            assert_eq!(words(&script.commands), words(&lines), "{}", rule.id);
        }
    }

    /// Sections and settings in the ways people lay them out.
    fn any_text() -> impl Strategy<Value = String> {
        const PORT: &[&str] = &[
            "shut",
            "no shut",
            "description A B",
            "switchport mode trunk",
            "sw acc vl 30",
            "switchport trunk allowed vlan add 40",
            "switchport trunk allowed vlan 10,20",
            "no switchport trunk allowed vlan",
            "spanning-tree portfast",
            "storm-control broadcast level 1.00",
        ];
        const LINE: &[&str] =
            &["transport input ssh", "exec-timeout 5 0", "no exec-timeout", "logging synchronous"];
        const VLAN: &[&str] = &["name X", "name Y", "no name", "remote-span"];
        const SECTIONS: &[(&str, &[&str])] = &[
            ("int gi1/0/1", PORT),
            ("interface range gi1/0/1 - 3", PORT),
            ("interface Te1/1/1", PORT),
            ("interface Loopback3", &["description L", "ip address 10.3.3.3 255.255.255.255"]),
            ("line vty 0 15", LINE),
            ("line vty 3", LINE),
            ("line vty 2 7", LINE),
            ("line con 0", LINE),
            ("vlan 30-32,40", VLAN),
            ("vlan 31", VLAN),
            ("ip access-list standard A", &["10 permit 10.0.0.0", "20 deny any"]),
            ("snmp-server community x RO", &[]),
            ("ntp server 10.0.0.1", &[]),
            ("no ip http server", &[]),
            ("ip default-gateway 10.10.0.1", &[]),
            ("hostname NEW", &[]),
            ("no hostname", &[]),
            ("banner login ~Hello~", &[]),
            ("default int gi1/0/2", &[]),
        ];
        let block = prop::sample::select(SECTIONS).prop_flat_map(|(header, inside)| {
            let lines = if inside.is_empty() {
                Just(Vec::new()).boxed()
            } else {
                prop::collection::vec(prop::sample::select(inside), 0..4).boxed()
            };
            (Just(header), lines, 0usize..3, prop::sample::select(vec!["", "!\n", "exit\n"]))
        });
        let block = block.prop_map(|(header, lines, indent, end)| {
            let end = if lines.is_empty() { "" } else { end };
            let lines: String =
                lines.iter().map(|l| format!("{}{l}\n", " ".repeat(indent))).collect();
            format!("{header}\n{lines}{end}")
        });
        prop::collection::vec(block, 1..6).prop_map(|b| b.concat())
    }

    static FIXTURE: LazyLock<Fixture> = LazyLock::new(fixture);

    proptest! {
        #[test]
        fn what_is_not_blocked_can_be_verified_and_taken_back(text in any_text()) {
            let p = typed(&FIXTURE, &text);
            prop_assume!(p.blockers.is_empty(), "{:?}", p.blockers);
            let start = &FIXTURE.config;
            // The device takes the lines one at a time and shows what it has.
            let shown = |c: &Config| Config::parse(&c.render(), c.os);
            let after = shown(&start.apply(&p.commands));
            prop_assert_eq!(verify(&p.diff, &after), Vec::<String>::new(), "{:#?}", p);
            let back = shown(&after.apply(&p.rollback));
            let left = back.normalized().diff(&start.normalized());
            let lines = left.sections.iter().flat_map(|s| &s.lines);
            let odd: Vec<_> = lines.filter(|l| !l.text.starts_with("interface ")).collect();
            prop_assert!(odd.is_empty(), "{odd:#?}\n{p:#?}");
            prop_assert!(p.is_noop() || p.baseline != baseline(&after, &p.diff), "{p:#?}");
        }
    }

    #[test]
    fn an_undo_returns_exactly_to_the_start_even_with_lines_nobody_may_type() {
        let mut f = fixture();
        let commands = vec![
            "vlan 99".into(),
            " name LAB".into(),
            "exit".into(),
            "interface Gi1/0/1".into(),
            " switchport access vlan 99".into(),
        ];
        let first = run(
            &f,
            Intent::Custom { commands, per_port: false },
            &[],
            PlanOptions::default(),
            &Params::new(),
        );
        assert!(
            first.blockers.is_empty() && first.rollback.contains(&"no vlan 99".to_string()),
            "{first:#?}"
        );
        let start = f.config.clone();
        f.config = f.config.apply(&first.commands);
        let none = PlanOptions::default();
        let back = run_undo(
            &f,
            Intent::Undo { plan: 1 },
            &[],
            none,
            &Params::new(),
            Some(&first.rollback),
        );
        assert!(back.blockers.is_empty(), "{:?}", back.blockers);
        assert!(f.config.apply(&back.commands).normalized().diff(&start.normalized()).is_empty());
        let nothing = run(&f, Intent::Undo { plan: 1 }, &[], none, &Params::new());
        assert!(!nothing.blockers.is_empty(), "there is nothing to undo without the earlier plan");
    }

    #[test]
    fn verification_follows_sections_to_any_depth() {
        let parse = |t: &str| Config::parse(t, OsFamily::IosXe);
        let start = "router bgp 65000\n address-family ipv4\n  network 10.0.0.0\n";
        for wanted in [
            "router bgp 65000\n address-family ipv4\n  network 10.0.0.0\n  network 10.1.0.0\n",
            "router bgp 65000\n address-family ipv4\n  network 10.0.0.0\n address-family ipv6\n  network 2001:DB8::/32\n",
            "router bgp 65000\n address-family ipv4\n  network 10.0.0.0\nbanner motd ^C Hi ^C\n",
            "router bgp 65000\n address-family ipv4\n",
            "",
        ] {
            let diff = parse(start).diff(&parse(wanted));
            assert_eq!(verify(&diff, &parse(wanted)), Vec::<String>::new(), "{wanted}");
            assert!(!verify(&diff, &parse(start)).is_empty(), "not done yet: {wanted}");
        }
        // Right line, wrong place.
        let diff = parse(start).diff(&parse(
            "router bgp 65000\n address-family ipv4\n  network 10.0.0.0\n  maximum-paths 2\n",
        ));
        let astray =
            parse("router bgp 65000\n maximum-paths 2\n address-family ipv4\n  network 10.0.0.0\n");
        assert_eq!(verify(&diff, &astray).len(), 1);
    }

    #[test]
    fn destructive_and_escaping_commands_are_refused() {
        for bad in [
            "reload",
            "rel in 5",
            "write erase",
            "wr er",
            "erase startup-config",
            "do reload",
            "end",
            "conf t",
            "del flash:x",
            "tclsh",
            "crypto key zeroize rsa",
            "no username admin",
            "vtp domain X",
            "no vlan 20",
            "event manager applet X",
            "description a\nreload",
            "banner motd ^",
            "bann login #Hi",
            "no crypto pki trustpoint TP",
            "no spanning-tree vlan 10",
            "spanning-tree vlan 10 root primary",
            " switchport host",
            " macro apply cisco-desktop",
            "macro name X",
            "no vrf definition RED",
            "no ip vrf RED",
            "snmp-server user ann NMS v3",
        ] {
            assert!(forbidden(bad, OsFamily::IosXe).is_some(), "{bad:?} should be refused");
        }
        for bad in ["no feature vpc", "no feature ssh", "no vrf context management"] {
            assert!(forbidden(bad, OsFamily::NxOs).is_some(), "{bad:?} should be refused");
        }
        for fine in ["no feature telnet", "snmp-server user ann network-operator"] {
            assert_eq!(forbidden(fine, OsFamily::NxOs), None, "{fine:?} should be allowed");
        }
        for fine in [
            "interface Gi1/0/1",
            " description reload desk",
            " shutdown",
            "no shutdown",
            "exit",
            " switchport access vlan 20",
            " no switchport port-security",
            "no ip http server",
            " device-tracking attach-policy X",
            "no ip source-route",
            "no vstack",
            "ntp server 10.0.0.1",
            "errdisable recovery cause bpduguard",
            " dot1x pae authenticator",
            "no snmp-server community public",
            " no switchport voice vlan",
            "vlan 30",
            "no service pad",
            " storm-control broadcast level 1.00",
            "banner login ~Authorized use only, please.~",
            "no banner motd",
            " bandwidth 1000",
            "no spanning-tree vlan 10 priority",
            "spanning-tree vlan 10 priority 8192",
            "crypto pki trustpoint TP",
            " no ip vrf forwarding",
            " no vrf forwarding RED",
            " macro description desk",
        ] {
            assert_eq!(forbidden(fine, OsFamily::IosXe), None, "{fine:?} should be allowed");
        }
        let f = fixture();
        let intent = Intent::Custom { commands: vec!["do reload".into()], per_port: false };
        assert!(!run(&f, intent, &[], PlanOptions::default(), &Params::new()).blockers.is_empty());
    }

    #[test]
    fn what_could_not_be_checked_afterwards_is_refused_without_repeating_a_secret() {
        let f = fixture();
        let p = typed(&f, "username ann privilege 15 secret Winter2026");
        assert_eq!(p.blockers.len(), 1, "{:?}", p.blockers);
        assert!(p.blockers[0].contains("password as it was typed"), "{:?}", p.blockers);
        assert!(!p.blockers[0].contains("Winter2026"), "{:?}", p.blockers);
        let p = typed(&f, "username ann privilege 15 secret 9 $9$abc$def");
        assert_eq!(p.blockers, [""; 0]);
        assert_eq!(p.rollback, ["no username ann"]);

        let p = typed(&f, &format!("interface Gi1/0/1\n description {}", "x".repeat(260)));
        assert!(p.blockers[0].contains("254 characters"), "{:?}", p.blockers);
        // A list of VLANs can be entered in parts, there and back.
        let odd: Vec<String> = (101..700).step_by(2).map(|v| v.to_string()).collect();
        let list =
            format!("interface Gi1/0/1\n switchport trunk allowed vlan 10,{}", odd.join(","));
        let p = typed(&f, &list);
        assert_eq!(p.blockers, [""; 0]);
        assert!(p.commands.len() > 5 && p.commands.iter().all(|c| c.len() < 220), "{p:#?}");
        let after = f.config.apply(&p.commands);
        assert_eq!(verify(&p.diff, &after), [""; 0]);
        assert_eq!(after.apply(&p.rollback), f.config);
    }

    #[test]
    fn a_vlan_that_other_switches_may_take_over_is_called_out() {
        let says = |config: &str| {
            let f = fixture_of(Config::parse(config, OsFamily::IosXe));
            let p = typed(&f, "vlan 40\n name LAB");
            p.risk.reasons.iter().any(|r| r.text.starts_with("VTP is on"))
        };
        assert!(says(CONFIG));
        assert!(!says(&format!("vtp domain X\nvtp mode transparent\n{CONFIG}")));
    }

    #[test]
    fn text_cannot_smuggle_commands() {
        assert_eq!(clean_text("hi\nreload\r?x", 50), "hi reload x");
        let f = fixture();
        let settings =
            PortSettings { description: Some("desk\nshutdown".into()), ..Default::default() };
        let p = run(
            &f,
            Intent::Configure { settings },
            &["Gi1/0/1"],
            PlanOptions::default(),
            &Params::new(),
        );
        assert_eq!(p.commands[1], " description desk shutdown");
        assert!(p.blockers.is_empty());
    }

    #[test]
    fn a_change_that_changes_nothing_sends_nothing() {
        let f = fixture();
        let settings = PortSettings { access_vlan: Some(20), ..Default::default() };
        let p = run(
            &f,
            Intent::Configure { settings },
            &["Gi1/0/1"],
            PlanOptions::default(),
            &Params::new(),
        );
        assert!(p.is_noop() && p.commands.is_empty());
    }

    #[test]
    fn drift_moves_the_baseline_only_where_it_matters() {
        let f = fixture();
        let p = run(
            &f,
            Intent::Park { vlan: None, note: String::new() },
            &["Gi1/0/1"],
            PlanOptions::default(),
            &Params::new(),
        );
        assert_eq!(baseline(&f.config, &p.diff), p.baseline);
        let elsewhere = f.config.apply(&["interface Gi1/0/2", "description X"]);
        assert_eq!(baseline(&elsewhere, &p.diff), p.baseline);
        let here = f.config.apply(&["interface Gi1/0/1", "switchport access vlan 30"]);
        assert_ne!(baseline(&here, &p.diff), p.baseline);
    }

    #[test]
    fn waves_start_small_with_the_safest_device() {
        assert_eq!(waves(&[]), Vec::<Vec<i64>>::new());
        assert_eq!(waves(&[(7, 0)]), vec![vec![7]]);
        let w = waves(&(1..=30).map(|i| (i, if i == 9 { 0 } else { 10 })).collect::<Vec<_>>());
        assert_eq!(w[0], [9]);
        assert_eq!(w.iter().map(Vec::len).collect::<Vec<_>>(), [1, 3, 26]);
    }
}
