//! Plans and who may run them.
//!
//! A plan is fixed when it is made. Its hash covers every command, the way back and
//! the state it was made against, and an approval is a signature over that hash. So
//! nothing can change between what someone approved and what is sent.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use ed25519_dalek::{Signer, SigningKey};
use prism_core::change::{
    self, DevicePlan, Intent, PlanOptions, PlanRequest, Risk, RiskLevel, RiskReason, Skipped,
    Target, plan_device,
};
use prism_core::config::Config;
use prism_core::ifname::IfName;
use prism_core::model::{PortFacts, Probe, ProbeState};
use prism_core::time::{self, Moment};
use prism_core::{redact, sha256_hex};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::PoisonError;
use ts_rs::TS;
use zeroize::Zeroizing;

use crate::audit::{self, Entry, verify_signature};
use crate::error::{Code, Error, Result};
use crate::estate::{Device, PortRef, parse_query};
use crate::store::{pack, unpack};
use crate::vault::{Kdf, MIN_PASSPHRASE, open_with, seal_with};
use crate::{Engine, Event};

pub(crate) const LIVE: &str = "live-access";
const MAX_COMMANDS: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum PlanState {
    Draft,
    Approved,
    Running,
    /// Every device was changed and verified.
    Completed,
    /// Stopped because a device could not be changed or verified.
    Failed,
    Cancelled,
    /// PRISM closed while it was running.
    Interrupted,
}

