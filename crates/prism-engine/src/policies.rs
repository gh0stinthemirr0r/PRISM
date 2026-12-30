//! Which rules apply, how they come out, and accepted deviations from them.

use prism_core::config::Config;
use prism_core::ifname::IfName;
use prism_core::model::{OsFamily, PortFacts, Severity};
use prism_core::policy::{self, CompiledRule, Explanation, Outcome, Pack, Rule, Scope, Subject};
use prism_core::redact;
use prism_core::time::{self, Moment};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use ts_rs::TS;

use crate::Engine;
use crate::error::{Error, Result};
use crate::estate::{Exception, KEEP_PORT, View};

/// What was changed about a pack that ships with PRISM.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Override {
    enabled: Option<bool>,
    rules: BTreeMap<String, RuleOverride>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct RuleOverride {
    enabled: Option<bool>,
    severity: Option<Severity>,
}

#[derive(Debug, Clone, Default, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(optional_fields = nullable)]
pub struct RuleChange {
    pub rule: String,
    pub enabled: Option<bool>,
    pub severity: Option<Severity>,
}

/// One device's result for one rule.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RuleDevice {
    pub device_id: i64,
    pub hostname: String,
    pub site: String,
    pub fail: u32,
    pub pass: u32,
    pub waived: u32,
    pub unknown: u32,
    pub since: Option<Moment>,
    /// The first ports that fail, for port rules.
    pub ports: Vec<String>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RuleDetail {
    pub rule: Rule,
    pub pack: String,
    pub pack_name: String,
    pub builtin: bool,
    /// Site values the fix needs, and which of them are still missing.
    pub parameters: Vec<String>,
    pub missing: Vec<String>,
    pub devices: Vec<RuleDevice>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Parameter {
    pub name: String,
    pub value: Option<String>,
    pub used_by: Vec<String>,
}

/// How a rule would come out, before it is saved.
#[derive(Debug, Clone, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RuleTrial {
    pub pass: u32,
    pub fail: u32,
    pub unknown: u32,
    pub not_applicable: u32,
    pub examples: Vec<TrialExample>,
}

impl RuleTrial {
    /// Keep the first few passes and failures.
    fn example(&mut self, e: TrialExample) {
        let same =
            self.examples.iter().filter(|x| x.explanation.outcome == e.explanation.outcome).count();
        if matches!(e.explanation.outcome, Outcome::Fail | Outcome::Pass) && same < 5 {
            self.examples.push(e);
        }
    }
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TrialExample {
    pub hostname: String,
    pub port: Option<String>,
    pub explanation: Explanation,
}

#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(optional_fields = nullable)]
pub struct ExceptionInput {
    pub rule: String,
    pub device_id: Option<i64>,
    pub port: Option<String>,
    pub reason: String,
    pub days: u32,
}

/// Evidence quotes configuration lines, which can contain secrets.
fn hide(mut e: Explanation) -> Explanation {
    for line in &mut e.evidence {
        line.text = redact::line(&line.text).into_owned();
    }
    e
}

/// Rule results for a device that has its configuration at hand.
pub(crate) struct Evidence {
    pub view: Arc<View>,
    pub config: Option<Config>,
}

impl Evidence {
    pub fn port(&self, name: &IfName) -> Option<(PortFacts, prism_core::model::PortRole)> {
        let p = self.view.ports.iter().find(|p| p.facts.name == *name)?;
        let config = self.config.as_ref().map(|c| c.effective_interface(name)).unwrap_or_default();
        Some((PortFacts { config, ..p.facts.clone() }, p.role))
    }

