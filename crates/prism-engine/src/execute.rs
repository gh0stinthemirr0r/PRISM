//! Running plans: check again, change, confirm over a new session, keep or put back.
//!
//! One device goes first, then a tenth, then the rest. The first device that cannot
//! be changed or verified stops everything that has not started. A device that has
//! started is always finished, one way or the other: never left half-done on purpose.

use prism_core::change::{self, DevicePlan};
use prism_core::config::{Config, DiffOp, SectionDiff, opens_section};
use prism_core::ifname::IfName;
use prism_core::model::{OsFamily, PortStatus, Probe};
use prism_core::redact;
use prism_core::snapshot::{Capture, assemble, leaves_out_vlans, vlan_sections, with_vlans};
use prism_core::time::Moment;
use rusqlite::params;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use zeroize::Zeroizing;

use crate::change::{
    DeviceRun, Plan, PlanDevice, PlanState, Rehearsal, Rehearsed, RunState, Step, StepKind, Trial,
    load_status, save_status,
};
use crate::error::{Code, Error, Result};
use crate::estate::{Device, Record};
use crate::jobs::{Job, Progress};
use crate::ssh::{Algorithms, Cli, Connection as Ssh, Endpoint, HostKeys, Login, Refused};
use crate::store::Store;
use crate::{Engine, Event};

/// What the device is configured with now.
async fn read_config(cli: &mut Cli, os: OsFamily) -> Result<Config> {
    let command = Probe::RunningConfig.command(os).unwrap_or("show running-config");
    let text = Zeroizing::new(cli.run(command).await?);
    let vlans = match Probe::Vlans.command(os) {
        Some(command) if leaves_out_vlans(&text, os) => vlan_sections(&cli.run(command).await?),
        _ => String::new(),
    };
    Ok(Config::parse(&with_vlans(&text, os, &vlans), os))
}

fn refused_error(r: &Refused) -> Error {
    let command = redact::line(r.command.trim()).into_owned();
    Error::new(Code::Refused, format!("The device refused \"{command}\"."))
        .detail(redact::line(&r.answer))
}

/// Records what happens on one device, step by step.
struct Recorder {
    engine: Arc<Engine>,
    plan: i64,
    run: Mutex<DeviceRun>,
}

impl Recorder {
    fn update(&self, f: impl FnOnce(&mut DeviceRun)) {
        let run = {
            let mut run = self.run.lock().unwrap_or_else(PoisonError::into_inner);
            f(&mut run);
            run.clone()
        };
        if let Err(e) = self.engine.save_run(self.plan, &run) {
            // The device matters more than the record of it: carry on, and say so.
            tracing::error!(error = %e, plan = self.plan, device = run.device_id, "progress could not be stored");
        }
        self.engine.emit(Event::Plan { id: self.plan });
    }

    async fn step<T>(
        &self,
        kind: StepKind,
        work: impl Future<Output = Result<(T, String)>>,
    ) -> Result<T> {
        let (at, clock) = (Moment::now(), Instant::now());
        let result = work.await;
        let (ok, detail) = match &result {
            Ok((_, detail)) => (true, detail.clone()),
            Err(e) => (false, e.message.clone()),
        };
        let millis = u32::try_from(clock.elapsed().as_millis()).unwrap_or(u32::MAX);
        self.update(|r| r.steps.push(Step { kind, at, millis, ok, detail }));
        result.map(|(value, _)| value)
    }

    fn note(&self, text: impl Into<String>) {
        let text = text.into();
        self.update(|r| r.notes.push(text));
    }
}

/// What the check before a change found.
enum Checked {
    Go(Box<Config>),
    AlreadyDone,
}

impl Engine {
    pub(crate) fn save_run(&self, plan: i64, run: &DeviceRun) -> Result<()> {
        self.store.with(|c| {
            c.prepare_cached(
                "INSERT INTO plan_runs(plan_id, device_id, state, body) VALUES (?1,?2,?3,?4)
                 ON CONFLICT DO UPDATE SET state = ?3, body = ?4",
            )?
            .execute(params![
                plan,
                run.device_id,
                run.state.as_str(),
                serde_json::to_string(run)?
            ])?;
            Ok(())
        })
    }

