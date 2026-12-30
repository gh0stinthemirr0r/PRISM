//! Reading devices, and turning what they say into history and analysis.

use prism_core::analysis::Observed;
use prism_core::cli::parse_version;
use prism_core::config::Config;
use prism_core::model::*;
use prism_core::snapshot::{Capture, ProbeOutput, assemble, with_vlans};
use prism_core::time::{self, Moment};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use zeroize::Zeroizing;

use crate::brake::{Logins, Used};
use crate::error::{Code, Error, Result};
use crate::estate::{Context, Device, DeviceRef, Record, View, analyze, parse_query};
use crate::inventory::load_device;
use crate::jobs::Job;
use crate::ssh::{Cli, Connection as Ssh, Security};
use crate::store::{pack, unpack};
use crate::{Engine, Event};

/// A configuration, compressed and encrypted, as it is stored.
pub(crate) fn seal_config(engine: &Engine, device: i64, text: &str) -> Result<Vec<u8>> {
    engine.vault.seal(&format!("config:{device}"), &pack(&text)?)
}

pub(crate) fn open_config(
    engine: &Engine,
    device: i64,
    sealed: &[u8],
) -> Result<Zeroizing<String>> {
    let plain = engine.vault.open_sealed(&format!("config:{device}"), sealed)?;
    Ok(Zeroizing::new(unpack(&plain)?))
}

impl Engine {
    /// Log in to a device and get a command line ready.
    pub(crate) async fn sign_in(&self, device: &Device) -> Result<Cli> {
        let (endpoint, login, tier) = self.access(device)?;
        let limit = Duration::from_secs(self.settings().collection.connect_timeout_secs.into());
        let ssh = Ssh::open(&endpoint, &login, tier, self.host_keys.clone(), limit).await?;
        ssh.cli(&login, self.command_limit()).await
    }

    pub(crate) fn command_limit(&self) -> Duration {
        Duration::from_secs(self.settings().collection.command_timeout_secs.into())
    }

    /// Run every read-only probe that `device` supports.
    pub(crate) async fn probe(&self, device: &Device, cli: &mut Cli) -> Result<Capture> {
        if !cli.privileged {
            return Err(Error::new(Code::Denied, "This login cannot reach privileged mode.")
                .hint("Add an enable secret to the credential, or use an account with privilege level 15."));
        }
        let version = cli.run("show version").await?;
        let os = parse_version(&version).os;
        let mut capture = Capture::default();
        capture.insert(Probe::Version, ProbeOutput::Text(version));
        let mut stuck = 0;
        for probe in Probe::ALL.into_iter().filter(|p| *p != Probe::Version) {
            let Some(command) = probe.command(os) else { continue };
            let output = match cli.run(command).await {
                Ok(text) => ProbeOutput::Text(text),
                // One slow command should not cost the rest. Its session cannot be trusted
                // any more, though: late output would be read as the next answer.
                Err(e) if e.code == Code::Timeout && stuck < 2 => {
                    stuck += 1;
                    cli.close().await;
                    *cli = self.sign_in(device).await?;
                    ProbeOutput::Failed(e.message)
                }
                Err(e) => return Err(e),
            };
            capture.insert(probe, output);
        }
        Ok(capture)
    }

    /// Read one device now.
    pub async fn collect(self: &Arc<Self>, id: i64) -> Result<()> {
        self.collect_with(id, &Logins::new(&self.stopped, &Used::default(), true)).await
    }

    /// Collect one device and store the result, whatever it is.
    async fn collect_with(self: &Arc<Self>, id: i64, logins: &Logins<'_>) -> Result<()> {
        let device = self.estate().get(id)?.device.clone();
        let _busy = self.lock_switch(&device).await;
        let login = logins.of(self.credential_of(&device)?);
        // Without a turn, nothing was learned about the device.
        let turn = login.turn().await?;
        let attempt = async {
            let cli = self.sign_in(&device).await;
            logins.done(turn, &cli);
            let mut cli = cli?;
            let capture = self.probe(&device, &mut cli).await;
            let security = cli.security().clone();
            cli.close().await;
            Ok::<_, Error>((capture?, security))
        };
        let (capture, security) = match attempt.await {
            Ok(v) => v,
            Err(e) => {
                self.store.with(|c| {
                    c.execute(
                        "UPDATE devices SET last_error = ?2, last_attempt = ?3 WHERE id = ?1",
                        params![id, serde_json::to_string(&e)?, Moment::now()],
                    )?;
                    Ok(())
                })?;
                self.refresh_device(id)?;
                return Err(e);
            }
        };
        let engine = self.clone();
        tokio::task::spawn_blocking(move || engine.ingest(id, &capture, Some(security), None))
            .await?
    }