    pub fn explain(&self, rule: &CompiledRule, port: Option<&IfName>) -> Option<Explanation> {
        let facts = port.map(|n| self.port(n));
        let port = match &facts {
            Some(None) => return None,
            Some(Some((facts, role))) => Some((facts, *role)),
            None => None,
        };
        Some(hide(rule.explain(Subject {
            os: self.view.facts.os,
            config: self.config.as_ref(),
            port,
        })))
    }
}

impl Engine {
    /// Built-in packs with their changes, then custom packs.
    fn effective_packs(&self) -> Result<Vec<Pack>> {
        let stored: HashMap<String, String> = self.store.with(|c| {
            let mut q = c.prepare("SELECT id, body FROM packs")?;
            Ok(q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?)
        })?;
        let mut packs = policy::builtin_packs();
        for pack in &mut packs {
            let Some(change) =
                stored.get(&pack.id).and_then(|b| serde_json::from_str::<Override>(b).ok())
            else {
                continue;
            };
            pack.enabled = change.enabled.unwrap_or(pack.enabled);
            for rule in &mut pack.rules {
                if let Some(c) = change.rules.get(&rule.id) {
                    rule.enabled = c.enabled.unwrap_or(rule.enabled);
                    rule.severity = c.severity.unwrap_or(rule.severity);
                }
            }
        }
        let builtin: Vec<String> = packs.iter().map(|p| p.id.clone()).collect();
        let mut custom: Vec<Pack> = stored
            .iter()
            .filter(|(id, _)| !builtin.contains(id))
            .filter_map(|(_, body)| serde_json::from_str(body).ok())
            .collect();
        custom.sort_by(|a, b| a.name.cmp(&b.name));
        packs.extend(custom);
        Ok(packs)
    }

    fn compile(packs: Vec<Pack>) -> Result<policy::Engine> {
        policy::Engine::compile(packs).map_err(|e| {
            Error::invalid(e.first().cloned().unwrap_or_default()).detail(e.join("\n"))
        })
    }

    /// Read policies and exceptions again. The caller decides when to analyze again.
    pub(crate) fn load_policy(&self) -> Result<()> {
        let compiled = Self::compile(self.effective_packs()?).or_else(|e| {
            // A damaged custom pack must not take the built-in ones with it.
            tracing::error!(error = %e, detail = ?e.detail, "custom policy could not be loaded");
            Self::compile(policy::builtin_packs())
        })?;
        self.set_policy(compiled);
        self.set_exceptions(self.store.with(|c| {
            let mut q = c.prepare("SELECT * FROM exceptions ORDER BY id DESC")?;
            let rows = q.query_map([], |r| {
                Ok(Exception {
                    id: r.get(0)?,
                    rule: r.get(1)?,
                    device_id: r.get(2)?,
                    port: r.get(3)?,
                    reason: r.get(4)?,
                    created_by: r.get(5)?,
                    created_at: r.get(6)?,
                    expires_at: r.get(7)?,
                })
            })?;
            Ok(rows.collect::<Result<_, _>>()?)
        })?);
        Ok(())
    }

    fn policy_changed(&self) -> Result<()> {
        self.load_policy()?;
        self.reanalyze()?;
        self.changed("policy");
        Ok(())
    }

    pub fn packs(&self) -> Result<Vec<Pack>> {
        self.effective_packs()
    }

    fn store_pack(
        &self,
        id: &str,
        body: &str,
        action: &str,
        detail: &serde_json::Value,
    ) -> Result<()> {
        self.store.tx(|t| {
            t.execute(
                "INSERT INTO packs(id, body, updated_at) VALUES (?1,?2,?3) ON CONFLICT DO UPDATE SET body = ?2, updated_at = ?3",
                params![id, body, Moment::now()],
            )?;
            self.audit.append_in(t, &self.actor, action, id, detail)?;
            Ok(())
        })?;
        self.policy_changed()
    }

    /// Turn a whole pack on or off.
    pub fn enable_pack(&self, id: &str, enabled: bool) -> Result<()> {
        let mut pack = self
            .packs()?
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| Error::missing("policy pack"))?;
        let detail = json!({ "enabled": enabled });
        if pack.builtin {
            let mut change = self.override_of(id)?;
            change.enabled = Some(enabled);
            return self.store_pack(id, &serde_json::to_string(&change)?, "policy.pack", &detail);
        }
        pack.enabled = enabled;
        self.store_pack(id, &serde_json::to_string(&pack)?, "policy.pack", &detail)
    }

