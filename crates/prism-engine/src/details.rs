//! Single devices and ports in full, searching everything at once, and capacity.

use prism_core::analysis::{Guard, Idle, Issue, Observed, Reclaim, forecast};
use prism_core::ifname::IfName;
use prism_core::model::*;
use prism_core::policy::{Compliance, Explanation, Outcome, Scope};
use prism_core::redact;
use prism_core::time::{self, Day, Moment};
use rusqlite::params;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use ts_rs::TS;

use crate::Engine;
use crate::error::{Error, Result};
use crate::estate::{
    Attention, Device, Exception, Freshness, KEEP_PORT, Overview, SiteSummary, Trend, TrendPoint,
    most_urgent,
};
use crate::inventory::Source;

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub rule: String,
    pub title: String,
    pub pack_name: String,
    pub severity: Severity,
    pub scope: Scope,
    pub fail: u32,
    pub pass: u32,
    pub waived: u32,
    pub unknown: u32,
    pub since: Option<Moment>,
    pub fixable: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PortIssue {
    pub port: String,
    pub issue: Issue,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DeviceDetail {
    pub device: Device,
    pub data: Freshness,
    pub collected_at: Option<Moment>,
    pub facts: Option<DeviceFacts>,
    pub coverage: BTreeMap<Probe, ProbeState>,
    pub score: Option<f64>,
    pub ports: u32,
    pub used: u32,
    pub reclaimable: u32,
    pub parked: u32,
    pub poe_watts: f64,
    pub findings: Vec<Finding>,
    pub issues: Vec<PortIssue>,
    pub config_id: Option<i64>,
    pub config_versions: u32,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PortRule {
    pub title: String,
    pub pack_name: String,
    pub severity: Severity,
    pub waived: bool,
    pub fixable: bool,
    pub explanation: Explanation,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PortDetail {
    pub device_id: i64,
    pub hostname: String,
    pub site: String,
    pub lab: bool,
    pub collected_at: Moment,
    pub port: String,
    pub facts: PortFacts,
    pub role: PortRole,
    pub role_reasons: Vec<String>,
    pub idle: Idle,
    pub issues: Vec<Issue>,
    pub guards: Vec<Guard>,
    pub reclaim: Reclaim,
    pub identity: Compliance,
    /// What PRISM itself has seen on the port over time.
    pub seen: Observed,
    pub rules: Vec<PortRule>,
    pub exceptions: Vec<Exception>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum HitKind {
    Device,
    Port,
    Site,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    pub kind: HitKind,
    pub title: String,
    pub detail: String,
    pub device_id: Option<i64>,
    pub port: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ModelRow {
    pub model: String,
    pub devices: u32,
    pub ports: u32,
    pub used: u32,
    pub versions: BTreeMap<String, u32>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Capacity {
    pub sites: Vec<SiteSummary>,
    pub models: Vec<ModelRow>,
    /// Share of edge ports in use, per site and day.
    pub trends: Vec<Trend>,
    pub vlans: Vec<VlanRow>,
}

#[derive(Debug, Clone, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct VlanRow {
    pub id: u16,
    pub names: Vec<String>,
    pub devices: u32,
    pub ports: u32,
}

/// Only the digits of something that looks like a MAC address, however it is written.
fn mac_digits(text: &str) -> Option<String> {
    let digits: String =
        text.chars().filter(|c| !matches!(c, ':' | '-' | '.')).collect::<String>().to_lowercase();
    let separated = digits.len() < text.len();
    let hex = digits.chars().all(|c| c.is_ascii_hexdigit());
    (hex && (digits.len() == 12
        || (separated && digits.len() >= 6 && text.parse::<std::net::Ipv4Addr>().is_err())))
    .then_some(digits)
}

impl Engine {
    pub fn device_detail(&self, id: i64) -> Result<DeviceDetail> {
        let record = self.estate().get(id)?;
        let policy = self.policy();
        let (since, versions): (HashMap<String, Moment>, u32) = self.store.with(|c| {
            let mut q =
                c.prepare_cached("SELECT rule, first_seen FROM findings WHERE device_id = ?1")?;
            let since =
                q.query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
            Ok((
                since,
                c.query_row("SELECT COUNT(*) FROM configs WHERE device_id = ?1", [id], |r| {
                    r.get(0)
                })?,
            ))
        })?;
        let stale = self.settings().guard.stale_after_hours;
        let mut out = DeviceDetail {
            data: record.freshness(stale, Moment::now()),
            device: record.device.clone(),
            collected_at: None,
            facts: None,
            coverage: BTreeMap::new(),
            score: None,
            ports: 0,
            used: 0,
            reclaimable: 0,
            parked: 0,
            poe_watts: 0.0,
            findings: Vec::new(),
            issues: Vec::new(),
            config_id: None,
            config_versions: versions,
        };
        let Some(view) = &record.view else { return Ok(out) };
        out.collected_at = Some(view.collected_at);
        out.facts = Some(view.facts.clone());
        out.coverage.clone_from(&view.coverage);
        out.score = view.score;
        out.config_id = view.config_id;
        for p in &view.ports {
            out.poe_watts += p.facts.poe.as_ref().map_or(0.0, |w| w.watts);
            out.issues.extend(
                p.issues.iter().map(|i| PortIssue { port: p.facts.name.short(), issue: i.clone() }),
            );
            if p.role.is_edge() {
                out.ports += 1;
                out.used += u32::from(p.facts.status == PortStatus::Connected);
                out.reclaimable += u32::from(p.reclaim == Reclaim::Ready);
                out.parked += u32::from(p.reclaim == Reclaim::Parked);
            }
        }
        out.issues.sort_by_key(|i| std::cmp::Reverse(i.issue.severity));
        out.findings = view
            .results
            .iter()
            .map(|r| {
                let c = &policy.rules[usize::from(r.rule)];
                Finding {
                    rule: c.rule.id.clone(),
                    title: c.rule.title.clone(),
                    pack_name: policy.packs[c.pack].name.clone(),
                    severity: c.rule.severity,
                    scope: c.rule.scope,
                    fail: r.fail,
                    pass: r.pass,
                    waived: r.waived,
                    unknown: r.unknown,
                    since: since.get(&c.rule.id).copied().filter(|_| r.fail > 0),
                    fixable: !c.rule.fix.is_empty(),
                }
            })
            .collect();
        out.findings.sort_by(|a, b| {
            (b.fail > 0, b.severity, b.fail)
                .cmp(&(a.fail > 0, a.severity, a.fail))
                .then_with(|| a.title.cmp(&b.title))
        });
        Ok(out)
    }

    pub fn port_detail(&self, device: i64, port: &str) -> Result<PortDetail> {
        let name = IfName::parse(port).ok_or_else(|| Error::missing("port"))?;
        let record = self.estate().get(device)?;
        let evidence = self.evidence_for(device)?;
        let view = evidence.view.clone();
        let p = view
            .ports
            .iter()
            .find(|p| p.facts.name == name)
            .ok_or_else(|| Error::missing("port"))?;
        let (mut facts, _) = evidence.port(&name).ok_or_else(|| Error::missing("port"))?;
        let long = name.to_string();
        let now = Moment::now();
        let exceptions: Vec<Exception> = self
            .exceptions()
            .iter()
            .filter(|e| {
                e.expires_at > now
                    && e.device_id.is_none_or(|d| d == device)
                    && e.port.as_deref().is_none_or(|x| x == long)
                    && (e.rule != KEEP_PORT || e.port.is_some())
            })
            .cloned()
            .collect();
        let policy = self.policy();
        let mut rules: Vec<PortRule> = policy
            .rules
            .iter()
            .filter(|r| r.rule.scope == Scope::Port)
            .filter_map(|r| {
                let explanation = evidence.explain(r, Some(&name))?;
                (explanation.outcome != Outcome::NotApplicable).then(|| PortRule {
                    title: r.rule.title.clone(),
                    pack_name: policy.packs[r.pack].name.clone(),
                    severity: r.rule.severity,
                    waived: explanation.outcome == Outcome::Fail
                        && exceptions.iter().any(|e| e.rule == r.rule.id),
                    fixable: !r.rule.fix.is_empty(),
                    explanation,
                })
            })
            .collect();
        let order = |r: &PortRule| {
            (r.explanation.outcome != Outcome::Fail || r.waived, std::cmp::Reverse(r.severity))
        };
        rules.sort_by(|a, b| order(a).cmp(&order(b)).then_with(|| a.title.cmp(&b.title)));
        let seen = self.store.with(|c| {
            let mut q =
                c.prepare_cached("SELECT seen FROM sightings WHERE device_id = ?1 AND port = ?2")?;
            let text: Option<String> =
                q.query_map(params![device, long], |r| r.get(0))?.next().transpose()?;
            Ok(text.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default())
        })?;
        for l in &mut facts.config {
            l.text = redact::line(&l.text).into_owned();
        }
        Ok(PortDetail {
            device_id: device,
            hostname: record.device.hostname.clone(),
            site: record.device.site.clone(),
            lab: record.device.lab,
            collected_at: view.collected_at,
            port: name.short(),
            facts,
            role: p.role,
            role_reasons: p.role_reasons.clone(),
            idle: p.idle.clone(),
            issues: p.issues.clone(),
            guards: p.guards.clone(),
            reclaim: p.reclaim,
            identity: p.identity,
            seen,
            rules,
            exceptions,
        })
    }

    /// Find devices, sites, ports and endpoints from one search box.
    pub fn find(&self, text: &str, limit: usize) -> Vec<Hit> {
        let text = text.trim();
        if text.is_empty() {
            return Vec::new();
        }
        let lower = text.to_lowercase();
        let has = |t: &str| t.to_lowercase().contains(&lower);
        let estate = self.estate();
        let mut out: Vec<(u8, Hit)> = Vec::new();

        if let Some(mac) = mac_digits(text) {
            for r in estate.devices.values() {
                for p in r.view.iter().flat_map(|v| &v.ports) {
                    let Some(m) = p
                        .facts
                        .macs
                        .iter()
                        .find(|m| mac_digits(&m.mac).is_some_and(|d| d.contains(&mac)))
                    else {
                        continue;
                    };
                    // Every switch on the way knows the address. The edge port is where it is.
                    let rank = if p.role.is_edge() { 0 } else { 3 };
                    let vlan = m.vlan.map(|v| format!(", VLAN {v}")).unwrap_or_default();
                    let place =
                        if p.role.is_edge() { "connected here" } else { "seen through this port" };
                    out.push((rank, port_hit(&r.device, p, format!("{} {place}{vlan}", m.mac))));
                }
            }
        }
        let mut sites: BTreeMap<&str, u32> = BTreeMap::new();
        for r in estate.devices.values() {
            let d = &r.device;
            if has(&d.site) {
                *sites.entry(&d.site).or_default() += 1;
            }
            let exact = d.hostname.eq_ignore_ascii_case(text) || d.address == text;
            let known = [&d.model, &d.serial].into_iter().flatten().any(|t| has(t));
            if exact
                || has(&d.hostname)
                || has(&d.address)
                || known
                || d.tags.iter().any(|t| has(t))
            {
                let detail = [d.address.as_str(), &d.site, d.model.as_deref().unwrap_or("")];
                let detail = detail
                    .iter()
                    .filter(|t| !t.is_empty())
                    .copied()
                    .collect::<Vec<_>>()
                    .join(" · ");
                out.push((
                    if exact { 0 } else { 1 },
                    Hit {
                        kind: HitKind::Device,
                        title: d.hostname.clone(),
                        detail,
                        device_id: Some(d.id),
                        port: None,
                    },
                ));
            }
            for p in r.view.iter().flat_map(|v| &v.ports) {
                let neighbor = p
                    .facts
                    .neighbors
                    .iter()
                    .find(|n| has(&n.name) || n.address.as_deref() == Some(text));
                if let Some(n) = neighbor {
                    out.push((2, port_hit(d, p, format!("Connects to {}", n.name))));
                } else if let Some(text) = p.facts.description.as_deref().filter(|t| has(t)) {
                    out.push((3, port_hit(d, p, text.to_string())));
                }
            }
        }
        for (site, n) in sites {
            let hit = Hit {
                kind: HitKind::Site,
                title: site.into(),
                detail: format!("{n} devices"),
                device_id: None,
                port: None,
            };
            out.push((1, hit));
        }
        out.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.title.cmp(&b.1.title)));
        out.truncate(limit.clamp(1, 100));
        out.into_iter().map(|(_, h)| h).collect()
    }

    /// Daily values of one metric. `scope` is a site, or empty for everything.
    pub fn trend(&self, scope: &str, name: &str, days: u32) -> Result<Vec<TrendPoint>> {
        let from = Moment::now().local_day() - time::days(days.into());
        self.store.with(|c| {
            let mut q = c.prepare_cached(
                "SELECT day, value, simulated FROM metrics WHERE scope = ?1 AND name = ?2 AND day >= ?3 ORDER BY day",
            )?;
            let rows = q.query_map(params![scope, name, from], |r| {
                Ok(TrendPoint { day: r.get(0)?, value: r.get(1)?, simulated: r.get(2)? })
            })?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
    }

    pub fn overview(&self) -> Result<Overview> {
        let now = Moment::now();
        let mut o = self.estate().overview(&self.policy(), &self.settings(), now);
        o.attention.extend(self.sources()?.iter().filter_map(|s| concern(s, now)));
        o.attention = most_urgent(o.attention);
        for name in ["used", "score", "identity", "watts"] {
            o.trends.push(Trend { name: name.into(), points: self.trend("", name, 120)? });
        }
        self.add_forecasts(&mut o.sites)?;
        Ok(o)
    }

    fn add_forecasts(&self, sites: &mut [SiteSummary]) -> Result<()> {
        for s in sites {
            let points: Vec<(f64, f64)> = self
                .trend(&s.site, "used", 180)?
                .iter()
                .map(|p| (day_number(p.day), p.value))
                .collect();
            s.forecast = forecast(&points);
        }
        Ok(())
    }

    pub fn capacity(&self) -> Result<Capacity> {
        let estate = self.estate();
        let mut sites = estate.sites();
        self.add_forecasts(&mut sites)?;
        let trends = sites
            .iter()
            .map(|s| Ok(Trend { name: s.site.clone(), points: self.trend(&s.site, "used", 180)? }))
            .collect::<Result<Vec<_>>>()?;
        let mut models: BTreeMap<String, ModelRow> = BTreeMap::new();
        let mut vlans: BTreeMap<u16, VlanRow> = BTreeMap::new();
        for r in estate.devices.values() {
            let model = r.device.model.clone().unwrap_or_else(|| "Unknown".into());
            let row = models
                .entry(model.clone())
                .or_insert_with(|| ModelRow { model, ..ModelRow::default() });
            row.devices += 1;
            *row.versions
                .entry(r.device.version.clone().unwrap_or_else(|| "unknown".into()))
                .or_default() += 1;
            let Some(view) = &r.view else { continue };
            for v in &view.facts.vlans {
                let row =
                    vlans.entry(v.id).or_insert_with(|| VlanRow { id: v.id, ..VlanRow::default() });
                row.devices += 1;
                if !v.name.is_empty() && !row.names.contains(&v.name) {
                    row.names.push(v.name.clone());
                }
            }
            for p in view.ports.iter().filter(|p| p.role.is_edge()) {
                row.ports += 1;
                row.used += u32::from(p.facts.status == PortStatus::Connected);
                // A phone's VLAN is in use as much as the one of the computer behind it.
                let voice = p.facts.voice_vlan.filter(|v| Some(*v) != p.facts.access_vlan);
                for v in p.facts.access_vlan.into_iter().chain(voice) {
                    vlans
                        .entry(v)
                        .or_insert_with(|| VlanRow { id: v, ..VlanRow::default() })
                        .ports += 1;
                }
            }
        }
        Ok(Capacity {
            sites,
            models: models.into_values().collect(),
            trends,
            vlans: vlans.into_values().collect(),
        })
    }
}

/// What is wrong with a source, or soon will be. Without it PRISM would miss new switches in silence.
fn concern(s: &Source, now: Moment) -> Option<Attention> {
    let (severity, title, detail) = match (&s.last_error, s.confirm_by) {
        (Some(e), _) => {
            (Severity::High, format!("{} could not be synchronized", s.name), e.message.clone())
        }
        (None, Some(until)) => {
            let days = (until - now).as_hours() / 24;
            let title = match days {
                _ if until <= now => format!("The trust in {} has ended", s.name),
                0 => format!("The trust in {} ends today", s.name),
                1 => format!("The trust in {} ends in 1 day", s.name),
                _ => format!("The trust in {} ends in {days} days", s.name),
            };
            let todo = "Compare its certificate once more, and confirm it for another year.";
            (Severity::Medium, title, todo.to_string())
        }
        (None, None) => return None,
    };
    Some(Attention {
        id: format!("source-{}", s.id),
        severity,
        title,
        detail,
        count: s.devices,
        page: "sources".into(),
        query: String::new(),
    })
}

fn day_number(day: Day) -> f64 {
    day.duration_since(Day::constant(1970, 1, 1)).as_hours() as f64 / 24.0
}

fn port_hit(d: &Device, p: &crate::estate::Port, detail: String) -> Hit {
    let short = p.facts.name.short();
    Hit {
        kind: HitKind::Port,
        title: format!("{} {short}", d.hostname),
        detail,
        device_id: Some(d.id),
        port: Some(short),
    }
}

#[cfg(test)]
mod tests {
    use super::mac_digits;

    #[test]
    fn a_mac_address_is_recognized_however_it_is_written() {
        for text in ["00:11:22:aa:bb:cc", "0011.22aa.bbcc", "00-11-22-AA-BB-CC", "001122aabbcc"] {
            assert_eq!(mac_digits(text).as_deref(), Some("001122aabbcc"), "{text}");
        }
        assert_eq!(mac_digits("0011.22aa").as_deref(), Some("001122aa"));
        for text in ["10.20.30.40", "HQ-ASW01", "facade", "1/0/12"] {
            assert_eq!(mac_digits(text), None, "{text}");
        }
    }
}
