//! The policy engine: rules as data, verdicts with evidence.
//!
//! A pack is a JSON document. Each rule says where it applies, what must be true,
//! why it matters and, when there is a safe answer, the commands that fix it.

use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use ts_rs::TS;

use crate::config::{Config, EffectiveLine, Node};
use crate::model::*;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Pack {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    #[serde(default)]
    pub builtin: bool,
    #[serde(default = "yes")]
    pub enabled: bool,
    pub rules: Vec<Rule>,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum Scope {
    /// The device as a whole.
    Device,
    /// Each port the rule applies to.
    Port,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    pub id: String,
    pub title: String,
    pub severity: Severity,
    pub scope: Scope,
    /// Platforms the rule applies to. Empty means all.
    #[serde(default)]
    pub os: Vec<OsFamily>,
    /// Port roles the rule applies to. Empty means every edge port.
    #[serde(default)]
    pub roles: Vec<PortRole>,
    /// Only evaluate where this holds.
    #[serde(default)]
    pub when: Option<Check>,
    pub check: Check,
    pub rationale: String,
    /// Commands that satisfy the rule. `{{name}}` is filled from site parameters.
    #[serde(default)]
    pub fix: Vec<String>,
    #[serde(default)]
    pub references: Vec<String>,
    #[serde(default = "yes")]
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Check {
    /// This exact line is present.
    Line {
        line: String,
    },
    /// At least `min` lines match.
    Matches {
        pattern: String,
        #[serde(default = "one")]
        min: u32,
        /// How to describe the requirement when nothing matches.
        #[serde(default)]
        label: String,
    },
    /// No line matches.
    Absent {
        pattern: String,
    },
    /// The number that follows `prefix` is within bounds.
    Number {
        prefix: String,
        #[serde(default)]
        min: Option<f64>,
        #[serde(default)]
        max: Option<f64>,
        /// What the device does when no line says it. It leaves its defaults out.
        #[serde(default)]
        default: Option<f64>,
    },
    All {
        checks: Vec<Check>,
    },
    Any {
        checks: Vec<Check>,
    },
    Not {
        check: Box<Check>,
    },
    /// Holds inside every section whose header matches, such as each `line vty`.
    Sections {
        header: String,
        check: Box<Check>,
    },
}

fn one() -> u32 {
    1
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize, TS,
)]
#[serde(rename_all = "kebab-case")]
pub enum Outcome {
    Pass,
    Fail,
    #[default]
    NotApplicable,
    /// The configuration could not be read, so nothing can be said.
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum EvidenceKind {
    Found,
    Missing,
    /// Explicitly turned off with `no …`.
    Negated,
    Forbidden,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Evidence {
    pub kind: EvidenceKind,
    pub text: String,
    /// Section or interface template the line came from.
    pub source: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Explanation {
    pub rule: String,
    pub outcome: Outcome,
    pub evidence: Vec<Evidence>,
    /// Headers of the sections that failed, where the fix has to be entered.
    pub sections: Vec<String>,
}

// ─────────────────────────────── compilation ────────────────────────────────

enum Compiled {
    Line(String),
    Matches { re: Regex, min: u32, label: String },
    Absent(Regex),
    Number { prefix: String, min: Option<f64>, max: Option<f64>, default: Option<f64> },
    All(Vec<Compiled>),
    Any(Vec<Compiled>),
    Not(Box<Compiled>),
    Sections { header: Regex, check: Box<Compiled> },
}

pub struct CompiledRule {
    pub pack: usize,
    pub rule: Rule,
    when: Option<Compiled>,
    check: Compiled,
}

/// Enabled rules, ready to run.
pub struct Engine {
    pub packs: Vec<Pack>,
    pub rules: Vec<CompiledRule>,
}

fn regex(pattern: &str) -> Result<Regex, String> {
    RegexBuilder::new(pattern)
        .case_insensitive(true)
        // Packs can be imported, so bound what a pattern may cost.
        .size_limit(1 << 20)
        .build()
        .map_err(|e| format!("pattern {pattern:?} is not valid: {e}"))
}

fn compile(check: &Check) -> Result<Compiled, String> {
    Ok(match check {
        Check::Line { line } => Compiled::Line(line.trim().to_string()),
        Check::Matches { pattern, min, label } => Compiled::Matches {
            re: regex(pattern)?,
            min: *min,
            label: if label.is_empty() { pattern.clone() } else { label.clone() },
        },
        Check::Absent { pattern } => Compiled::Absent(regex(pattern)?),
        Check::Number { prefix, min, max, default } => {
            Compiled::Number { prefix: prefix.clone(), min: *min, max: *max, default: *default }
        }
        Check::All { checks } => Compiled::All(compile_all(checks)?),
        Check::Any { checks } => Compiled::Any(compile_all(checks)?),
        Check::Not { check } => Compiled::Not(Box::new(compile(check)?)),
        Check::Sections { header, check } => {
            Compiled::Sections { header: regex(header)?, check: Box::new(compile(check)?) }
        }
    })
}

fn compile_all(checks: &[Check]) -> Result<Vec<Compiled>, String> {
    if checks.is_empty() {
        return Err("needs at least one check".into());
    }
    checks.iter().map(compile).collect()
}

impl Engine {
    /// Compile the enabled rules of the enabled packs, or list everything wrong.
    pub fn compile(packs: Vec<Pack>) -> Result<Self, Vec<String>> {
        let mut rules = Vec::new();
        let mut errors = Vec::new();
        let mut ids = BTreeSet::new();
        for (index, pack) in packs.iter().enumerate() {
            for rule in &pack.rules {
                let mut fail = |why: String| errors.push(format!("{}/{}: {why}", pack.id, rule.id));
                if rule.id.trim().is_empty() {
                    fail("rule id is empty".into());
                }
                if !ids.insert(rule.id.clone()) {
                    fail("rule id is used more than once".into());
                }
                let when = rule.when.as_ref().map(compile).transpose();
                match (when, compile(&rule.check)) {
                    (Ok(when), Ok(check)) => {
                        if pack.enabled && rule.enabled {
                            rules.push(CompiledRule {
                                pack: index,
                                rule: rule.clone(),
                                when,
                                check,
                            });
                        }
                    }
                    (Err(e), _) | (_, Err(e)) => fail(e),
                }
            }
        }
        if errors.is_empty() { Ok(Self { packs, rules }) } else { Err(errors) }
    }

    pub fn find(&self, id: &str) -> Option<&CompiledRule> {
        self.rules.iter().find(|r| r.rule.id == id)
    }
}

// ─────────────────────────────── evaluation ─────────────────────────────────

enum Body<'a> {
    Port(&'a [EffectiveLine]),
    Nodes(&'a [Node]),
}

impl<'a> Body<'a> {
    /// Visit `(line, template)` until the callback returns true.
    fn any(&self, mut f: impl FnMut(&'a str, Option<&'a str>) -> bool) -> bool {
        match self {
            Self::Port(lines) => lines.iter().any(|l| f(&l.text, l.template.as_deref())),
            Self::Nodes(nodes) => nodes.iter().any(|n| f(&n.text, None)),
        }
    }
}

#[derive(Default)]
struct Trace {
    evidence: Vec<Evidence>,
    sections: Vec<String>,
}

/// Enough to understand a failure without pasting a whole configuration.
const MAX_EVIDENCE: usize = 24;

impl Trace {
    fn add(&mut self, kind: EvidenceKind, text: &str, source: Option<&str>) {
        if self.evidence.len() < MAX_EVIDENCE {
            self.evidence.push(Evidence {
                kind,
                text: text.to_string(),
                source: source.map(String::from),
            });
        }
    }
}

fn eval(check: &Compiled, body: &Body, at: Option<&str>, trace: &mut Option<Trace>) -> bool {
    match check {
        Compiled::Line(line) => {
            let mut negated = false;
            let found = body.any(|text, template| {
                let hit = text.eq_ignore_ascii_case(line);
                if hit && let Some(t) = trace {
                    t.add(EvidenceKind::Found, text, template.or(at));
                }
                negated |= text
                    .strip_prefix("no ")
                    .is_some_and(|positive| positive.eq_ignore_ascii_case(line));
                hit
            });
            if let (false, Some(t)) = (found, trace) {
                let kind = if negated { EvidenceKind::Negated } else { EvidenceKind::Missing };
                t.add(kind, line, at);
            }
            found
        }
        Compiled::Matches { re, min, label } => {
            let mut count = 0u32;
            body.any(|text, template| {
                if re.is_match(text) {
                    count += 1;
                    if let Some(t) = trace {
                        t.add(EvidenceKind::Found, text, template.or(at));
                    }
                }
                count >= *min && trace.is_none()
            });
            let ok = count >= *min;
            if let (false, Some(t)) = (ok, trace) {
                let text =
                    if *min > 1 { format!("{label} ({count} of {min})") } else { label.clone() };
                t.add(EvidenceKind::Missing, &text, at);
            }
            ok
        }
        Compiled::Absent(re) => {
            let mut hit = false;
            body.any(|text, template| {
                if re.is_match(text) {
                    hit = true;
                    if let Some(t) = trace {
                        t.add(EvidenceKind::Forbidden, text, template.or(at));
                    }
                }
                hit && trace.is_none()
            });
            !hit
        }
        Compiled::Number { prefix, min, max, default } => {
            let within = |n: f64| min.is_none_or(|m| n >= m) && max.is_none_or(|m| n <= m);
            let kind = |ok| if ok { EvidenceKind::Found } else { EvidenceKind::Forbidden };
            let mut ok = None;
            body.any(|text, template| {
                let Some(head) = text.get(..prefix.len()) else { return false };
                if !head.eq_ignore_ascii_case(prefix) {
                    return false;
                }
                let number = text[prefix.len()..]
                    .split_whitespace()
                    .next()
                    .and_then(|w| w.parse::<f64>().ok());
                let fits = number.is_some_and(within);
                if let Some(t) = trace {
                    t.add(kind(fits), text, template.or(at));
                }
                ok = Some(fits);
                true
            });
            if let Some(ok) = ok {
                return ok;
            }
            let fits = default.is_some_and(within);
            if let Some(t) = trace {
                match default {
                    Some(n) => {
                        t.add(kind(fits), &format!("{} {n} (default)", prefix.trim_end()), at)
                    }
                    None => t.add(EvidenceKind::Missing, prefix, at),
                }
            }
            fits
        }
        // Evaluate every branch when tracing, so all the evidence is shown at once.
        Compiled::All(checks) => {
            if trace.is_some() {
                let mut ok = true;
                for c in checks {
                    ok &= eval(c, body, at, trace);
                }
                ok
            } else {
                checks.iter().all(|c| eval(c, body, at, trace))
            }
        }
        Compiled::Any(checks) => {
            if trace.is_none() {
                return checks.iter().any(|c| eval(c, body, at, trace));
            }
            let mut failed = Vec::new();
            for c in checks {
                let mut branch = Some(Trace::default());
                let ok = eval(c, body, at, &mut branch);
                let branch = branch.unwrap_or_default();
                if ok {
                    if let Some(t) = trace {
                        t.evidence.extend(branch.evidence);
                    }
                    return true;
                }
                failed.push(branch);
            }
            // Only the first alternative is worth reporting: it is the preferred form.
            if let (Some(t), Some(first)) = (trace, failed.into_iter().next()) {
                t.evidence.extend(first.evidence);
                t.sections.extend(first.sections);
            }
            false
        }
        Compiled::Not(inner) => {
            let mut branch = trace.is_some().then(Trace::default);
            let ok = !eval(inner, body, at, &mut branch);
            if let (false, Some(t), Some(b)) = (ok, trace, branch) {
                for e in b.evidence.into_iter().filter(|e| e.kind == EvidenceKind::Found) {
                    t.add(EvidenceKind::Forbidden, &e.text, e.source.as_deref());
                }
            }
            ok
        }
        Compiled::Sections { header, check } => {
            let Body::Nodes(nodes) = body else { return false };
            let mut ok = true;
            for node in nodes.iter().filter(|n| !n.verbatim && header.is_match(&n.text)) {
                let inner = Body::Nodes(&node.children);
                if !eval(check, &inner, Some(&node.text), trace) {
                    ok = false;
                    match trace {
                        Some(t) => t.sections.push(node.text.clone()),
                        None => return false,
                    }
                }
            }
            ok
        }
    }
}

/// What a rule is evaluated against.
#[derive(Clone, Copy)]
pub struct Subject<'a> {
    pub os: OsFamily,
    /// `None` when the running configuration could not be read.
    pub config: Option<&'a Config>,
    pub port: Option<(&'a PortFacts, PortRole)>,
}

impl CompiledRule {
    fn applies(&self, s: Subject) -> bool {
        if !self.rule.os.is_empty() && s.os != OsFamily::Unknown && !self.rule.os.contains(&s.os) {
            return false;
        }
        match (self.rule.scope, s.port) {
            (Scope::Device, None) => true,
            (Scope::Port, Some((facts, role))) => {
                let role_ok = if self.rule.roles.is_empty() {
                    role.is_edge()
                } else {
                    self.rule.roles.contains(&role)
                };
                // A port that is switched off exposes nothing.
                role_ok && facts.status != PortStatus::AdminDown && !facts.has_config("shutdown")
            }
            _ => false,
        }
    }

    fn run(&self, s: Subject, trace: &mut Option<Trace>) -> Outcome {
        if !self.applies(s) {
            return Outcome::NotApplicable;
        }
        let Some(config) = s.config else { return Outcome::Unknown };
        let body = match s.port {
            Some((facts, _)) => Body::Port(&facts.config),
            None => Body::Nodes(&config.nodes),
        };
        if self.when.as_ref().is_some_and(|w| !eval(w, &body, None, &mut None)) {
            return Outcome::NotApplicable;
        }
        if eval(&self.check, &body, None, trace) { Outcome::Pass } else { Outcome::Fail }
    }

    pub fn outcome(&self, s: Subject) -> Outcome {
        self.run(s, &mut None)
    }

    pub fn explain(&self, s: Subject) -> Explanation {
        let mut trace = Some(Trace::default());
        let outcome = self.run(s, &mut trace);
        let trace = trace.unwrap_or_default();
        Explanation {
            rule: self.rule.id.clone(),
            outcome,
            evidence: trace.evidence,
            sections: trace.sections,
        }
    }
}

// ─────────────────────────────── remediation ────────────────────────────────

pub type Params = BTreeMap<String, String>;

/// Placeholders a rule's fix needs, such as `ntp_server`.
pub fn placeholders(commands: &[String]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for c in commands {
        let mut rest = c.as_str();
        while let Some((_, after)) = rest.split_once("{{") {
            let Some((name, tail)) = after.split_once("}}") else { break };
            out.insert(name.trim().to_string());
            rest = tail;
        }
    }
    out
}

/// Fill placeholders. A comma-separated value repeats the command, so
/// `ntp server {{ntp_server}}` with two servers yields two commands. Returns the
/// names that have no value: PRISM asks rather than pushing a made-up address.
pub fn resolve(commands: &[String], params: &Params) -> Result<Vec<String>, Vec<String>> {
    let missing: Vec<String> = placeholders(commands)
        .into_iter()
        .filter(|n| params.get(n).is_none_or(|v| v.trim().is_empty()))
        .collect();
    if !missing.is_empty() {
        return Err(missing);
    }
    let mut out = Vec::new();
    for command in commands {
        let mut expanded = vec![command.clone()];
        for name in placeholders(std::slice::from_ref(command)) {
            let values = params.get(&name).map(String::as_str).unwrap_or_default();
            let token = format!("{{{{{name}}}}}");
            // Sentences contain commas, so a value like `banner_text` is taken whole.
            let whole = name.ends_with("_text");
            expanded = expanded
                .iter()
                .flat_map(|c| {
                    values
                        .split(|c| c == ',' && !whole)
                        .map(str::trim)
                        .filter(|v| !v.is_empty())
                        .map(|v| c.replace(&token, v))
                        .collect::<Vec<_>>()
                })
                .collect();
        }
        out.extend(expanded);
    }
    Ok(out)
}

// ─────────────────────────────── summaries ──────────────────────────────────

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize, TS,
)]
#[serde(rename_all = "kebab-case")]
pub enum Compliance {
    Compliant,
    Partial,
    NonCompliant,
    #[default]
    NotApplicable,
    Unknown,
}

impl Compliance {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Compliant => "compliant",
            Self::Partial => "partial",
            Self::NonCompliant => "non-compliant",
            Self::NotApplicable => "not-applicable",
            Self::Unknown => "unknown",
        }
    }

    pub fn of(outcomes: impl IntoIterator<Item = Outcome>) -> Self {
        let (mut pass, mut fail, mut unknown) = (0, 0, 0);
        for o in outcomes {
            match o {
                Outcome::Pass => pass += 1,
                Outcome::Fail => fail += 1,
                Outcome::Unknown => unknown += 1,
                Outcome::NotApplicable => {}
            }
        }
        match (pass, fail, unknown) {
            (0, 0, 0) => Self::NotApplicable,
            (0, 0, _) => Self::Unknown,
            (_, 0, _) => Self::Compliant,
            (0, _, _) => Self::NonCompliant,
            _ => Self::Partial,
        }
    }
}

/// Severity-weighted share of evaluated rules that pass, 0 to 100. `None` when
/// nothing could be evaluated, so an unreachable device is never a perfect one.
pub fn score(outcomes: impl IntoIterator<Item = (Severity, Outcome)>) -> Option<f64> {
    let (mut won, mut total) = (0.0, 0.0);
    for (severity, outcome) in outcomes {
        match outcome {
            Outcome::Pass => {
                won += severity.weight();
                total += severity.weight();
            }
            Outcome::Fail => total += severity.weight(),
            _ => {}
        }
    }
    (total > 0.0).then_some(won / total * 100.0)
}

// ─────────────────────────────── built-in packs ─────────────────────────────

/// Packs that ship with PRISM. They are ordinary JSON; copy one to change it.
pub fn builtin_packs() -> Vec<Pack> {
    [
        include_str!("../policies/identity-access.json"),
        include_str!("../policies/device-hardening.json"),
        include_str!("../policies/access-layer.json"),
        include_str!("../policies/time-and-telemetry.json"),
        include_str!("../policies/exposure.json"),
    ]
    .iter()
    .map(|text| {
        let mut pack: Pack = serde_json::from_str(text).expect("built-in packs are tested");
        pack.builtin = true;
        pack
    })
    .collect()
}

/// The pack whose verdict colors the identity lens.
pub const IDENTITY_PACK: &str = "identity-access";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::classify;
    use crate::ifname::IfName;

    const PORT: &str = "\
interface GigabitEthernet1/0/1
 switchport access vlan 20
 switchport mode access
 authentication periodic
 authentication timer reauthenticate server
 access-session host-mode multi-domain
 access-session closed
 access-session port-control auto
 mab
 dot1x pae authenticator
 dot1x timeout tx-period 10
 service-policy type control subscriber ISE-PMAP-CLOSED
";

    fn engine() -> Engine {
        Engine::compile(builtin_packs()).unwrap()
    }
    fn cfg(t: &str) -> Config {
        Config::parse(t, OsFamily::IosXe)
    }
    fn facts(c: &Config, name: &str) -> PortFacts {
        let mut p = PortFacts::new(IfName::parse(name).unwrap());
        p.config = c.effective_interface(&p.name);
        p.mode =
            if p.has_config("switchport mode trunk") { PortMode::Trunk } else { PortMode::Access };
        p.status = PortStatus::Connected;
        p
    }
    fn identity(e: &Engine, c: &Config, p: &PortFacts) -> Compliance {
        let s = Subject { os: OsFamily::IosXe, config: Some(c), port: Some((p, classify(p).0)) };
        Compliance::of(
            e.rules.iter().filter(|r| e.packs[r.pack].id == IDENTITY_PACK).map(|r| r.outcome(s)),
        )
    }
    fn device(e: &Engine, rule: &str, text: &str) -> Explanation {
        let c = cfg(text);
        e.find(rule).unwrap().explain(Subject { os: OsFamily::IosXe, config: Some(&c), port: None })
    }

    #[test]
    fn builtin_packs_compile_and_are_complete() {
        let e = engine();
        assert!(e.rules.len() >= 40, "{} rules", e.rules.len());
        for r in &e.rules {
            assert!(!r.rule.rationale.is_empty(), "{} explains itself", r.rule.id);
            assert!(!r.rule.title.ends_with('.'), "{}", r.rule.id);
        }
        // Everything survives a round trip, because packs are meant to be edited.
        for p in builtin_packs() {
            let text = serde_json::to_string(&p).unwrap();
            assert_eq!(serde_json::from_str::<Pack>(&text).unwrap(), p);
        }
    }

    #[test]
    fn identity_states_match_the_v1_definition() {
        let e = engine();
        let c = cfg(PORT);
        assert_eq!(identity(&e, &c, &facts(&c, "Gi1/0/1")), Compliance::Compliant);

        let c = cfg(&PORT.replace(" mab\n", ""));
        assert_eq!(identity(&e, &c, &facts(&c, "Gi1/0/1")), Compliance::Partial);

        let c = cfg("interface Gi1/0/1\n switchport mode access\n");
        assert_eq!(identity(&e, &c, &facts(&c, "Gi1/0/1")), Compliance::NonCompliant);

        let c =
            cfg("interface Gi1/0/1\n switchport mode access\n no mab\n no access-session closed\n");
        assert_eq!(identity(&e, &c, &facts(&c, "Gi1/0/1")), Compliance::NonCompliant);

        let c = cfg("interface Gi1/0/1\n switchport mode trunk\n");
        assert_eq!(identity(&e, &c, &facts(&c, "Gi1/0/1")), Compliance::NotApplicable);

        let p = facts(&c, "Gi1/0/1");
        let blind =
            Subject { os: OsFamily::IosXe, config: None, port: Some((&p, PortRole::Access)) };
        assert_eq!(e.find("identity-mab").unwrap().outcome(blind), Outcome::Unknown);
    }

    #[test]
    fn commands_inherited_from_a_template_count_and_say_so() {
        let e = engine();
        let c = cfg(
            "template CLOSED\n mab\ninterface Gi1/0/1\n switchport mode access\n source template CLOSED\n",
        );
        let p = facts(&c, "Gi1/0/1");
        let x = e.find("identity-mab").unwrap().explain(Subject {
            os: OsFamily::IosXe,
            config: Some(&c),
            port: Some((&p, PortRole::Access)),
        });
        assert_eq!(x.outcome, Outcome::Pass);
        assert_eq!(x.evidence[0].source.as_deref(), Some("CLOSED"));
    }

    #[test]
    fn ssh_version_one_fails() {
        // v1 passed this check for `ip ssh version 1`, and for an error message.
        let e = engine();
        assert_eq!(device(&e, "ssh-v2", "ip ssh version 1\n").outcome, Outcome::Fail);
        assert_eq!(device(&e, "ssh-v2", "ip ssh version 2\n").outcome, Outcome::Pass);
        let c = cfg("ip ssh version 1\n");
        let nx = Subject { os: OsFamily::NxOs, config: Some(&c), port: None };
        assert_eq!(e.find("ssh-v2").unwrap().outcome(nx), Outcome::NotApplicable);
    }

    #[test]
    fn section_rules_name_the_sections_to_fix() {
        let e = engine();
        let x = device(
            &e,
            "vty-no-telnet",
            "line con 0\nline vty 0 4\n transport input ssh\nline vty 5 15\n transport input telnet ssh\n",
        );
        assert_eq!(x.outcome, Outcome::Fail);
        assert_eq!(x.sections, ["line vty 5 15"]);
        assert!(x.evidence.iter().any(|e| e.text == "transport input telnet ssh"));
    }

    #[test]
    fn a_shut_port_is_not_judged() {
        let e = engine();
        let c = cfg("interface Gi1/0/1\n switchport mode access\n shutdown\n");
        assert_eq!(identity(&e, &c, &facts(&c, "Gi1/0/1")), Compliance::NotApplicable);
    }

    #[test]
    fn fixes_ask_for_values_instead_of_inventing_them() {
        let fix = vec!["ntp server {{ntp_server}}".to_string()];
        assert_eq!(resolve(&fix, &Params::new()), Err(vec!["ntp_server".to_string()]));
        let params = Params::from([("ntp_server".into(), "10.0.0.1, 10.0.0.2".into())]);
        assert_eq!(resolve(&fix, &params).unwrap(), ["ntp server 10.0.0.1", "ntp server 10.0.0.2"]);
        let banner = ["banner login ~{{banner_text}}~".to_string()];
        let params = Params::from([("banner_text".into(), "Stop, authorized use only.".into())]);
        assert_eq!(
            resolve(&banner, &params).unwrap(),
            ["banner login ~Stop, authorized use only.~"]
        );
    }

    /// Entering a rule's own fix must make the rule pass. This catches a check and
    /// a remediation drifting apart.
    #[test]
    fn every_builtin_fix_satisfies_its_own_rule() {
        let e = engine();
        let start = "\
line con 0
line vty 0 4
 transport input telnet
line vty 5 15
interface GigabitEthernet1/0/1
 switchport access vlan 20
 switchport mode access
 switchport voice vlan 120
interface TenGigabitEthernet1/1/1
 switchport mode trunk
";
        let params: Params = e
            .rules
            .iter()
            .flat_map(|r| placeholders(&r.rule.fix))
            .map(|n| (n, "10.0.0.1,10.0.0.2".to_string()))
            .collect();
        let mut fixed = 0;
        for r in e.rules.iter().filter(|r| !r.rule.fix.is_empty()) {
            let os = r.rule.os.first().copied().unwrap_or(OsFamily::IosXe);
            let before = Config::parse(start, os);
            let port = match r.rule.roles.first() {
                Some(PortRole::Uplink | PortRole::Trunk) => "Te1/1/1",
                _ => "Gi1/0/1",
            };
            let fix = resolve(&r.rule.fix, &params).unwrap();
            let mut commands = Vec::new();
            if r.rule.scope == Scope::Port {
                commands.push(format!("interface {port}"));
                commands.extend(fix);
            } else {
                let x = r.explain(Subject { os, config: Some(&before), port: None });
                if x.sections.is_empty() {
                    commands.extend(fix);
                } else {
                    for s in x.sections {
                        commands.push(s);
                        commands.extend(fix.clone());
                        commands.push("exit".into());
                    }
                }
            }
            let after = before.apply(&commands);
            let p = facts(&after, port);
            let role = r.rule.roles.first().copied().unwrap_or(PortRole::Access);
            let subject = Subject {
                os,
                config: Some(&after),
                port: (r.rule.scope == Scope::Port).then_some((&p, role)),
            };
            let x = r.explain(subject);
            assert_eq!(x.outcome, Outcome::Pass, "{}: {commands:?} {x:#?}", r.rule.id);
            fixed += 1;
        }
        assert!(fixed >= 25, "only {fixed} rules carry a fix");
    }

    #[test]
    fn a_default_the_device_does_not_show_still_counts() {
        let e = engine();
        let explain = |rule: &str, os, vty: &str| {
            let config = Config::parse(&format!("line vty 0 4\n{vty}"), os);
            let rule = e.find(rule).expect("built in");
            let x = rule.explain(Subject { os, config: Some(&config), port: None });
            (x.outcome, x.evidence[0].text.clone())
        };
        let (ios, nxos) = (OsFamily::IosXe, OsFamily::NxOs);
        for (rule, os, vty, outcome, evidence) in [
            ("vty-timeout", ios, "", Outcome::Pass, "exec-timeout 10 (default)"),
            ("vty-timeout", ios, " exec-timeout 5 0\n", Outcome::Pass, "exec-timeout 5 0"),
            ("vty-timeout", ios, " exec-timeout 0 0\n", Outcome::Fail, "exec-timeout 0 0"),
            // NX-OS never ends a session unless it is told to.
            ("nxos-vty-timeout", nxos, "", Outcome::Fail, "exec-timeout 0 (default)"),
            ("nxos-vty-timeout", nxos, "  exec-timeout 15\n", Outcome::Pass, "exec-timeout 15"),
        ] {
            assert_eq!(explain(rule, os, vty), (outcome, evidence.to_string()), "{rule} {vty:?}");
        }
    }

    #[test]
    fn broken_packs_are_refused_with_every_reason() {
        let mut p = builtin_packs().remove(0);
        p.rules[0].check = Check::Matches { pattern: "(".into(), min: 1, label: String::new() };
        p.rules[1].id = p.rules[2].id.clone();
        let errors = Engine::compile(vec![p]).err().unwrap();
        assert_eq!(errors.len(), 2, "{errors:?}");
    }

    #[test]
    fn nothing_evaluated_is_not_a_perfect_score() {
        assert_eq!(score([(Severity::High, Outcome::Unknown)]), None);
        assert_eq!(score([(Severity::High, Outcome::Pass)]), Some(100.0));
        let s =
            score([(Severity::Critical, Outcome::Fail), (Severity::Low, Outcome::Pass)]).unwrap();
        assert!(s < 10.0, "one critical failure outweighs a low pass: {s}");
    }
}