    /// Start an approved plan.
    pub fn run_plan(self: &Arc<Self>, id: i64) -> Result<Job> {
        let plan = self.load_plan(id)?;
        self.check_runnable(&plan)?;
        // Two plans must not work on the same device.
        let others: Vec<i64> = self.store.with(|c| {
            let mut q = c.prepare_cached("SELECT id FROM plans WHERE state = 'running'")?;
            Ok(q.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?)
        })?;
        for other in others {
            let busy = self.load_plan(other)?;
            if let Some(d) = plan.body.devices.iter().find(|d| {
                let same = |b: &PlanDevice| b.device_id == d.device_id || b.endpoint == d.endpoint;
                busy.body.devices.iter().any(same)
            }) {
                return Err(Error::new(
                    Code::Busy,
                    format!("Plan {other} is changing {} right now.", d.hostname),
                ));
            }
        }
        for d in &plan.body.devices {
            self.save_run(id, &DeviceRun::new(d.device_id, RunState::Waiting))?;
        }
        let actor = self.actor.clone();
        self.update_plan(
            id,
            "plan.start",
            json!({ "hash": plan.body.hash, "devices": plan.body.devices.len() }),
            |s| {
                // Whoever gets here first wins; a second click changes nothing.
                if s.state != PlanState::Approved {
                    return Err(Error::new(Code::Conflict, "This plan is already running."));
                }
                s.state = PlanState::Running;
                s.started_by = Some(actor);
                s.started_at = Some(Moment::now());
                Ok(())
            },
        )?;
        let engine = self.clone();
        let title = plan.body.input.title.clone();
        let started = self.start_job("change", title, Some(id), move |p| async move {
            engine.execute(plan, p).await
        });
        match started {
            Ok(job) => {
                self.store.with(|c| {
                    let mut status = load_status(c, id)?;
                    status.job = Some(job.id);
                    save_status(c, id, &status)
                })?;
                Ok(job)
            }
            Err(e) => {
                self.finish_plan(id, PlanState::Failed, e.message.clone())?;
                Err(e)
            }
        }
    }

    async fn execute(self: &Arc<Self>, plan: Plan, p: Progress) -> Result<()> {
        let plan = Arc::new(plan);
        let rules = self.settings().changes.clone();
        p.total(plan.body.devices.len());
        let failed = Arc::new(AtomicBool::new(false));
        let last = plan.body.devices.iter().map(|d| d.wave).max().unwrap_or(0);
        for wave in 0..=last {
            let gate = Arc::new(Semaphore::new(rules.concurrency as usize));
            let mut tasks = JoinSet::new();
            for index in
                plan.body.devices.iter().enumerate().filter(|(_, d)| d.wave == wave).map(|(i, _)| i)
            {
                let (engine, plan, p, gate, failed) =
                    (self.clone(), plan.clone(), p.clone(), gate.clone(), failed.clone());
                tasks.spawn(async move {
                    let Ok(_slot) = gate.acquire().await else { return };
                    let over =
                        plan.body.input.window.as_ref().is_some_and(|w| Moment::now() >= w.until);
                    if p.cancel.is_cancelled() || failed.load(Ordering::Acquire) || over {
                        return;
                    }
                    let device = &plan.body.devices[index];
                    p.begin(&device.hostname);
                    let result = engine.change_device(&plan, device).await;
                    if result.is_err() {
                        failed.store(true, Ordering::Release);
                    }
                    p.end(&device.hostname, Some(device.device_id), &result);
                });
            }
            while let Some(done) = tasks.join_next().await {
                // A crash in the middle of a device is as bad as a failure gets.
                if done.is_err() {
                    failed.store(true, Ordering::Release);
                }
            }
            if failed.load(Ordering::Acquire) || p.cancel.is_cancelled() {
                break;
            }
            if wave < last && !plan.body.lab && rules.pause_between_waves_secs > 0 {
                p.message(format!(
                    "Waiting {} s before the next wave. Stop it now if something looks wrong.",
                    rules.pause_between_waves_secs
                ));
                tokio::select! {
                    () = tokio::time::sleep(Duration::from_secs(rules.pause_between_waves_secs.into())) => {}
                    () = p.cancel.cancelled() => {}
                }
            }
        }

        let runs = self.load_plan(plan.id)?.runs;
        let count = |s: RunState| runs.iter().filter(|r| r.state == s).count();
        let (all, verified) = (runs.len(), count(RunState::Verified));
        let mut parts = vec![format!("{verified} of {all} changed and verified")];
        for (state, text) in [
            (RunState::RolledBack, "put back"),
            (RunState::Unchanged, "refused before anything was sent"),
            (RunState::Stranded, "left in an unknown state"),
            (RunState::Running, "interrupted"),
            (RunState::Waiting, "not started"),
        ] {
            if count(state) > 0 {
                parts.push(format!("{} {text}", count(state)));
            }
        }
        let message = format!("{}.", parts.join(", "));
        let state = if verified == all {
            PlanState::Completed
        } else if failed.load(Ordering::Acquire) {
            PlanState::Failed
        } else {
            PlanState::Cancelled
        };
        self.finish_plan(plan.id, state, message.clone())?;
        if let change::Intent::Undo { plan: earlier } = plan.body.input.intent
            && verified > 0
        {
            self.store.with(|c| {
                let mut status = load_status(c, earlier)?;
                status.undone_by = Some(plan.id);
                save_status(c, earlier, &status)
            })?;
            self.emit(Event::Plan { id: earlier });
        }
        p.message(message.clone());
        let engine = self.clone();
        tokio::task::spawn_blocking(move || engine.record_metrics()).await??;
        if state == PlanState::Failed { Err(Error::new(Code::Refused, message)) } else { Ok(()) }
    }

    fn finish_plan(&self, id: i64, state: PlanState, message: String) -> Result<()> {
        self.update_plan(id, "plan.finish", json!({ "state": state, "message": message }), |s| {
            s.state = state;
            s.finished_at = Some(Moment::now());
            s.message = Some(message);
            Ok(())
        })
    }