    /// Store a capture: snapshot, configuration version, sightings and analysis. `plan` is
    /// the change that led to it, if there was one.
    pub(crate) fn ingest(
        &self,
        id: i64,
        capture: &Capture,
        security: Option<Security>,
        plan: Option<i64>,
    ) -> Result<()> {
        let now = Moment::now();
        let mut snapshot = assemble(capture, now);
        // The running configuration can hold secrets, so it leaves the snapshot here and is
        // only ever stored sealed.
        let mut text = Zeroizing::new(std::mem::take(&mut snapshot.config_text));
        let os = snapshot.facts.os;
        if capture.misses_vlans(os)
            && let Some((_, known)) = self.latest_config(id)?
        {
            // They could not be read this time, which does not mean that they are gone.
            let nodes = known.sections("vlan").cloned().collect();
            let vlans = Config { os, nodes }.render();
            text = Zeroizing::new(with_vlans(&text, os, &vlans).into_owned());
        }
        let text = (!text.trim().is_empty()).then_some(text);
        let config = text.as_ref().map(|t| Config::parse(t, snapshot.facts.os));
        let keep = self.settings().collection.clone();
        let site = self.settings().site_pattern.site(&snapshot.facts.hostname);
        let (config_id, sightings) = self.store.tx(|t| {
            let config_id = match (&config, &text) {
                (Some(c), Some(t2)) => Some(self.store_config(t, id, c, t2, now, plan, keep.keep_versions)?),
                _ => t
                    .query_row("SELECT MAX(id) FROM configs WHERE device_id = ?1", [id], |r| r.get(0))
                    .optional()?
                    .flatten(),
            };
            let sightings = store_sightings(t, id, &snapshot, now)?;
            let slim = Snapshot { ports: snapshot.ports.iter().map(without_config).collect(), ..snapshot.clone() };
            t.execute(
                "INSERT INTO snapshots(device_id, collected_at, day, body, config_id) VALUES (?1,?2,?3,?4,?5)
                 ON CONFLICT(device_id, day) DO UPDATE SET collected_at = ?2, body = ?4, config_id = ?5",
                params![id, now, now.day(), pack(&slim)?, config_id],
            )?;
            let oldest = now.day() - time::days(keep.keep_days.into());
            t.execute("DELETE FROM snapshots WHERE device_id = ?1 AND day < ?2", params![id, oldest])?;
            let f = &snapshot.facts;
            // A switch that was added by its address says here what it is called.
            t.execute(
                "UPDATE devices SET os = ?2, model = COALESCE(?3, model), version = COALESCE(?4, version), serial = COALESCE(?5, serial),
                   security = COALESCE(?6, security), last_error = NULL, last_attempt = ?7,
                   hostname = CASE WHEN hostname = address AND ?8 <> '' THEN ?8 ELSE hostname END,
                   site = CASE WHEN hostname = address AND site = '' THEN ?9 ELSE site END
                 WHERE id = ?1",
                params![
                    id, f.os.as_str(), f.model, f.version, f.serial,
                    security.as_ref().map(serde_json::to_string).transpose()?, now, f.hostname, site
                ],
            )?;
            Ok((config_id, sightings))
        })?;
        let view = self.analyze_snapshot(id, snapshot, config.as_ref(), &sightings, config_id, now);
        self.store_findings(id, &view, now)?;
        let device = self.store.with(|c| load_device(c, id))?;
        let mut estate = self.estate_mut();
        estate.put(Record { device, view: Some(Arc::new(view)) });
        let revision = estate.revision;
        drop(estate);
        self.emit(Event::Estate { revision, device_id: Some(id) });
        Ok(())
    }

    fn analyze_snapshot(
        &self,
        id: i64,
        snapshot: Snapshot,
        config: Option<&Config>,
        sightings: &HashMap<String, Observed>,
        config_id: Option<i64>,
        now: Moment,
    ) -> View {
        let (policy, settings, exceptions) = (self.policy(), self.settings(), self.exceptions());
        let cx = Context {
            policy: &policy,
            settings: &settings,
            exceptions: &exceptions,
            sightings,
            now,
        };
        let mut view = analyze(id, snapshot, config, &cx);
        view.config_id = config_id;
        view
    }