impl PlanState {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Approved => "approved",
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Interrupted => "interrupted",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PortKey {
    pub device_id: i64,
    pub port: String,
}

/// When a plan may run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(rename = "ChangeWindow")]
pub struct Window {
    pub from: Moment,
    pub until: Moment,
    /// Start by itself when the window opens, if it is approved by then.
    #[serde(default)]
    pub automatic: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(optional_fields = nullable)]
pub struct PlanInput {
    pub title: String,
    /// Why this change is needed. Approvers and auditors read it.
    pub reason: String,
    #[serde(default)]
    pub ticket: String,
    pub intent: Intent,
    #[serde(default)]
    pub options: PlanOptions,
    #[serde(default)]
    pub ports: Vec<PortKey>,
    /// Whole devices, for device-wide intents.
    #[serde(default)]
    pub devices: Vec<i64>,
    /// Every port that matches this search.
    #[serde(default)]
    pub query: Option<String>,
    #[serde(default)]
    pub window: Option<Window>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PlanDevice {
    pub device_id: i64,
    pub hostname: String,
    pub address: String,
    /// Where PRISM connects to, which is what gets approved.
    pub endpoint: String,
    pub site: String,
    /// Ports that were selected, before guards.
    pub selected: Vec<String>,
    /// 0 is the canary.
    pub wave: u32,
    pub plan: DevicePlan,
}

/// The part of a plan that never changes once made.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PlanBody {
    pub input: PlanInput,
    pub hash: String,
    pub created_by: String,
    pub created_at: Moment,
    /// The date written into descriptions.
    pub today: String,
    /// Only simulated devices.
    pub lab: bool,
    pub risk: Risk,
    pub devices: Vec<PlanDevice>,
    /// Devices that were asked for and are not part of the plan, with the reason.
    pub excluded: Vec<Skipped>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Approval {
    pub approver: String,
    pub at: Moment,
    pub expires_at: Moment,
    /// Missing only for lab plans, which their author may approve.
    pub public_key: Option<String>,
    pub signature: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum Trial {
    Passed,
    Failed,
    /// The simulator does not know one of the commands, which says nothing about the device.
    Inconclusive,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Rehearsed {
    pub device_id: i64,
    pub hostname: String,
    pub outcome: Trial,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Rehearsal {
    pub at: Moment,
    pub devices: Vec<Rehearsed>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PlanStatus {
    pub state: PlanState,
    pub approval: Option<Approval>,
    pub rehearsal: Option<Rehearsal>,
    pub started_by: Option<String>,
    pub started_at: Option<Moment>,
    pub finished_at: Option<Moment>,
    pub job: Option<i64>,
    pub message: Option<String>,
    /// The plan that took this one back.
    pub undone_by: Option<i64>,
}

/// How a device came out of a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum RunState {
    Waiting,
    Running,
    /// Changed, and confirmed by reading it back over a new session.
    Verified,
    /// Stopped before anything was sent.
    Unchanged,
    /// Changed, then put back the way it was.
    RolledBack,
    /// Changed, and could not be put back. A person has to look.
    Stranded,
    /// PRISM closed in the middle of it.
    Unknown,
}

impl RunState {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Running => "running",
            Self::Verified => "verified",
            Self::Unchanged => "unchanged",
            Self::RolledBack => "rolled-back",
            Self::Stranded => "stranded",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum StepKind {
    Connect,
    Check,
    Configure,
    Verify,
    Save,
    RollBack,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    pub kind: StepKind,
    pub at: Moment,
    pub millis: u32,
    pub ok: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DeviceRun {
    pub device_id: i64,
    pub state: RunState,
    pub steps: Vec<Step>,
    pub error: Option<Error>,
    pub notes: Vec<String>,
    /// Stored configurations from right before and right after.
    pub before: Option<i64>,
    pub after: Option<i64>,
}

impl DeviceRun {
    pub(crate) fn new(device_id: i64, state: RunState) -> Self {
        Self {
            device_id,
            state,
            steps: Vec::new(),
            error: None,
            notes: Vec::new(),
            before: None,
            after: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub id: i64,
    #[serde(flatten)]
    pub body: PlanBody,
    #[serde(flatten)]
    pub status: PlanStatus,
    pub runs: Vec<DeviceRun>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PlanSummary {
    #[serde(default)]
    pub id: i64,
    pub title: String,
    pub kind: String,
    pub ticket: String,
    pub lab: bool,
    pub risk: RiskLevel,
    pub devices: u32,
    pub ports: u32,
    pub created_by: String,
    pub created_at: Moment,
    pub window: Option<Window>,
    /// Something is missing or in the way, so nobody can approve it as it is.
    #[serde(default)]
    pub stuck: bool,
    #[serde(default = "draft")]
    pub state: PlanState,
    #[serde(default)]
    pub finished_at: Option<Moment>,
    #[serde(default)]
    pub message: Option<String>,
    /// Devices by outcome.
    #[serde(default)]
    pub outcome: BTreeMap<String, u32>,
}

fn draft() -> PlanState {
    PlanState::Draft
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Approver {
    pub id: i64,
    pub name: String,
    pub public_key: String,
    /// The private key is somewhere else, and approvals arrive as codes.
    pub external: bool,
    pub created_at: Moment,
    pub revoked_at: Option<Moment>,
}

/// Permission to change real devices. Off unless someone turned it on, and never for long.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LiveAccess {
    pub by: String,
    pub reason: String,
    pub since: Moment,
    pub until: Moment,
}

/// What an approver signs.
pub fn approval_message(plan: i64, hash: &str, expires_at: Moment) -> String {
    format!("prism/approval/v1\nplan {plan}\nhash {hash}\nexpires {expires_at}\n")
}

/// An approval made on another computer, as text that survives a chat window.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalCode {
    pub plan: i64,
    pub hash: String,
    pub expires_at: Moment,
    pub public_key: String,
    pub signature: String,
}

impl ApprovalCode {
    pub fn sign(key: &SigningKey, plan: i64, hash: &str, expires_at: Moment) -> Self {
        let signature = key.sign(approval_message(plan, hash, expires_at).as_bytes());
        Self {
            plan,
            hash: hash.into(),
            expires_at,
            public_key: B64.encode(key.verifying_key().to_bytes()),
            signature: B64.encode(signature.to_bytes()),
        }
    }
    pub fn encode(&self) -> Result<String> {
        Ok(format!("PRISM-APPROVAL-{}", B64.encode(serde_json::to_vec(self)?)))
    }
    pub fn decode(text: &str) -> Result<Self> {
        let bad = || {
            Error::invalid(
                "This is not an approval code. Paste all of it, starting with PRISM-APPROVAL.",
            )
        };
        let compact: String = text.split_whitespace().collect();
        let raw = B64
            .decode(compact.strip_prefix("PRISM-APPROVAL-").ok_or_else(bad)?)
            .map_err(|_| bad())?;
        serde_json::from_slice(&raw).map_err(|_| bad())
    }
}

/// Identity of a plan: everything in it, from who asked for it to the last command and
/// where that goes. Approvals are bound to it, so nothing an approver saw can change later.
pub fn hash_of(body: &PlanBody) -> Result<String> {
    let body = PlanBody { hash: String::new(), ..body.clone() };
    Ok(sha256_hex(serde_json::to_string(&body)?.as_bytes()))
}

fn kind_of(intent: &Intent) -> &'static str {
    match intent {
        Intent::Park { .. } => "park",
        Intent::Enable => "enable",
        Intent::Configure { .. } => "configure",
        Intent::Remediate { .. } => "remediate",
        Intent::Custom { .. } => "custom",
        Intent::Restore { .. } => "restore",
        Intent::Undo { .. } => "undo",
    }
}

fn check_vlan(v: Option<u16>, zero: bool) -> Result<()> {
    match v {
        Some(0) if zero => Ok(()),
        Some(v) if !(1..=4094).contains(&v) || (1002..=1005).contains(&v) => {
            Err(Error::invalid(format!("{v} is not a usable VLAN number.")))
        }
        _ => Ok(()),
    }
}

fn check_input(input: &PlanInput) -> Result<PlanInput> {
    let line = |what: &str, text: &str, max: usize, required: bool| {
        let text = text.trim();
        if required && text.is_empty() {
            return Err(Error::invalid(format!("Enter a {what}.")));
        }
        if text.chars().count() > max || text.contains(|c: char| c.is_control() && c != '\n') {
            return Err(Error::invalid(format!(
                "The {what} is too long or contains control characters."
            )));
        }
        Ok(text.to_string())
    };
    let input = PlanInput {
        title: line("title", &input.title, 120, true)?,
        reason: line("reason", &input.reason, 2000, true)?,
        ticket: line("ticket", &input.ticket, 80, false)?,
        ..input.clone()
    };
    match &input.intent {
        Intent::Park { vlan, note } => {
            check_vlan(*vlan, false)?;
            line("note", note, 80, false)?;
        }
        Intent::Configure { settings } => {
            check_vlan(settings.access_vlan, false)?;
            check_vlan(settings.voice_vlan, true)?;
        }
        Intent::Custom { commands, .. } => {
            if commands.len() > MAX_COMMANDS {
                return Err(Error::invalid(format!(
                    "One plan can hold up to {MAX_COMMANDS} commands per device."
                )));
            }
            if let Some(c) =
                commands.iter().find(|c| c.chars().count() > 500 || c.contains(char::is_control))
            {
                let start: String = c.chars().take(40).collect();
                return Err(Error::invalid(format!(
                    "\"{start}…\" is too long or contains control characters."
                )));
            }
        }
        _ => {}
    }
    if let Some(w) = &input.window
        && (w.until <= w.from || w.until <= Moment::now() || w.until - w.from > time::days(7))
    {
        return Err(Error::invalid(
            "The change window must end after it starts, in the future, and last at most a week.",
        ));
    }
    Ok(input)
}

fn plan_missing() -> Error {
    Error::missing("plan")
}

pub(crate) fn save_status(c: &Connection, id: i64, status: &PlanStatus) -> Result<()> {
    c.execute(
        "UPDATE plans SET state = ?2, status = ?3 WHERE id = ?1",
        params![id, status.state.as_str(), serde_json::to_string(status)?],
    )?;
    Ok(())
}

pub(crate) fn load_status(c: &Connection, id: i64) -> Result<PlanStatus> {
    let text: String = c
        .query_row("SELECT status FROM plans WHERE id = ?1", [id], |r| r.get(0))
        .optional()?
        .ok_or_else(plan_missing)?;
    Ok(serde_json::from_str(&text)?)
}

impl Engine {
    // ─────────────────────────────── planning ───────────────────────────────

    /// Plan one device from what is known about it right now.
    pub(crate) fn plan_one(
        &self,
        id: i64,
        input: &PlanInput,
        selected: &BTreeSet<IfName>,
        today: &str,
    ) -> Result<DevicePlan> {
        let record = self.estate().get(id)?;
        let view =
            record.view.as_ref().ok_or_else(|| Error::invalid("It has not been read yet"))?;
        if view.coverage.get(&Probe::RunningConfig) != Some(&ProbeState::Observed) {
            return Err(Error::invalid("Its running configuration could not be read"));
        }
        let (_, config) = self
            .latest_config(id)?
            .ok_or_else(|| Error::invalid("Its configuration is not stored"))?;
        let facts: Vec<PortFacts> = view
            .ports
            .iter()
            .map(|p| PortFacts {
                config: config.effective_interface(&p.facts.name),
                ..p.facts.clone()
            })
            .collect();
        let targets: Vec<Target> = facts
            .iter()
            .zip(&view.ports)
            .map(|(facts, p)| Target { facts, role: p.role, guards: &p.guards })
            .collect();
        let restore = match &input.intent {
            Intent::Restore { version, .. } => {
                let (owner, text) = self.config_version(*version)?;
                if owner != id {
                    return Err(Error::invalid("That configuration belongs to another device"));
                }
                Some(Config::parse(&text, view.facts.os))
            }
            _ => None,
        };
        let undo = match &input.intent {
            Intent::Undo { plan } => self
                .load_plan(*plan)?
                .body
                .devices
                .into_iter()
                .find(|d| d.device_id == id)
                .map(|d| d.plan.rollback),
            _ => None,
        };
        let (policy, settings) = (self.policy(), self.settings());
        Ok(plan_device(&PlanRequest {
            intent: &input.intent,
            options: input.options,
            os: view.facts.os,
            address: &record.device.address,
            config: &config,
            all_ports: &targets,
            selected,
            engine: &policy,
            params: &settings.parameters,
            restore: restore.as_ref(),
            undo: undo.as_deref(),
            today,
        }))
    }

    fn select(&self, input: &PlanInput) -> Result<BTreeMap<i64, BTreeSet<IfName>>> {
        let mut out: BTreeMap<i64, BTreeSet<IfName>> = BTreeMap::new();
        for id in &input.devices {
            out.entry(*id).or_default();
        }
        for p in &input.ports {
            let name = IfName::parse(&p.port)
                .ok_or_else(|| Error::invalid(format!("\"{}\" is not a port.", p.port)))?;
            out.entry(p.device_id).or_default().insert(name);
        }
        let (estate, policy) = (self.estate(), self.policy());
        if let Some(q) = &input.query {
            let q = parse_query::<PortRef>(q)?;
            for p in estate.select(&q, &policy) {
                out.entry(p.device.id).or_default().insert(p.port.facts.name.clone());
            }
        }
        // Remediating whole devices means every port on them that fails.
        if let Intent::Remediate { rules } = &input.intent
            && input.ports.is_empty()
            && input.query.is_none()
        {
            for (id, ports) in &mut out {
                let Some(view) = estate.get(*id)?.view.clone() else { continue };
                let failing = view.ports.iter().filter(|p| {
                    p.failing.iter().any(|&i| rules.contains(&policy.rules[usize::from(i)].rule.id))
                });
                ports.extend(failing.map(|p| p.facts.name.clone()));
            }
        }
        Ok(out)
    }

    /// Work out a change without sending anything.
    pub fn create_plan(&self, input: &PlanInput) -> Result<Plan> {
        let input = check_input(input)?;
        let settings = self.settings();
        if settings.changes.require_ticket && input.ticket.is_empty() {
            return Err(Error::invalid(
                "Enter a ticket number. Settings require one for every change.",
            ));
        }
        let selection = self.select(&input)?;
        if selection.is_empty() {
            return Err(Error::invalid("Select at least one device or port."));
        }
        if selection.len() > settings.changes.max_devices as usize {
            return Err(Error::invalid(format!(
                "This would touch {} devices, and one plan may touch {}.",
                selection.len(),
                settings.changes.max_devices
            ))
            .hint("Split it by site, or raise the limit in Settings."));
        }
        let now = Moment::now();
        let today = now.local_day().to_string();
        let stale = time::hours(settings.guard.stale_after_hours.into());

        let mut devices = Vec::new();
        let mut excluded = Vec::new();
        let mut lab = true;
        let mut reached = HashSet::new();
        for (id, ports) in selection {
            let record = self.estate().get(id)?;
            let d = &record.device;
            let endpoint = d.endpoint().to_string();
            let mut exclude =
                |reason: String| excluded.push(Skipped { target: d.hostname.clone(), reason });
            if reached.contains(&endpoint) {
                exclude(format!("{} lists a switch that is in this plan already", d.source));
                continue;
            }
            if let Some(v) = &record.view
                && now - v.collected_at > stale
            {
                exclude(format!(
                    "Last read {} hours ago. Read it again first",
                    (now - v.collected_at).as_hours()
                ));
                continue;
            }
            let plan = match self.plan_one(id, &input, &ports, &today) {
                Ok(p) => p,
                Err(e) => {
                    exclude(e.message);
                    continue;
                }
            };
            if plan.is_noop() && !plan.is_stuck() {
                exclude(match plan.skipped.as_slice() {
                    [] => "Already the way this plan wants it".to_string(),
                    [one] => format!("{}: {}", one.target, one.reason),
                    many => {
                        format!(
                            "All {} ports are left alone, for example {}: {}",
                            many.len(),
                            many[0].target,
                            many[0].reason
                        )
                    }
                });
                continue;
            }
            lab &= d.lab;
            reached.insert(endpoint.clone());
            devices.push(PlanDevice {
                device_id: id,
                hostname: d.hostname.clone(),
                address: d.address.clone(),
                endpoint,
                site: d.site.clone(),
                selected: ports.iter().map(IfName::to_string).collect(),
                wave: 0,
                plan,
            });
        }
        if devices.is_empty() {
            let why: Vec<String> =
                excluded.iter().take(3).map(|s| format!("{}: {}", s.target, s.reason)).collect();
            return Err(Error::invalid("There is nothing to change.")
                .detail(why.join("\n"))
                .hint(why.join(". ")));
        }
        let order: Vec<(i64, u32)> =
            devices.iter().map(|d| (d.device_id, d.plan.risk.score)).collect();
        for (n, wave) in change::waves(&order).iter().enumerate() {
            for d in devices.iter_mut().filter(|d| wave.contains(&d.device_id)) {
                d.wave = n as u32;
            }
        }
        devices.sort_by(|a, b| (a.wave, &a.hostname).cmp(&(b.wave, &b.hostname)));
        let mut body = PlanBody {
            hash: String::new(),
            created_by: self.actor.clone(),
            created_at: now,
            today,
            lab,
            risk: overall_risk(&devices),
            devices,
            excluded,
            input,
        };
        body.hash = hash_of(&body)?;
        let id = self.insert_plan(&body)?;
        self.emit(Event::Plan { id });
        self.load_plan(id)
    }

    fn insert_plan(&self, body: &PlanBody) -> Result<i64> {
        let summary = PlanSummary {
            id: 0,
            title: body.input.title.clone(),
            kind: kind_of(&body.input.intent).into(),
            ticket: body.input.ticket.clone(),
            lab: body.lab,
            risk: body.risk.level,
            devices: body.devices.len() as u32,
            ports: body.devices.iter().map(|d| d.plan.ports.len() as u32).sum(),
            created_by: body.created_by.clone(),
            created_at: body.created_at,
            window: body.input.window.clone(),
            stuck: body.devices.iter().any(|d| d.plan.is_stuck()),
            state: PlanState::Draft,
            finished_at: None,
            message: None,
            outcome: BTreeMap::new(),
        };
        let status = PlanStatus {
            state: PlanState::Draft,
            approval: None,
            rehearsal: None,
            started_by: None,
            started_at: None,
            finished_at: None,
            job: None,
            message: None,
            undone_by: None,
        };
        self.store.tx(|t| {
            t.execute(
                "INSERT INTO plans(state, summary, status, sealed) VALUES ('draft', ?1, ?2, x'')",
                params![serde_json::to_string(&summary)?, serde_json::to_string(&status)?],
            )?;
            let id = t.last_insert_rowid();
            let sealed = self.vault.seal(&format!("plan:{id}"), &pack(body)?)?;
            t.execute("UPDATE plans SET sealed = ?2 WHERE id = ?1", params![id, sealed])?;
            self.audit.append_in(
                t,
                &self.actor,
                "plan.create",
                &body.input.title,
                &json!({ "plan": id, "kind": summary.kind, "devices": summary.devices, "ports": summary.ports,
                         "risk": body.risk.level, "hash": body.hash, "ticket": body.input.ticket }),
            )?;
            Ok(id)
        })
    }

    /// The plan as it is stored. Commands can contain secrets: see [`Self::plan`].
    pub(crate) fn load_plan(&self, id: i64) -> Result<Plan> {
        let (sealed, status, runs) = self.store.with(|c| {
            let (sealed, status): (Vec<u8>, String) = c
                .query_row("SELECT sealed, status FROM plans WHERE id = ?1", [id], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })
                .optional()?
                .ok_or_else(plan_missing)?;
            let mut q = c.prepare_cached("SELECT body FROM plan_runs WHERE plan_id = ?1")?;
            let runs: Vec<String> = q.query_map([id], |r| r.get(0))?.collect::<Result<_, _>>()?;
            Ok((sealed, status, runs))
        })?;
        let plain = self.vault.open_sealed(&format!("plan:{id}"), &sealed)?;
        Ok(Plan {
            id,
            body: unpack(&plain)?,
            status: serde_json::from_str(&status)?,
            runs: runs.iter().map(|r| serde_json::from_str(r)).collect::<Result<_, _>>()?,
        })
    }

    /// The plan for people: secrets in commands are hidden.
    pub fn plan(&self, id: i64) -> Result<Plan> {
        let mut plan = self.load_plan(id)?;
        redact_body(&mut plan.body);
        Ok(plan)
    }

    pub fn plans(&self, limit: u32) -> Result<Vec<PlanSummary>> {
        self.store.with(|c| {
            let mut q = c.prepare_cached(
                "SELECT id, summary, status FROM plans ORDER BY id DESC LIMIT ?1",
            )?;
            let rows: Vec<(i64, String, String)> = q
                .query_map([limit.clamp(1, 1000)], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<Result<_, _>>()?;
            let mut counts: BTreeMap<i64, BTreeMap<String, u32>> = BTreeMap::new();
            let mut q = c.prepare_cached(
                "SELECT plan_id, state, COUNT(*) FROM plan_runs GROUP BY plan_id, state",
            )?;
            for row in q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))? {
                let (plan, state, n): (i64, String, u32) = row?;
                counts.entry(plan).or_default().insert(state, n);
            }
            rows.into_iter()
                .map(|(id, summary, status)| {
                    let status: PlanStatus = serde_json::from_str(&status)?;
                    Ok(PlanSummary {
                        id,
                        state: status.state,
                        finished_at: status.finished_at,
                        message: status.message,
                        outcome: counts.remove(&id).unwrap_or_default(),
                        ..serde_json::from_str(&summary)?
                    })
                })
                .collect()
        })
    }

    /// Change a plan's status inside a transaction that also writes the audit entry.
    pub(crate) fn update_plan(
        &self,
        id: i64,
        action: &str,
        detail: Value,
        f: impl FnOnce(&mut PlanStatus) -> Result<()>,
    ) -> Result<()> {
        self.store.tx(|t| {
            let mut status = load_status(t, id)?;
            f(&mut status)?;
            save_status(t, id, &status)?;
            let title: String = t.query_row(
                "SELECT json_extract(summary, '$.title') FROM plans WHERE id = ?1",
                [id],
                |r| r.get(0),
            )?;
            let mut detail = detail;
            detail["plan"] = id.into();
            self.audit.append_in(t, &self.actor, action, &title, &detail)?;
            Ok(())
        })?;
        self.emit(Event::Plan { id });
        Ok(())
    }

    /// Withdraw a plan that has not started.
    pub fn cancel_plan(&self, id: i64) -> Result<Plan> {
        self.update_plan(id, "plan.cancel", json!({}), |s| {
            if !matches!(s.state, PlanState::Draft | PlanState::Approved) {
                return Err(Error::new(
                    Code::Conflict,
                    "Only a plan that has not started can be withdrawn.",
                ));
            }
            s.state = PlanState::Cancelled;
            s.finished_at = Some(Moment::now());
            Ok(())
        })?;
        self.plan(id)
    }

    /// Make the same change again, against the devices as they are now.
    pub fn renew_plan(&self, id: i64) -> Result<Plan> {
        let old = self.load_plan(id)?;
        let new = self.create_plan(&PlanInput { window: None, ..old.body.input })?;
        if matches!(old.status.state, PlanState::Draft | PlanState::Approved) {
            self.cancel_plan(id)?;
        }
        self.plan(new.id)
    }

    /// Plan the way back from a plan that ran.
    pub fn undo_plan(&self, id: i64) -> Result<Plan> {
        let old = self.load_plan(id)?;
        if let Some(by) = old.status.undone_by {
            return Err(Error::new(
                Code::Conflict,
                format!("Plan {by} already takes this one back."),
            ));
        }
        let changed: Vec<i64> = old
            .runs
            .iter()
            .filter(|r| {
                matches!(r.state, RunState::Verified | RunState::Stranded | RunState::Unknown)
            })
            .map(|r| r.device_id)
            .collect();
        if changed.is_empty() || old.status.state == PlanState::Running {
            return Err(Error::new(
                Code::Conflict,
                "This plan left nothing behind that could be undone.",
            ));
        }
        let title: String = format!("Undo: {}", old.body.input.title).chars().take(120).collect();
        let new = self.create_plan(&PlanInput {
            title,
            reason: format!("Take back plan {id}."),
            ticket: old.body.input.ticket.clone(),
            intent: Intent::Undo { plan: id },
            options: old.body.input.options,
            ports: Vec::new(),
            devices: changed,
            query: None,
            window: None,
        })?;
        self.plan(new.id)
    }

    // ────────────────────────────── approvals ───────────────────────────────

    pub fn approvers(&self) -> Result<Vec<Approver>> {
        self.store.with(|c| {
            let mut q = c.prepare_cached(
                "SELECT id, name, public_key, length(sealed_key) = 0, created_at, revoked_at FROM approvers ORDER BY revoked_at IS NOT NULL, name",
            )?;
            let rows = q.query_map([], |r| {
                Ok(Approver {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    public_key: r.get(2)?,
                    external: r.get(3)?,
                    created_at: r.get(4)?,
                    revoked_at: r.get(5)?,
                })
            })?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
    }

    /// Add an approver: with a passphrase on this computer, or by the public key of
    /// someone who approves on their own.
    pub fn add_approver(
        &self,
        name: &str,
        passphrase: Option<&str>,
        public_key: Option<&str>,
    ) -> Result<i64> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 80 || name.contains(char::is_control) {
            return Err(Error::invalid("Enter the approver's name."));
        }
        if name.eq_ignore_ascii_case(&self.actor) {
            return Err(Error::invalid("You cannot approve your own changes. Add a colleague."));
        }
        let id = self.store.tx(|t| {
            t.execute(
                "INSERT INTO approvers(name, public_key, kdf, sealed_key, created_at) VALUES (?1, '', '{}', x'', ?2)",
                params![name, Moment::now()],
            )?;
            let id = t.last_insert_rowid();
            let (public, kdf, sealed) = match (passphrase, public_key) {
                (_, Some(key)) => {
                    let raw: Option<[u8; 32]> = B64.decode(key.trim()).ok().and_then(|k| k.try_into().ok());
                    let raw = raw
                        .filter(|k| ed25519_dalek::VerifyingKey::from_bytes(k).is_ok())
                        .ok_or_else(|| Error::invalid("This is not a PRISM public key."))?;
                    (B64.encode(raw), "{}".to_string(), Vec::new())
                }
                (Some(p), None) => {
                    if p.chars().count() < MIN_PASSPHRASE {
                        return Err(Error::invalid(format!("Use at least {MIN_PASSPHRASE} characters.")));
                    }
                    let mut seed = Zeroizing::new([0u8; 32]);
                    rand::fill(seed.as_mut_slice());
                    let kdf = Kdf::fresh();
                    let sealed = seal_with(&*kdf.derive(p)?, &format!("approver:{id}"), seed.as_slice())?;
                    let public = SigningKey::from_bytes(&seed).verifying_key().to_bytes();
                    (B64.encode(public), serde_json::to_string(&kdf)?, sealed)
                }
                (None, None) => return Err(Error::invalid("Enter a passphrase or a public key.")),
            };
            t.execute(
                "UPDATE approvers SET public_key = ?2, kdf = ?3, sealed_key = ?4 WHERE id = ?1",
                params![id, public, kdf, sealed],
            )?;
            self.audit.append_in(t, &self.actor, "approver.add", name, &json!({ "publicKey": public }))?;
            Ok(id)
        })?;
        self.changed("approvers");
        Ok(id)
    }

    pub fn revoke_approver(&self, id: i64) -> Result<()> {
        self.store.tx(|t| {
            let name: String = t
                .query_row(
                    "SELECT name FROM approvers WHERE id = ?1 AND revoked_at IS NULL",
                    [id],
                    |r| r.get(0),
                )
                .optional()?
                .ok_or_else(|| Error::missing("approver"))?;
            t.execute(
                "UPDATE approvers SET revoked_at = ?2 WHERE id = ?1",
                params![id, Moment::now()],
            )?;
            self.audit.append_in(t, &self.actor, "approver.revoke", &name, &json!({}))?;
            Ok(())
        })?;
        self.changed("approvers");
        Ok(())
    }

    /// Reasons a plan cannot be approved or run, apart from the approval itself.
    fn check_plan(&self, plan: &Plan) -> Result<()> {
        if hash_of(&plan.body)? != plan.body.hash {
            return Err(Error::denied("This plan was altered after it was made. Make a new one."));
        }
        for d in &plan.body.devices {
            if let Some(b) = d.plan.blockers.first() {
                return Err(Error::denied(format!("{}: {b}.", d.hostname)));
            }
            if !d.plan.needs.is_empty() {
                return Err(Error::invalid(format!(
                    "Settings have no value for {}.",
                    d.plan.needs.join(", ")
                ))
                .hint("Fill it in under Settings, then make the plan again."));
            }
        }
        Ok(())
    }

    fn approve_with(&self, plan: &Plan, approval: Approval) -> Result<Plan> {
        self.check_plan(plan)?;
        let detail = json!({ "approver": approval.approver, "hash": plan.body.hash, "expiresAt": approval.expires_at });
        self.update_plan(plan.id, "plan.approve", detail, |s| {
            if !matches!(s.state, PlanState::Draft | PlanState::Approved) {
                return Err(Error::new(
                    Code::Conflict,
                    "This plan is no longer waiting for approval.",
                ));
            }
            s.state = PlanState::Approved;
            s.approval = Some(approval);
            Ok(())
        })?;
        self.plan(plan.id)
    }

    /// The author may approve a plan that only touches simulated devices.
    pub fn approve_lab_plan(&self, id: i64) -> Result<Plan> {
        let plan = self.load_plan(id)?;
        if !plan.body.lab {
            return Err(Error::denied("Changes to real devices need an approver."));
        }
        let now = Moment::now();
        let approval = Approval {
            approver: self.actor.clone(),
            at: now,
            expires_at: now + time::hours(24),
            public_key: None,
            signature: None,
        };
        self.approve_with(&plan, approval)
    }

    /// Approve with the passphrase of an approver who is sitting at this computer.
    pub fn approve_plan(&self, id: i64, approver: i64, passphrase: &str) -> Result<Plan> {
        let plan = self.load_plan(id)?;
        let (name, kdf, sealed): (String, String, Vec<u8>) = self.store.with(|c| {
            c.query_row(
                "SELECT name, kdf, sealed_key FROM approvers WHERE id = ?1 AND revoked_at IS NULL",
                [approver],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?
            .ok_or_else(|| Error::missing("approver"))
        })?;
        if sealed.is_empty() {
            return Err(Error::invalid(format!(
                "{name} approves on another computer. Paste their approval code instead."
            )));
        }
        let kdf: Kdf = serde_json::from_str(&kdf)?;
        let seed = open_with(&*kdf.derive(passphrase)?, &format!("approver:{approver}"), &sealed)
            .map_err(|_| {
            self.audit_event(
                "plan.approve-refused",
                &plan.body.input.title,
                json!({ "plan": id, "approver": name }),
            );
            Error::new(Code::AuthFailed, "That passphrase is not right.")
        })?;
        let seed: Zeroizing<[u8; 32]> = Zeroizing::new(
            seed.as_slice()
                .try_into()
                .map_err(|_| Error::internal("approver key has the wrong length"))?,
        );
        let hours = self.settings().changes.approval_hours;
        let mut expires_at = Moment::now() + time::hours(hours.into());
        if let Some(w) = &plan.body.input.window {
            expires_at = expires_at.max(w.until);
        }
        let code =
            ApprovalCode::sign(&SigningKey::from_bytes(&seed), id, &plan.body.hash, expires_at);
        self.accept_approval(&plan, code)
    }

    /// Approve with a code that an approver made on their own computer.
    pub fn approve_with_code(&self, id: i64, code: &str) -> Result<Plan> {
        self.accept_approval(&self.load_plan(id)?, ApprovalCode::decode(code)?)
    }

    fn accept_approval(&self, plan: &Plan, code: ApprovalCode) -> Result<Plan> {
        if code.plan != plan.id || code.hash != plan.body.hash {
            return Err(Error::denied(
                "This approval is for a different plan, or an earlier version of it.",
            ));
        }
        let approval = Approval {
            approver: self.approver_of(&code.public_key)?,
            at: Moment::now(),
            expires_at: code.expires_at,
            public_key: Some(code.public_key),
            signature: Some(code.signature),
        };
        self.check_approval(plan, Some(&approval))?;
        self.approve_with(plan, approval)
    }

    fn approver_of(&self, public_key: &str) -> Result<String> {
        self.approvers()?
            .into_iter()
            .find(|a| a.public_key == public_key && a.revoked_at.is_none())
            .map(|a| a.name)
            .ok_or_else(|| Error::denied("This approval was not made by one of your approvers."))
    }

    fn check_approval(&self, plan: &Plan, approval: Option<&Approval>) -> Result<()> {
        let a = approval.ok_or_else(|| Error::denied("This plan has not been approved."))?;
        if a.expires_at <= Moment::now() {
            return Err(Error::denied("The approval has expired.").hint("Ask for a new one."));
        }
        match (&a.public_key, &a.signature) {
            (Some(key), Some(signature)) => {
                let name = self.approver_of(key)?;
                if name.eq_ignore_ascii_case(&plan.body.created_by)
                    || name.eq_ignore_ascii_case(&self.actor)
                {
                    return Err(Error::denied(
                        "Someone other than the author has to approve this change.",
                    ));
                }
                let message = approval_message(plan.id, &plan.body.hash, a.expires_at);
                if !verify_signature(key, message.as_bytes(), signature) {
                    return Err(Error::denied("The approval's signature is not valid."));
                }
                Ok(())
            }
            _ if plan.body.lab => Ok(()),
            _ => Err(Error::denied("Changes to real devices need an approver's signature.")),
        }
    }

    /// Everything that must hold at the moment a plan starts.
    pub(crate) fn check_runnable(&self, plan: &Plan) -> Result<()> {
        if plan.status.state != PlanState::Approved {
            return Err(Error::new(Code::Conflict, "Only an approved plan can run."));
        }
        self.check_plan(plan)?;
        self.check_approval(plan, plan.status.approval.as_ref())?;
        if let Some(w) = &plan.body.input.window {
            let now = Moment::now();
            if now < w.from {
                return Err(Error::denied("The change window has not started yet."));
            }
            if now >= w.until {
                return Err(Error::denied("The change window is over.")
                    .hint("Make the plan again with a new window."));
            }
        }
        if !plan.body.lab && self.live()?.is_none() {
            return Err(Error::denied("Changes to real devices are switched off.")
                .hint("Someone has to allow them under Settings, with a reason and an end time."));
        }
        plan.body.devices.iter().try_for_each(|d| self.target(plan, d).map(drop))
    }

    /// The switch a plan is about, provided its record still leads to the same place.
    ///
    /// A plan for simulated switches needs no second person, so for one it is not enough
    /// that a record says it is simulated: it has to lead to the simulator that runs here.
    pub(crate) fn target(&self, plan: &Plan, d: &PlanDevice) -> Result<Device> {
        let device = self
            .estate()
            .get(d.device_id)
            .map_err(|_| Error::denied(format!("{} was removed.", d.hostname)))?
            .device
            .clone();
        let endpoint = device.endpoint().to_string();
        let same = if plan.body.lab {
            let hosts = self.lab_hosts.read().unwrap_or_else(PoisonError::into_inner);
            if hosts.is_empty() {
                return Err(Error::denied("The simulated network is not running.")
                    .hint("Start it under Settings."));
            }
            device.lab && hosts.contains(&endpoint)
        } else {
            endpoint == d.endpoint
        };
        if !same || device.address != d.address {
            return Err(Error::denied(format!(
                "{} no longer leads to the switch this plan was made for.",
                d.hostname
            ))
            .hint("Somebody changed its address. Make the plan again."));
        }
        Ok(device)
    }

    // ───────────────────────────── live access ──────────────────────────────

    pub fn live(&self) -> Result<Option<LiveAccess>> {
        let live: Option<LiveAccess> =
            self.store.meta(LIVE)?.and_then(|t| serde_json::from_str(&t).ok());
        Ok(live.filter(|l| l.until > Moment::now()))
    }

    /// Allow changes to real devices for a while.
    pub fn allow_live(&self, reason: &str, hours: u32) -> Result<LiveAccess> {
        let reason = reason.trim();
        if reason.chars().count() < 5 || reason.chars().count() > 300 {
            return Err(Error::invalid("Say why, in a few words."));
        }
        if !(1..=72).contains(&hours) {
            return Err(Error::invalid("Choose between 1 and 72 hours."));
        }
        let now = Moment::now();
        let live = LiveAccess {
            by: self.actor.clone(),
            reason: reason.into(),
            since: now,
            until: now + time::hours(hours.into()),
        };
        self.store.set_meta(LIVE, &serde_json::to_string(&live)?)?;
        self.audit.append(&self.actor, "live.allow", reason, &json!({ "until": live.until }))?;
        self.changed("live");
        Ok(live)
    }

    pub fn stop_live(&self) -> Result<()> {
        self.store.set_meta(LIVE, "null")?;
        self.audit.append(&self.actor, "live.stop", "Changes to real devices", &json!({}))?;
        self.changed("live");
        Ok(())
    }

    // ─────────────────────────────── evidence ───────────────────────────────

    /// A signed account of a plan that anyone can check without PRISM's database.
    /// Before approval, it is also what an approver on another computer reviews.
    pub fn evidence(&self, id: i64) -> Result<String> {
        let stored = self.load_plan(id)?;
        let mut shown = stored.clone();
        redact_body(&mut shown.body);
        let entries = self.audit.all(&format!("\"plan\":{id}"))?;
        let mut entries: Vec<Entry> = entries
            .into_iter()
            .filter(|e| e.detail.get("plan").and_then(Value::as_i64) == Some(id))
            .collect();
        entries.reverse();
        let body = json!({
            "generatedAt": Moment::now(),
            "generatedBy": self.actor,
            // Without every command in the clear, a reader cannot recompute the plan's hash.
            "complete": shown.body == stored.body,
            "plan": shown,
            "audit": entries,
        });
        let signature =
            self.audit.sign(sha256_hex(serde_json::to_string(&body)?.as_bytes()).as_bytes())?;
        let bundle = json!({
            "format": "prism-evidence/1",
            "publicKey": self.audit.public_key()?,
            "signature": signature,
            "body": body,
        });
        self.audit_event("plan.export", &stored.body.input.title, json!({ "plan": id }));
        Ok(serde_json::to_string_pretty(&bundle)?)
    }
}

fn redact_body(body: &mut PlanBody) {
    let hide = |lines: &mut Vec<String>| {
        for l in lines {
            *l = redact::line(l).into_owned();
        }
    };
    if let Intent::Custom { commands, .. } = &mut body.input.intent {
        hide(commands);
    }
    for d in &mut body.devices {
        hide(&mut d.plan.commands);
        hide(&mut d.plan.rollback);
        hide(&mut d.plan.blockers);
        for l in d.plan.diff.sections.iter_mut().flat_map(|s| &mut s.lines) {
            l.text = redact::line(&l.text).into_owned();
        }
    }
}

/// The riskiest device decides, and size adds to it.
fn overall_risk(devices: &[PlanDevice]) -> Risk {
    let Some(worst) = devices.iter().max_by_key(|d| d.plan.risk.score) else {
        return Risk::default();
    };
    let mut reasons = worst.plan.risk.reasons.clone();
    if devices.len() > 1 {
        for r in &mut reasons {
            r.text = format!("{}: {}", worst.hostname, r.text);
        }
    }
    let points = match devices.len() {
        0..=4 => 0,
        5..=19 => 5,
        20..=99 => 12,
        _ => 20,
    };
    if points > 0 {
        reasons.push(RiskReason {
            points,
            text: format!("{} devices change in one plan", devices.len()),
        });
    }
    Risk::from_reasons(reasons)
}

// ─────────────────────────── checking evidence ──────────────────────────────

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    pub name: String,
    /// `None` when it cannot be decided from the file alone.
    pub ok: Option<bool>,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct EvidenceReport {
    pub plan: Plan,
    pub complete: bool,
    pub checks: Vec<Check>,
}

impl EvidenceReport {
    pub fn trustworthy(&self) -> bool {
        self.checks.iter().all(|c| c.ok != Some(false))
    }
}

/// Check an evidence file on its own. Needs no database, no network and no secrets.
pub fn verify_evidence(text: &str) -> Result<EvidenceReport> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Bundle {
        format: String,
        public_key: String,
        signature: String,
        body: Value,
    }
    let not_ours =
        |e: serde_json::Error| Error::invalid("This is not a PRISM evidence file.").detail(e);
    let bundle: Bundle = serde_json::from_str(text).map_err(not_ours)?;
    if bundle.format != "prism-evidence/1" {
        return Err(Error::invalid(format!(
            "This version of PRISM does not know the format {}.",
            bundle.format
        )));
    }
    let digest = sha256_hex(serde_json::to_string(&bundle.body)?.as_bytes());
    let plan: Plan = serde_json::from_value(bundle.body["plan"].clone()).map_err(not_ours)?;
    let entries: Vec<Entry> =
        serde_json::from_value(bundle.body["audit"].clone()).map_err(not_ours)?;
    let complete = bundle.body["complete"] == Value::Bool(true);

    let mut checks = Vec::new();
    let mut add = |name: &str, ok: Option<bool>, detail: String| {
        checks.push(Check { name: name.into(), ok, detail });
    };
    let signed = verify_signature(&bundle.public_key, digest.as_bytes(), &bundle.signature);
    add(
        "File",
        Some(signed),
        if signed {
            format!("Unchanged since it was signed by {}", bundle.public_key)
        } else {
            "Edited after it was signed".into()
        },
    );

    let recomputed = hash_of(&plan.body)? == plan.body.hash;
    if complete {
        add(
            "Plan",
            Some(recomputed),
            if recomputed {
                "Matches its hash, down to the last command".into()
            } else {
                "Does not match its hash".into()
            },
        );
    } else {
        add(
            "Plan",
            None,
            "Some lines contain secrets and are hidden, so the hash cannot be recomputed here"
                .into(),
        );
    }

    match &plan.status.approval {
        None => add("Approval", None, "Not approved yet".into()),
        Some(Approval {
            public_key: Some(key),
            signature: Some(signature),
            approver,
            expires_at,
            ..
        }) => {
            let message = approval_message(plan.id, &plan.body.hash, *expires_at);
            let valid = verify_signature(key, message.as_bytes(), signature);
            let in_time = plan.status.started_at.is_none_or(|t| t <= *expires_at);
            let detail = match (valid, in_time) {
                (true, true) => format!("Signed by {approver} ({key})"),
                (true, false) => {
                    format!("Signed by {approver}, but the change started after it expired")
                }
                _ => "The signature does not belong to this plan".into(),
            };
            add("Approval", Some(valid && in_time), detail);
        }
        Some(a) => add(
            "Approval",
            Some(plan.body.lab),
            format!("Approved by its author, {}, for simulated devices", a.approver),
        ),
    }

    let broken = entries
        .iter()
        .find_map(|e| audit::check_entry(e, &bundle.public_key).map(|why| (e.seq, why)));
    add(
        "Audit entries",
        Some(broken.is_none()),
        match broken {
            None => format!("{} entries, each with a valid hash and signature", entries.len()),
            Some((seq, why)) => format!("Entry {seq}: {why}"),
        },
    );
    Ok(EvidenceReport { plan, complete, checks })
}