    fn override_of(&self, id: &str) -> Result<Override> {
        let body: Option<String> = self.store.with(|c| {
            let mut q = c.prepare("SELECT body FROM packs WHERE id = ?1")?;
            Ok(q.query_map([id], |r| r.get(0))?.next().transpose()?)
        })?;
        Ok(body.and_then(|b| serde_json::from_str(&b).ok()).unwrap_or_default())
    }

    /// Turn a rule on or off, or change how much it matters.
    pub fn change_rule(&self, change: &RuleChange) -> Result<()> {
        let mut pack = self
            .packs()?
            .into_iter()
            .find(|p| p.rules.iter().any(|r| r.id == change.rule))
            .ok_or_else(|| Error::missing("rule"))?;
        let detail =
            json!({ "rule": change.rule, "enabled": change.enabled, "severity": change.severity });
        if pack.builtin {
            let mut stored = self.override_of(&pack.id)?;
            let rule = stored.rules.entry(change.rule.clone()).or_default();
            rule.enabled = change.enabled.or(rule.enabled);
            rule.severity = change.severity.or(rule.severity);
            return self.store_pack(
                &pack.id,
                &serde_json::to_string(&stored)?,
                "policy.rule",
                &detail,
            );
        }
        for r in pack.rules.iter_mut().filter(|r| r.id == change.rule) {
            r.enabled = change.enabled.unwrap_or(r.enabled);
            r.severity = change.severity.unwrap_or(r.severity);
        }
        self.store_pack(&pack.id, &serde_json::to_string(&pack)?, "policy.rule", &detail)
    }

    /// Add or replace a custom pack.
    pub fn save_pack(&self, mut pack: Pack) -> Result<()> {
        pack.builtin = false;
        let slug = |t: &str| {
            !t.is_empty()
                && t.len() <= 64
                && t.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        };
        if !slug(&pack.id) || pack.rules.iter().any(|r| !slug(&r.id)) {
            return Err(Error::invalid(
                "Identifiers may only use lower-case letters, digits and hyphens.",
            ));
        }
        if pack.name.trim().is_empty() {
            return Err(Error::invalid("Give the pack a name."));
        }
        let mut packs = self.packs()?;
        if packs.iter().any(|p| p.builtin && p.id == pack.id) {
            return Err(Error::invalid(
                "A pack that ships with PRISM has this identifier. Choose another.",
            ));
        }
        packs.retain(|p| p.id != pack.id);
        packs.push(pack.clone());
        Self::compile(packs)?;
        for rule in &pack.rules {
            let os = rule.os.first().copied().unwrap_or(OsFamily::IosXe);
            for line in &rule.fix {
                if let Some(why) = prism_core::change::forbidden(line, os) {
                    return Err(Error::invalid(format!(
                        "\"{line}\" cannot be part of a fix: it {why}."
                    )));
                }
            }
        }
        for rule in pack.rules.iter().filter(|r| r.scope == Scope::Port) {
            let os = rule.os.first().copied().unwrap_or(OsFamily::IosXe);
            let read = prism_core::script::read_for_port(&rule.fix, os);
            if let Some(problem) = read.problems.first() {
                return Err(Error::invalid(format!("The fix of “{}”: {problem}.", rule.title)));
            }
        }
        self.store_pack(
            &pack.id,
            &serde_json::to_string(&pack)?,
            "policy.save",
            &json!({ "rules": pack.rules.len() }),
        )
    }

    pub fn remove_pack(&self, id: &str) -> Result<()> {
        if policy::builtin_packs().iter().any(|p| p.id == id) {
            return Err(Error::invalid(
                "Packs that ship with PRISM can be turned off, not removed.",
            ));
        }
        self.store.tx(|t| {
            if t.execute("DELETE FROM packs WHERE id = ?1", [id])? == 0 {
                return Err(Error::missing("policy pack"));
            }
            self.audit.append_in(t, &self.actor, "policy.remove", id, &json!({}))?;
            Ok(())
        })?;
        self.policy_changed()
    }