    /// Add a version if the configuration changed in meaning; otherwise note it was seen again.
    #[allow(clippy::too_many_arguments)]
    fn store_config(
        &self,
        c: &Connection,
        device: i64,
        config: &Config,
        text: &str,
        now: Moment,
        plan: Option<i64>,
        keep: u32,
    ) -> Result<i64> {
        let fingerprint = config.fingerprint();
        let last: Option<(i64, String, Vec<u8>)> = c
            .prepare_cached("SELECT id, fingerprint, sealed FROM configs WHERE device_id = ?1 ORDER BY id DESC LIMIT 1")?
            .query_row([device], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .optional()?;
        let (mut added, mut removed) = (0, 0);
        if let Some((id, known, sealed)) = &last {
            if *known == fingerprint {
                c.execute("UPDATE configs SET last_seen = ?2 WHERE id = ?1", params![id, now])?;
                return Ok(*id);
            }
            // The old version may be unreadable after a vault reset; the new one still counts.
            if let Ok(before) = open_config(self, device, sealed) {
                let diff = Config::parse(&before, config.os).diff(config);
                (added, removed) = (diff.added, diff.removed);
            }
        }
        c.execute(
            "INSERT INTO configs(device_id, fingerprint, first_seen, last_seen, lines, added, removed, plan, sealed) VALUES (?1,?2,?3,?3,?4,?5,?6,?7,?8)",
            params![
                device, fingerprint, now, config.line_count() as i64, added as i64, removed as i64, plan,
                seal_config(self, device, text)?
            ],
        )?;
        let id = c.last_insert_rowid();
        c.execute(
            "DELETE FROM configs WHERE device_id = ?1 AND id NOT IN (SELECT id FROM configs WHERE device_id = ?1 ORDER BY id DESC LIMIT ?2)",
            params![device, keep],
        )?;
        Ok(id)
    }

    fn store_findings(&self, id: i64, view: &View, now: Moment) -> Result<()> {
        let policy = self.policy();
        self.store.tx(|t| {
            let failing: Vec<&str> = view
                .results
                .iter()
                .filter(|r| r.fail > 0)
                .map(|r| policy.rules[usize::from(r.rule)].rule.id.as_str())
                .collect();
            for rule in &failing {
                t.prepare_cached(
                    "INSERT OR IGNORE INTO findings(device_id, rule, first_seen) VALUES (?1,?2,?3)",
                )?
                .execute(params![id, rule, now])?;
            }
            let known: Vec<String> = t
                .prepare_cached("SELECT rule FROM findings WHERE device_id = ?1")?
                .query_map([id], |r| r.get(0))?
                .collect::<Result<_, _>>()?;
            for fixed in known.iter().filter(|r| !failing.contains(&r.as_str())) {
                t.execute(
                    "DELETE FROM findings WHERE device_id = ?1 AND rule = ?2",
                    params![id, fixed],
                )?;
            }
            Ok(())
        })
    }

    /// Collect many devices at once, a limited number at a time.
    /// Read these devices. `by_hand` when a person asked for it, not a schedule.
    pub fn collect_many(
        self: &Arc<Self>,
        ids: Vec<i64>,
        title: String,
        by_hand: bool,
    ) -> Result<Job> {
        if ids.is_empty() {
            return Err(Error::invalid("There is nothing to read."));
        }
        let engine = self.clone();
        self.start_job("collect", title, None, move |p| async move {
            p.total(ids.len());
            let gate = Arc::new(Semaphore::new(engine.settings().collection.concurrency as usize));
            let used = Arc::new(Used::default());
            let mut tasks = JoinSet::new();
            for id in ids {
                let (engine, p, gate) = (engine.clone(), p.clone(), gate.clone());
                let used = used.clone();
                tasks.spawn(async move {
                    let logins = Logins::new(&engine.stopped, &used, by_hand);
                    let Ok(_slot) = gate.acquire().await else { return };
                    if p.cancel.is_cancelled() {
                        return;
                    }
                    let Ok(record) = engine.estate().get(id) else { return };
                    let name = record.device.hostname.clone();
                    p.begin(&name);
                    let result = tokio::select! {
                        r = engine.collect_with(id, &logins) => r,
                        () = p.cancel.cancelled() => return,
                    };
                    p.end(&name, Some(id), &result);
                });
            }
            while tasks.join_next().await.is_some() {}
            let engine = engine.clone();
            tokio::task::spawn_blocking(move || engine.record_metrics()).await?
        })
    }

    /// Rebuild the analysis of every device from what is stored: at start, and after a
    /// policy, setting or exception changed.
    pub fn reanalyze(&self) -> Result<()> {
        let devices = self.store.with(crate::inventory::load_devices)?;
        let now = Moment::now();
        let views: Vec<(Device, Option<View>)> = crate::in_parallel(&devices, |d| {
            let view = self.restore_view(d.id, now).unwrap_or_else(|e| {
                tracing::warn!(device = d.id, error = %e, "stored snapshot could not be used");
                None
            });
            Ok((d.clone(), view))
        })?;
        for (d, v) in &views {
            if let Some(v) = v {
                self.store_findings(d.id, v, now)?;
            }
        }
        let mut estate = self.estate_mut();
        estate.devices = views
            .into_iter()
            .map(|(device, v)| (device.id, Arc::new(Record { device, view: v.map(Arc::new) })))
            .collect();
        estate.revision += 1;
        let revision = estate.revision;
        drop(estate);
        self.emit(Event::Estate { revision, device_id: None });
        Ok(())
    }

    fn restore_view(&self, id: i64, now: Moment) -> Result<Option<View>> {
        let row: Option<(Vec<u8>, Option<i64>)> = self.store.with(|c| {
            Ok(c.prepare_cached("SELECT body, config_id FROM snapshots WHERE device_id = ?1 ORDER BY day DESC LIMIT 1")?
                .query_row([id], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?)
        })?;
        let Some((body, config_id)) = row else { return Ok(None) };
        let mut snapshot: Snapshot = unpack(&body)?;
        let config = match config_id {
            Some(v) => {
                self.config_version(v).ok().map(|(_, text)| Config::parse(&text, snapshot.facts.os))
            }
            None => None,
        };
        if let Some(c) = &config {
            for p in &mut snapshot.ports {
                p.config = c.effective_interface(&p.name);
            }
        }
        let sightings = self.store.with(|c| load_sightings(c, id))?;
        Ok(Some(self.analyze_snapshot(id, snapshot, config.as_ref(), &sightings, config_id, now)))
    }

    /// The stored text of one configuration version, and the device it belongs to.
    pub(crate) fn config_version(&self, version: i64) -> Result<(i64, Zeroizing<String>)> {
        let (device, sealed): (i64, Vec<u8>) = self.store.with(|c| {
            c.prepare_cached("SELECT device_id, sealed FROM configs WHERE id = ?1")?
                .query_row([version], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?
                .ok_or_else(|| Error::missing("configuration version"))
        })?;
        Ok((device, open_config(self, device, &sealed)?))
    }

    /// The newest configuration PRISM has for a device.
    pub(crate) fn latest_config(&self, device: i64) -> Result<Option<(i64, Config)>> {
        let record = self.estate().get(device)?;
        let os = record.view.as_ref().map_or(record.device.os, |v| v.facts.os);
        let newest: Option<i64> = self.store.with(|c| {
            Ok(c.query_row("SELECT MAX(id) FROM configs WHERE device_id = ?1", [device], |r| {
                r.get(0)
            })?)
        })?;
        newest.map(|v| Ok((v, Config::parse(&self.config_version(v)?.1, os)))).transpose()
    }

    /// One value per day and site, for trends and forecasts.
    pub fn record_metrics(&self) -> Result<()> {
        let (overview, invent) = {
            let estate = self.estate();
            let read = estate.devices.values().filter(|r| r.view.is_some()).count();
            // Only when all of it is simulated, and enough was read to speak for the whole.
            let invent = estate.devices.values().all(|r| r.device.lab)
                && read * 4 >= estate.devices.len() * 3;
            (estate.overview(&self.policy(), &self.settings(), Moment::now()), invent)
        };
        let today = Moment::now().local_day();
        let share =
            |part: u32, whole: u32| (whole > 0).then(|| f64::from(part) / f64::from(whole) * 100.0);
        let count = |name: &str| overview.identity.get(name).copied().unwrap_or(0);
        let applicable = count("compliant") + count("partial") + count("non-compliant");
        let ready = overview.reclaim.get("ready").copied().unwrap_or(0);
        let all = String::new;
        let mut measured: Vec<(String, &'static str, Option<f64>)> = vec![
            (all(), "used", share(overview.edge_used, overview.edge_ports)),
            (all(), "score", overview.score),
            (all(), "identity", share(count("compliant"), applicable)),
            (all(), "reclaimable", Some(f64::from(ready))),
            (all(), "watts", Some(overview.poe_watts)),
        ];
        for s in overview.sites {
            measured.push((s.site.clone(), "used", share(s.used, s.ports)));
            measured.push((s.site, "score", s.score));
        }
        let measured: Vec<(String, &'static str, f64)> = measured
            .into_iter()
            .filter_map(|(scope, name, v)| Some((scope, name, v.filter(|v| v.is_finite())?)))
            .collect();
        self.store.tx(|t| {
            for (scope, name, value) in &measured {
                t.prepare_cached("INSERT OR REPLACE INTO metrics(day, scope, name, value, simulated) VALUES (?1,?2,?3,?4,0)")?
                    .execute(params![today, scope, name, value])?;
            }
            if invent { Self::seed_history(t, today, &measured) } else { Ok(()) }
        })
    }

    pub(crate) fn audit_event(&self, action: &str, subject: &str, detail: serde_json::Value) {
        if let Err(e) = self.audit.append(&self.actor, action, subject, &detail) {
            tracing::error!(error = %e, action, "audit entry could not be written");
        }
    }

    /// Devices that a search finds, without those their source no longer lists.
    pub fn matching_devices(&self, query: &str) -> Result<Vec<i64>> {
        let q = parse_query::<DeviceRef>(query)?;
        let (stale, now) = (self.settings().guard.stale_after_hours, Moment::now());
        Ok(self
            .estate()
            .devices
            .values()
            .filter(|r| r.device.missing_since.is_none())
            .filter(|r| q.matches(&DeviceRef { record: r, freshness: r.freshness(stale, now) }))
            .map(|r| r.device.id)
            .collect())
    }

    /// Collect these devices, those a search finds, or everything.
    pub fn collect_some(
        self: &Arc<Self>,
        ids: Option<Vec<i64>>,
        query: Option<&str>,
    ) -> Result<Job> {
        let whole = ids.is_none() && query.is_none_or(|q| q.trim().is_empty());
        let ids = match ids {
            Some(ids) => ids,
            None => self.matching_devices(query.unwrap_or(""))?,
        };
        let title = match (whole, ids.as_slice()) {
            (_, []) => return Err(Error::invalid("There is no switch to read.")),
            (true, _) => "Read every switch".to_string(),
            (_, [one]) => format!("Read {}", self.estate().get(*one)?.device.hostname),
            (_, many) => format!("Read {} switches", many.len()),
        };
        self.audit_event("device.collect", &title, json!({ "devices": ids.len() }));
        self.collect_many(ids, title, true)
    }
}

fn without_config(p: &PortFacts) -> PortFacts {
    PortFacts { config: Vec::new(), ..p.clone() }
}

fn load_sightings(c: &Connection, device: i64) -> Result<HashMap<String, Observed>> {
    let mut q = c.prepare_cached("SELECT port, seen FROM sightings WHERE device_id = ?1")?;
    let rows = q.query_map([device], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    let mut out = HashMap::new();
    for row in rows {
        let (port, seen) = row?;
        out.insert(port, serde_json::from_str(&seen).unwrap_or_default());
    }
    Ok(out)
}

/// Remember when each port was last up, so idle time does not reset with the switch.
fn store_sightings(
    c: &Connection,
    device: i64,
    s: &Snapshot,
    now: Moment,
) -> Result<HashMap<String, Observed>> {
    let mut seen = load_sightings(c, device)?;
    let mut put = c.prepare_cached(
        "INSERT OR REPLACE INTO sightings(device_id, port, seen) VALUES (?1,?2,?3)",
    )?;
    for p in s.ports.iter().filter(|p| p.name.kind.is_physical() && p.status != PortStatus::Unknown)
    {
        let o = seen.entry(p.name.to_string()).or_default();
        let before = *o;
        if p.status == PortStatus::Connected {
            o.last_up = Some(now);
            o.down_since = None;
        } else if o.down_since.is_none() {
            o.down_since = Some(now);
        }
        if !p.macs.is_empty() {
            o.last_mac = Some(now);
        }
        if *o != before {
            put.execute(params![device, p.name.to_string(), serde_json::to_string(o)?])?;
        }
    }
    Ok(seen)
}