    /// Carry out one device's part of a plan, and record how it went.
    async fn change_device(self: &Arc<Self>, plan: &Plan, device: &PlanDevice) -> Result<()> {
        let recorder = Recorder {
            engine: self.clone(),
            plan: plan.id,
            run: Mutex::new(DeviceRun::new(device.device_id, RunState::Running)),
        };
        recorder.update(|_| {});
        let result = match self.target(plan, device) {
            Ok(target) => {
                let _busy = self.lock_switch(&target).await;
                self.attempt(plan, device, &target, &recorder).await
            }
            Err(e) => Err((RunState::Unchanged, e)),
        };
        let (state, error) = match result {
            Ok(()) => (RunState::Verified, None),
            Err((state, e)) => (state, Some(e)),
        };
        recorder.update(|r| {
            r.state = state;
            r.error.clone_from(&error);
        });
        let detail = json!({
            "plan": plan.id, "state": state, "commands": device.plan.commands.len(),
            "error": error.as_ref().map(|e| &e.message),
        });
        self.audit_event("plan.device", &device.hostname, detail);
        error.map_or(Ok(()), Err)
    }

    /// `target` is looked up once. Whatever happens to the device's record meanwhile, the
    /// check, the change, the proof and the way back all go to the same switch.
    async fn attempt(
        self: &Arc<Self>,
        plan: &Plan,
        device: &PlanDevice,
        target: &Device,
        rec: &Recorder,
    ) -> Result<(), (RunState, Error)> {
        let mut cli = rec
            .step(StepKind::Connect, async {
                let cli = self.sign_in(target).await?;
                let how = format!("Signed in as {} over {}", cli.user(), cli.security().kex);
                Ok((cli, how))
            })
            .await
            .map_err(|e| (RunState::Unchanged, e))?;
        let result = self.attempt_over(&mut cli, plan, device, target, rec).await;
        cli.close().await;
        result
    }

    /// Check, change and prove a device. The session in `cli` stays open until the change is
    /// proven, because it may be the only way back.
    async fn attempt_over(
        self: &Arc<Self>,
        cli: &mut Cli,
        plan: &Plan,
        device: &PlanDevice,
        target: &Device,
        rec: &Recorder,
    ) -> Result<(), (RunState, Error)> {
        let unchanged = |e: Error| (RunState::Unchanged, e);
        let checked = rec
            .step(StepKind::Check, self.check_device(cli, plan, device, target, rec))
            .await
            .map_err(unchanged)?;
        let before = match checked {
            Checked::Go(config) => *config,
            Checked::AlreadyDone => return Ok(()),
        };
        let now = self.estate().get(device.device_id).map_err(unchanged)?;
        let links = bystanders(&now, &device.plan);

        // From here on the device may have changed, so every way out goes through
        // verification or the way back.
        let mut sent = false;
        let result = rec
            .step(StepKind::Configure, async {
                cli.enter_config().await?;
                sent = true;
                match cli.configure(&device.plan.commands).await? {
                    Ok(()) => {
                        cli.leave_config().await?;
                        Ok(((), format!("{} lines accepted", device.plan.commands.len())))
                    }
                    Err(r) => Err(refused_error(&r)),
                }
            })
            .await;
        if let Err(e) = result {
            ssh_note(rec, sent);
            return Err(if sent {
                self.recover(cli, target, device, &before, &links, rec, e).await
            } else {
                unchanged(e)
            });
        }

        let verified = rec.step(StepKind::Verify, self.verify_device(target, device, &links)).await;
        // From here on the new session does the rest. A change can end older ones.
        let (capture, mut proof) = match verified {
            Ok(v) => v,
            Err(e) => {
                return Err(self.recover(cli, target, device, &before, &links, rec, e).await);
            }
        };

        if self.settings().changes.save_after_verify {
            let os = before.os;
            let saved = rec
                .step(StepKind::Save, async {
                    let command = if os == OsFamily::NxOs {
                        "copy running-config startup-config"
                    } else {
                        "write memory"
                    };
                    let answer = proof.run(command).await?;
                    if answer.contains("[OK]") || answer.contains("Copy complete") {
                        Ok(((), "Written to the startup configuration".into()))
                    } else {
                        Err(Error::new(Code::Refused, "The device did not confirm saving.")
                            .detail(answer.trim()))
                    }
                })
                .await;
            if saved.is_err() {
                rec.note(
                    "The change is active but not saved: a reload would undo it. Save it by hand.",
                );
            }
        }
        let security = proof.security().clone();
        proof.close().await;
        note_the_rest(rec, &before, &device.plan, &capture);
        let version = self.absorb(device.device_id, capture, Some(security), Some(plan.id)).await;
        rec.update(|r| r.after = version);
        Ok(())
    }