    /// Site values that fixes need, and what needs them.
    pub fn parameters(&self) -> Result<Vec<Parameter>> {
        let settings = self.settings();
        let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for rule in self.packs()?.iter().flat_map(|p| &p.rules) {
            for name in policy::placeholders(&rule.fix) {
                out.entry(name).or_default().push(rule.title.clone());
            }
        }
        Ok(out
            .into_iter()
            .map(|(name, used_by)| Parameter {
                value: settings.parameters.get(&name).cloned(),
                name,
                used_by,
            })
            .collect())
    }

    pub fn rule_detail(&self, id: &str) -> Result<RuleDetail> {
        let packs = self.packs()?;
        let pack = packs
            .iter()
            .find(|p| p.rules.iter().any(|r| r.id == id))
            .ok_or_else(|| Error::missing("rule"))?;
        let rule = pack
            .rules
            .iter()
            .find(|r| r.id == id)
            .cloned()
            .ok_or_else(|| Error::missing("rule"))?;
        let since: HashMap<i64, Moment> = self.store.with(|c| {
            let mut q =
                c.prepare_cached("SELECT device_id, first_seen FROM findings WHERE rule = ?1")?;
            Ok(q.query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?)
        })?;
        let policy = self.policy();
        let index = policy.rules.iter().position(|r| r.rule.id == id).map(|i| i as u16);
        let mut devices: Vec<RuleDevice> = Vec::new();
        for record in self.estate().devices.values() {
            let Some(view) = &record.view else { continue };
            let Some(r) = view.results.iter().find(|r| Some(r.rule) == index) else { continue };
            devices.push(RuleDevice {
                device_id: record.device.id,
                hostname: record.device.hostname.clone(),
                site: record.device.site.clone(),
                fail: r.fail,
                pass: r.pass,
                waived: r.waived,
                unknown: r.unknown,
                since: since.get(&record.device.id).copied().filter(|_| r.fail > 0),
                ports: view
                    .ports
                    .iter()
                    .filter(|p| p.failing.iter().any(|f| Some(*f) == index))
                    .take(200)
                    .map(|p| p.facts.name.short())
                    .collect(),
            });
        }
        devices.sort_by(|a, b| b.fail.cmp(&a.fail).then_with(|| a.hostname.cmp(&b.hostname)));
        let parameters: Vec<String> = policy::placeholders(&rule.fix).into_iter().collect();
        let known = &self.settings().parameters;
        Ok(RuleDetail {
            missing: parameters
                .iter()
                .filter(|p| known.get(*p).is_none_or(|v| v.trim().is_empty()))
                .cloned()
                .collect(),
            parameters,
            pack: pack.id.clone(),
            pack_name: pack.name.clone(),
            builtin: pack.builtin,
            devices,
            rule,
        })
    }

    /// The analysis of a device together with the configuration it was made from.
    pub(crate) fn evidence_for(&self, device: i64) -> Result<Evidence> {
        let record = self.estate().get(device)?;
        let view = record
            .view
            .clone()
            .ok_or_else(|| Error::invalid("This switch has not been read yet."))?;
        let config = match view.config_id {
            Some(v) => Some(Config::parse(&self.config_version(v)?.1, view.facts.os)),
            None => None,
        };
        Ok(Evidence { view, config })
    }

    /// Why a rule passes or fails, line by line.
    pub fn explain(&self, device: i64, port: Option<&str>, rule: &str) -> Result<Explanation> {
        let policy = self.policy();
        let rule = policy.find(rule).ok_or_else(|| Error::missing("rule"))?;
        let port =
            port.map(|p| IfName::parse(p).ok_or_else(|| Error::missing("port"))).transpose()?;
        self.evidence_for(device)?
            .explain(rule, port.as_ref())
            .ok_or_else(|| Error::missing("port"))
    }