    /// Read the device again and make sure the approved plan still fits it.
    async fn check_device(
        self: &Arc<Self>,
        cli: &mut Cli,
        plan: &Plan,
        device: &PlanDevice,
        target: &Device,
        rec: &Recorder,
    ) -> Result<(Checked, String)> {
        let id = device.device_id;
        let capture = self.probe(target, cli).await?;
        if capture.text(Probe::RunningConfig).is_none() {
            return Err(Error::new(
                Code::Denied,
                "The running configuration could not be read, so nothing was changed.",
            ));
        }
        let version = self.absorb(id, capture, Some(cli.security().clone()), None).await;
        rec.update(|r| r.before = version);
        let (backup, before) = version
            .and_then(|_| self.latest_config(id).transpose())
            .transpose()?
            .ok_or_else(|| Error::internal("the configuration was not stored before the change"))?;

        // Plan it once more from what the device says now. Same data, same plan: if
        // anything differs, the approval was for a different situation.
        let selected: BTreeSet<IfName> =
            device.selected.iter().filter_map(|p| IfName::parse(p)).collect();
        let fresh = self.plan_one(id, &plan.body.input, &selected, &plan.body.today)?;
        if fresh.commands == device.plan.commands
            && fresh.baseline == device.plan.baseline
            && fresh.blockers.is_empty()
        {
            return Ok((
                Checked::Go(Box::new(before)),
                format!(
                    "Nothing changed since it was planned. Configuration stored as version {backup}"
                ),
            ));
        }
        if fresh.is_noop() && change::verify(&device.plan.diff, &before).is_empty() {
            return Ok((
                Checked::AlreadyDone,
                "Already the way the plan wants it, so nothing was sent".into(),
            ));
        }
        let new_skip = fresh.skipped.iter().find(|s| !device.plan.skipped.contains(s));
        let why = match (new_skip, fresh.blockers.first()) {
            (Some(s), _) => format!("{}: {}.", s.target, s.reason),
            (None, Some(b)) => format!("{b}."),
            _ => "This part of its configuration, or the policy behind the plan, is different now."
                .into(),
        };
        Err(Error::new(
            Code::Conflict,
            format!("The device changed after the plan was made. {why}"),
        )
        .hint("Nothing was sent. Make the plan again and have it approved."))
    }

    /// Sign in again and compare the device with what the plan promised. Returns the new
    /// session, too.
    async fn verify_device(
        &self,
        target: &Device,
        device: &PlanDevice,
        links: &[IfName],
    ) -> Result<((Capture, Cli), String)> {
        // A new session proves that people can still get in.
        let mut cli = self.sign_in(target).await.map_err(|e| {
            Error::new(e.code, "PRISM could not sign in again after the change.").detail(e.message)
        })?;
        match self.compare(&mut cli, target, device, links).await {
            Ok(capture) => Ok(((capture, cli), "Confirmed over a new session".into())),
            Err(e) => {
                cli.close().await;
                Err(e)
            }
        }
    }

    async fn compare(
        &self,
        cli: &mut Cli,
        target: &Device,
        device: &PlanDevice,
        links: &[IfName],
    ) -> Result<Capture> {
        let mut tries = 0;
        loop {
            let capture = self.probe(target, cli).await?;
            let mut problems = match capture.config_text(target.os) {
                Some(text) => change::verify(&device.plan.diff, &Config::parse(&text, target.os)),
                None => vec!["The running configuration could not be read back".into()],
            };
            let settled = problems.is_empty();
            problems.extend(link_problems(&device.plan, links, &capture));
            if problems.is_empty() {
                return Ok(capture);
            }
            // Configuration is immediate. Links can take a moment to settle.
            tries += 1;
            if !settled || tries == 4 {
                return Err(Error::new(
                    Code::Refused,
                    "The device did not do what the plan promised.",
                )
                .detail(redact::config(&problems.join("\n"))));
            }
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
    }

    /// Put a device back after something went wrong. Returns how it ended.
    #[expect(clippy::too_many_arguments, reason = "each is a different fact about the same moment")]
    async fn recover(
        self: &Arc<Self>,
        cli: &mut Cli,
        target: &Device,
        device: &PlanDevice,
        before: &Config,
        links: &[IfName],
        rec: &Recorder,
        cause: Error,
    ) -> (RunState, Error) {
        let back = rec
            .step(StepKind::RollBack, async {
                let mut last = None;
                for attempt in 0..3u64 {
                    // The session that made the change is still open, which matters when the
                    // change is what stops new ones. Otherwise a new one is better.
                    let mut shut_out = None;
                    if attempt > 0 {
                        tokio::time::sleep(Duration::from_secs(attempt * 2)).await;
                        match self.sign_in(target).await {
                            Ok(new) => std::mem::replace(cli, new).close().await,
                            Err(e) => shut_out = Some(e),
                        }
                    }
                    match put_back(cli, before, &device.plan).await {
                        Ok(detail) => return Ok(((), detail)),
                        Err(e) => last = Some(shut_out.unwrap_or(e)),
                    }
                }
                Err(last.unwrap_or_else(|| Error::internal("no attempt was made")))
            })
            .await;
        if let Ok(capture) = self.probe(target, cli).await {
            note_the_rest(rec, before, &device.plan, &capture);
            // The configuration can be back while a link is not.
            for name in lost_links(links, &capture) {
                rec.note(format!(
                    "{} is still without a link. It may need a shutdown and no shutdown by hand.",
                    name.short()
                ));
            }
            let version = self.absorb(device.device_id, capture, None, Some(rec.plan)).await;
            rec.update(|r| r.after = version);
        }
        match back {
            Ok(()) => (RunState::RolledBack, cause),
            Err(e) => {
                let hint = format!(
                    "Check {} by hand. The configuration from before the change is stored, and the plan lists the commands that take it back.",
                    device.hostname
                );
                let detail =
                    format!("{}\n{}", cause.message, e.detail.as_deref().unwrap_or(&e.message));
                (
                    RunState::Stranded,
                    Error::new(
                        Code::Internal,
                        format!("{} could not be put back.", device.hostname),
                    )
                    .hint(hint)
                    .detail(detail),
                )
            }
        }
    }

    /// Store a capture and return the configuration version it belongs to.
    async fn absorb(
        self: &Arc<Self>,
        id: i64,
        capture: Capture,
        security: Option<crate::ssh::Security>,
        plan: Option<i64>,
    ) -> Option<i64> {
        let engine = self.clone();
        let stored =
            tokio::task::spawn_blocking(move || engine.ingest(id, &capture, security, plan)).await;
        if let Err(e) = stored.map_err(Error::from).and_then(|r| r) {
            tracing::error!(error = %e, detail = ?e.detail, device = id, "a capture could not be stored");
            return None;
        }
        self.estate().get(id).ok()?.view.as_ref()?.config_id
    }

    /// Plans that were running when PRISM last closed.
    pub(crate) fn close_stale_plans(&self) -> Result<()> {
        let ids: Vec<i64> = self.store.with(|c| {
            let mut q = c.prepare("SELECT id FROM plans WHERE state = 'running'")?;
            Ok(q.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?)
        })?;
        for id in ids {
            let bodies: Vec<String> = self.store.with(|c| {
                let mut q = c.prepare(
                    "SELECT body FROM plan_runs WHERE plan_id = ?1 AND state = 'running'",
                )?;
                Ok(q.query_map([id], |r| r.get(0))?.collect::<Result<_, _>>()?)
            })?;
            for body in &bodies {
                let mut run: DeviceRun = serde_json::from_str(body)?;
                run.state = RunState::Unknown;
                run.notes.push("PRISM closed while it was working on this device.".into());
                self.save_run(id, &run)?;
            }
            let message = match bodies.len() {
                0 => "PRISM closed between two devices.".to_string(),
                n => format!(
                    "PRISM closed while it was changing {n} device(s). Read them again and compare."
                ),
            };
            self.finish_plan(id, PlanState::Interrupted, message)?;
        }
        Ok(())
    }

    // ────────────────────────────── rehearsal ───────────────────────────────

    /// Try a plan on simulated copies of its devices, there and back.
    pub fn rehearse_plan(self: &Arc<Self>, id: i64) -> Result<Job> {
        let plan = self.load_plan(id)?;
        let engine = self.clone();
        self.start_job(
            "rehearsal",
            format!("Rehearse: {}", plan.body.input.title),
            Some(id),
            move |p| async move {
                p.total(plan.body.devices.len());
                let gate = Arc::new(Semaphore::new(4));
                let mut tasks = JoinSet::new();
                for device in plan.body.devices {
                    let (engine, p, gate) = (engine.clone(), p.clone(), gate.clone());
                    tasks.spawn(async move {
                        let _slot = gate.acquire().await;
                        if p.cancel.is_cancelled() {
                            return None;
                        }
                        p.begin(&device.hostname);
                        let (outcome, detail) = p
                            .unless_stopped(engine.rehearse_device(&device))
                            .await?
                            .unwrap_or_else(|e| match e.code {
                                Code::Refused => (
                                    Trial::Inconclusive,
                                    format!("The simulator does not know a command. {}", e.message),
                                ),
                                _ => (Trial::Failed, e.message),
                            });
                        p.end(&device.hostname, Some(device.device_id), &Ok(()));
                        Some(Rehearsed {
                            device_id: device.device_id,
                            hostname: device.hostname,
                            outcome,
                            detail,
                        })
                    });
                }
                let mut devices: Vec<Rehearsed> =
                    tasks.join_all().await.into_iter().flatten().collect();
                if p.cancel.is_cancelled() {
                    // Half a rehearsal must not look like a whole one.
                    return Ok(());
                }
                devices.sort_by(|a, b| a.hostname.cmp(&b.hostname));
                let passed = devices.iter().filter(|d| d.outcome == Trial::Passed).count();
                p.message(format!("{passed} of {} rehearsed there and back", devices.len()));
                engine.update_plan(
                    id,
                    "plan.rehearse",
                    json!({ "passed": passed, "devices": devices.len() }),
                    |s| {
                        s.rehearsal = Some(Rehearsal { at: Moment::now(), devices });
                        Ok(())
                    },
                )
            },
        )
    }

    async fn rehearse_device(&self, device: &PlanDevice) -> Result<(Trial, String)> {
        let (_, config) =
            self.latest_config(device.device_id)?.ok_or_else(|| Error::missing("configuration"))?;
        let copy = prism_lab::Replica::start(&device.hostname, config.os, config.render())
            .await
            .map_err(Error::internal)?;
        let login = Login {
            username: prism_lab::estate::USERNAME.into(),
            password: Zeroizing::new(prism_lab::estate::PASSWORD.into()),
            enable: None,
            private_key: None,
        };
        let endpoint =
            Endpoint { host: copy.endpoint.ip().to_string(), port: copy.endpoint.port() };
        // Its host key must not end up among those of real devices.
        let keys = Arc::new(HostKeys::new(Arc::new(Store::memory()?)));
        let limit = Duration::from_secs(20);
        let ssh = Ssh::open(&endpoint, &login, Algorithms::Compatible, keys, limit).await?;
        let mut cli = ssh.cli(&login, limit).await?;
        let start = read_config(&mut cli, config.os).await?.normalized();
        cli.enter_config().await?;
        if let Err(r) = cli.configure(&device.plan.commands).await? {
            return Err(refused_error(&r));
        }
        cli.leave_config().await?;
        let after = read_config(&mut cli, config.os).await?;
        let missing = change::verify(&device.plan.diff, &after);
        if let Some(first) = missing.first() {
            return Ok((Trial::Failed, format!("After the change, {}", redact::line(first))));
        }
        cli.enter_config().await?;
        if let Err(r) = cli.configure(&device.plan.rollback).await? {
            return Err(refused_error(&r));
        }
        cli.leave_config().await?;
        let end = read_config(&mut cli, config.os).await?.normalized();
        let left = end.with_scope_from(&start, &device.plan.diff).diff(&end);
        if !left.is_empty() {
            return Ok((
                Trial::Failed,
                format!("The way back leaves {} lines different", left.added + left.removed),
            ));
        }
        Ok((Trial::Passed, "Accepted, verified and taken back cleanly".into()))
    }
}

fn ssh_note(rec: &Recorder, sent: bool) {
    if !sent {
        rec.note("Configuration mode was never reached, so the device is untouched.");
    }
}

/// Infrastructure ports that have a link before the change and should keep it: the plan is
/// about none of them, nor about a channel they belong to.
fn bystanders(record: &Record, plan: &DevicePlan) -> Vec<IfName> {
    let planned: BTreeSet<IfName> = plan.ports.iter().filter_map(|p| IfName::parse(p)).collect();
    let ports = record.view.iter().flat_map(|v| &v.ports);
    ports
        .filter(|p| p.role.is_infrastructure() && p.facts.status == PortStatus::Connected)
        .filter(|p| !planned.contains(&p.facts.name))
        .filter(|p| p.facts.channel.as_ref().is_none_or(|c| !planned.contains(c)))
        .map(|p| p.facts.name.clone())
        .collect()
}

/// The status of ports in a capture.
fn statuses(capture: &Capture) -> BTreeMap<IfName, PortStatus> {
    assemble(capture, Moment::now()).ports.into_iter().map(|p| (p.name, p.status)).collect()
}

/// Ports that the plan shuts and that are still up.
fn still_up(plan: &DevicePlan, capture: &Capture) -> Vec<IfName> {
    let status = statuses(capture);
    let shut = |s: &&SectionDiff| {
        s.lines.iter().any(|l| l.op == DiffOp::Add && l.text.trim() == "shutdown")
    };
    let name = |s: &SectionDiff| {
        s.path.first().and_then(|h| h.strip_prefix("interface ")).and_then(IfName::parse)
    };
    let up = |n: &IfName| {
        !matches!(status.get(n), None | Some(PortStatus::AdminDown | PortStatus::Unknown))
    };
    plan.diff.sections.iter().filter(shut).filter_map(name).filter(up).collect()
}

/// Which of these ports have no link any more.
fn lost_links(links: &[IfName], capture: &Capture) -> Vec<IfName> {
    let status = statuses(capture);
    let down = |n: &&IfName| {
        matches!(status.get(*n), Some(PortStatus::NotConnected | PortStatus::ErrDisabled))
    };
    links.iter().filter(down).cloned().collect()
}

/// Ports in the wrong state after a change.
fn link_problems(plan: &DevicePlan, links: &[IfName], capture: &Capture) -> Vec<String> {
    let up = still_up(plan, capture).into_iter().map(|n| format!("{} is still up", n.short()));
    let lost = lost_links(links, capture)
        .into_iter()
        .map(|n| format!("{} lost its link, and it was not part of the plan", n.short()));
    up.chain(lost).collect()
}

/// `now`, with everything the plan is about as it was `before`. That includes lines which
/// were meant for a section and that the device took for itself.
fn taken_back(now: &Config, before: &Config, plan: &DevicePlan) -> Config {
    let mut out = now.with_scope_from(before, &plan.diff);
    let sent = |line: &str| plan.commands.iter().any(|c| c.trim().eq_ignore_ascii_case(line));
    let astray = before.diff(now).sections;
    for l in astray.iter().filter(|s| s.path.is_empty()).flat_map(|s| &s.lines) {
        match (l.op, before.section(&l.text)) {
            (DiffOp::Add, _) if sent(&l.text) => out.nodes.retain(|n| n.text != l.text),
            (DiffOp::Remove, Some(lost))
                if sent(&format!("no {}", l.text)) && out.section(&l.text).is_none() =>
            {
                out.nodes.push(lost.clone());
            }
            _ => {}
        }
    }
    out
}

/// Say what else is different now. The device may have done more than it was asked, or
/// somebody else is working on it.
fn note_the_rest(rec: &Recorder, before: &Config, plan: &DevicePlan, capture: &Capture) {
    const SHOWN: usize = 6;
    let Some(text) = capture.config_text(before.os) else { return };
    let now = Config::parse(&text, before.os);
    let rest = before.normalized().diff(&taken_back(&now, before, plan).normalized());
    let changed = |op: DiffOp| if op == DiffOp::Add { "was added" } else { "was removed" };
    let mut lines: Vec<String> =
        rest.sections
            .iter()
            .flat_map(|s| {
                let place: String = s.path.iter().map(|h| format!("{h} › ")).collect();
                s.lines.iter().filter(|l| l.op != DiffOp::Context).map(move |l| {
                    format!("“{place}{}” {}", redact::line(l.text.trim()), changed(l.op))
                })
            })
            .collect();
    if lines.is_empty() {
        return;
    }
    let more = lines.len().saturating_sub(SHOWN);
    lines.truncate(SHOWN);
    let more = if more == 0 { String::new() } else { format!(", and {more} more lines") };
    rec.note(format!("Changed meanwhile without being in the plan: {}{more}.", lines.join(", ")));
}

/// Bring back everything the plan touched, whatever part of it arrived.
async fn put_back(cli: &mut Cli, before: &Config, plan: &DevicePlan) -> Result<String> {
    cli.regain().await?;
    let now = read_config(cli, before.os).await?;
    let target = taken_back(&now, before, plan);
    if now.normalized().diff(&target.normalized()).is_empty() {
        return Ok("The device had not changed, so there was nothing to put back".into());
    }
    let commands = now.transition(&target).unwrap_or_else(|_| plan.rollback.clone());
    let mut refused: Vec<String> = Vec::new();
    let mut skipping = false;
    for c in &commands {
        let top = !c.starts_with(' ');
        if skipping {
            // The section is not open, so its lines would land somewhere else.
            skipping = !(top && c.trim() == "exit");
            continue;
        }
        if cli.mode.is_empty() {
            cli.enter_config().await?;
        }
        if let Err(r) = cli.configure(std::slice::from_ref(c)).await? {
            // A command that asked a question has ended configuration mode.
            skipping = if top { opens_section(c.trim()) } else { cli.mode.is_empty() };
            refused.push(format!("{}: {}", redact::line(r.command.trim()), r.answer));
        }
    }
    cli.leave_config().await?;
    let end = read_config(cli, before.os).await?;
    let left = end.normalized().diff(&taken_back(&end, before, plan).normalized());
    if left.is_empty() {
        return Ok(format!("{} lines sent. The configuration is as it was before", commands.len()));
    }
    let lines: Vec<String> = left
        .sections
        .iter()
        .flat_map(|s| {
            s.lines.iter().map(move |l| format!("{} {}", s.path.join(" › "), redact::line(&l.text)))
        })
        .chain(refused)
        .take(40)
        .collect();
    Err(Error::new(Code::Refused, "The device did not go back completely.")
        .detail(lines.join("\n")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Options;
    use crate::inventory::DeviceInput;
    use crate::vault::KeyStore;
    use prism_core::snapshot::ProbeOutput;

    #[test]
    fn a_port_that_stays_up_after_a_shutdown_is_a_problem() {
        let capture = |status: &str| {
            let mut c = Capture::default();
            let text = format!(
                "Port      Name               Status       Vlan       Duplex  Speed Type\n\
                 Gi1/0/1                      {status:<12} 10         a-full a-1000 10/100/1000BaseTX\n"
            );
            c.insert(Probe::InterfaceStatus, ProbeOutput::Text(text));
            c
        };
        let read = |t: &str| Config::parse(t, OsFamily::IosXe);
        let before = read("interface GigabitEthernet1/0/1\n switchport access vlan 10\n");
        let after = read("interface GigabitEthernet1/0/1\n switchport access vlan 10\n shutdown\n");
        let plan = DevicePlan {
            ports: vec!["Gi1/0/1".into()],
            diff: before.diff(&after),
            ..DevicePlan::default()
        };
        assert_eq!(link_problems(&plan, &[], &capture("connected")), ["Gi1/0/1 is still up"]);
        assert!(link_problems(&plan, &[], &capture("disabled")).is_empty());
        assert!(
            link_problems(&plan, &[], &Capture::default()).is_empty(),
            "no evidence is not a problem"
        );
    }

    /// A device whose configuration PRISM knows without ever having spoken to it.
    fn known(config: &str) -> (tempfile::TempDir, Arc<Engine>, PlanDevice) {
        let dir = tempfile::tempdir().unwrap();
        let engine = Engine::open(Options::at(dir.path(), KeyStore::memory())).unwrap();
        let input = DeviceInput { address: Some("192.0.2.1".into()), ..DeviceInput::default() };
        let device_id = engine.save_device(input).unwrap();
        engine.ingest(device_id, &shown(config, Some("")), None, None).unwrap();
        let device = PlanDevice {
            device_id,
            hostname: "SW1".into(),
            address: "192.0.2.1".into(),
            endpoint: "192.0.2.1:22".into(),
            site: String::new(),
            selected: vec![],
            wave: 0,
            plan: DevicePlan::default(),
        };
        (dir, engine, device)
    }

    /// What a switch answered. Without `vlans` it did not say which it has.
    fn shown(config: &str, vlans: Option<&str>) -> Capture {
        let mut c = Capture::default();
        let version = "Cisco IOS XE Software, Version 17.09.04a\n";
        c.insert(Probe::Version, ProbeOutput::Text(version.into()));
        c.insert(Probe::RunningConfig, ProbeOutput::Text(config.into()));
        c.insert(
            Probe::Vlans,
            vlans.map_or(ProbeOutput::Failed("late".into()), |v| ProbeOutput::Text(v.into())),
        );
        c
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_rehearsal_that_ends_differently_has_failed() {
        const NOW: &str = "hostname SW1\nvtp mode transparent\ninterface Vlan1\n no ip address\n";
        let (_dir, engine, mut device) = known(NOW);
        let before = engine.latest_config(device.device_id).unwrap().unwrap().1;
        let sent = ["ntp server 10.0.0.1".to_string()];
        device.plan = DevicePlan {
            diff: before.diff(&before.apply(&sent)),
            commands: sent.to_vec(),
            rollback: vec!["no ntp server 10.0.0.1".into()],
            ..DevicePlan::default()
        };
        let good = device.clone();
        assert_eq!(engine.rehearse_device(&good).await.unwrap().0, Trial::Passed);

        // The plan promises more than its commands do.
        let more = ["ntp server 10.0.0.1".to_string(), "ntp server 10.0.0.2".to_string()];
        device.plan.diff = before.diff(&before.apply(&more));
        let (outcome, why) = engine.rehearse_device(&device).await.unwrap();
        assert_eq!(outcome, Trial::Failed);
        assert!(why.starts_with("After the change, ") && why.contains("10.0.0.2"), "{why}");

        // Its way back does nothing.
        device = good.clone();
        device.plan.rollback = vec!["no ntp server 10.0.0.9".into()];
        let (outcome, why) = engine.rehearse_device(&device).await.unwrap();
        assert_eq!((outcome, &why[..]), (Trial::Failed, "The way back leaves 1 lines different"));

        // A command that the simulator does not know says nothing about the switch.
        device = good;
        device.plan.commands = vec!["frobnicate all".into()];
        assert_eq!(engine.rehearse_device(&device).await.unwrap_err().code, Code::Refused);
    }

    #[test]
    fn vlans_the_switch_did_not_name_this_time_are_still_there() {
        const CONFIG: &str = "hostname SW1\ninterface Vlan1\n no ip address\n";
        const VLANS: &str = "\
VLAN Name                             Status    Ports
---- -------------------------------- --------- -------------------------------
1    default                          active    Gi1/0/1
20   USERS                            active
";
        let (_dir, engine, device) = known(CONFIG);
        let id = device.device_id;
        let newest = || engine.latest_config(id).unwrap().unwrap();
        assert_eq!(newest().1.sections("vlan").count(), 0);
        engine.ingest(id, &shown(CONFIG, Some(VLANS)), None, None).unwrap();
        let (with, config) = newest();
        assert!(config.section("vlan 20").is_some_and(|n| n.has("name USERS")));
        // It timed out, which must not look as if someone had removed the VLAN.
        engine.ingest(id, &shown(CONFIG, None), None, None).unwrap();
        assert_eq!(newest(), (with, config));
        // Now it is really gone.
        let without = VLANS.replace("20   USERS                            active\n", "");
        engine.ingest(id, &shown(CONFIG, Some(&without)), None, None).unwrap();
        assert_eq!(newest().1.sections("vlan").count(), 0);
        assert_eq!(engine.config_versions(id).unwrap().len(), 3);
    }

    #[test]
    fn lines_the_device_took_for_itself_are_part_of_the_way_back() {
        let read = |t: &str| Config::parse(t, OsFamily::IosXe);
        let before = read("interface GigabitEthernet1/0/1\n description A\nip http server\n");
        let plan = DevicePlan {
            commands: ["interface GigabitEthernet1/0/1", " odd one", " no ip http server", "exit"]
                .map(String::from)
                .into(),
            diff: before.diff(&read(
                "interface GigabitEthernet1/0/1\n description A\n odd one\nip http server\n",
            )),
            ..DevicePlan::default()
        };
        // Both lines left the port, and a colleague was at work as well.
        let now = read("interface GigabitEthernet1/0/1\n description A\nodd one\nvlan 77\n");
        let back = taken_back(&now, &before, &plan);
        let rest = before.diff(&back);
        assert_eq!((rest.added, rest.removed), (1, 0), "only the colleague's VLAN: {rest:#?}");
    }
}