    /// Run a rule that is still being written against everything collected so far.
    pub fn try_rule(&self, rule: Rule) -> Result<RuleTrial> {
        let engine = Self::compile(vec![Pack {
            id: "trial".into(),
            name: "Trial".into(),
            version: "1".into(),
            description: String::new(),
            builtin: false,
            enabled: true,
            rules: vec![Rule { enabled: true, ..rule }],
        }])?;
        let rule = engine.rules.first().ok_or_else(|| Error::invalid("The rule is empty."))?;
        let devices: Vec<(i64, String)> = self
            .estate()
            .devices
            .values()
            .filter(|r| r.view.is_some())
            .map(|r| (r.device.id, r.device.hostname.clone()))
            .collect();
        let parts = crate::in_parallel(&devices, |(id, hostname)| {
            let mut out = RuleTrial::default();
            let evidence = self.evidence_for(*id)?;
            let targets: Vec<Option<IfName>> = match rule.rule.scope {
                Scope::Device => vec![None],
                Scope::Port => {
                    evidence.view.ports.iter().map(|p| Some(p.facts.name.clone())).collect()
                }
            };
            for port in targets {
                let Some(explanation) = evidence.explain(rule, port.as_ref()) else { continue };
                match explanation.outcome {
                    Outcome::Pass => out.pass += 1,
                    Outcome::Fail => out.fail += 1,
                    Outcome::Unknown => out.unknown += 1,
                    Outcome::NotApplicable => out.not_applicable += 1,
                }
                out.example(TrialExample {
                    hostname: hostname.clone(),
                    port: port.map(|p| p.short()),
                    explanation,
                });
            }
            Ok(out)
        })?;
        let mut out = RuleTrial::default();
        for part in parts {
            out.pass += part.pass;
            out.fail += part.fail;
            out.unknown += part.unknown;
            out.not_applicable += part.not_applicable;
            part.examples.into_iter().for_each(|e| out.example(e));
        }
        Ok(out)
    }

    // ────────────────────────────── exceptions ──────────────────────────────

    /// Accept a deviation, or protect a port from being reclaimed, until a date.
    pub fn add_exception(&self, input: &ExceptionInput) -> Result<i64> {
        let reason = input.reason.trim();
        if reason.chars().count() < 5 || reason.chars().count() > 500 {
            return Err(Error::invalid("Say why, in a few words."));
        }
        if !(1..=366).contains(&input.days) {
            return Err(Error::invalid(
                "An exception can last between a day and a year. Renew it if it is still needed.",
            ));
        }
        let port = match &input.port {
            Some(p) => Some(IfName::parse(p).ok_or_else(|| Error::missing("port"))?.to_string()),
            None => None,
        };
        if input.rule == KEEP_PORT {
            if port.is_none() || input.device_id.is_none() {
                return Err(Error::invalid("Choose the port to protect."));
            }
        } else if self.policy().find(&input.rule).is_none() {
            return Err(Error::missing("rule"));
        }
        let subject = match input.device_id {
            Some(d) => self.estate().get(d)?.device.hostname.clone(),
            None => "Every device".into(),
        };
        let now = Moment::now();
        let id = self.store.tx(|t| {
            t.execute(
                "INSERT INTO exceptions(rule, device_id, port, reason, created_by, created_at, expires_at) VALUES (?1,?2,?3,?4,?5,?6,?7)",
                params![input.rule, input.device_id, port, reason, self.actor, now, now + time::days(input.days.into())],
            )?;
            let id = t.last_insert_rowid();
            let detail = json!({ "rule": input.rule, "port": port, "days": input.days, "reason": reason });
            self.audit.append_in(t, &self.actor, "exception.add", &subject, &detail)?;
            Ok(id)
        })?;
        self.policy_changed()?;
        Ok(id)
    }

    pub fn remove_exception(&self, id: i64) -> Result<()> {
        self.store.tx(|t| {
            if t.execute("DELETE FROM exceptions WHERE id = ?1", [id])? == 0 {
                return Err(Error::missing("exception"));
            }
            self.audit.append_in(
                t,
                &self.actor,
                "exception.remove",
                &id.to_string(),
                &json!({}),
            )?;
            Ok(())
        })?;
        self.policy_changed()
    }
}
