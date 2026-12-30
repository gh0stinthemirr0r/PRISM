//! Work that happens on its own: collections, synchronization, reports and plans
//! whose change window opens.

use croner::parser::{CronParser, Seconds};
use jiff::tz::TimeZone;
use prism_core::time::{self, Day, Moment};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::Arc;
use ts_rs::TS;

use crate::change::PlanState;
use crate::error::{Error, Result};
use crate::estate::{DeviceRef, parse_query};
use crate::export::{ExportInput, Format, ReportKind};
use crate::jobs::{Job, JobState};
use crate::{Engine, Event};

const TICK: std::time::Duration = std::time::Duration::from_secs(15);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Task {
    /// Collect every device that matches a search. Empty means all of them.
    Collect {
        query: String,
    },
    Sync {
        source: i64,
    },
    /// Write a report into PRISM's own reports folder.
    Report {
        report: ReportKind,
        format: Format,
        query: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(optional_fields = nullable)]
pub struct ScheduleInput {
    pub id: Option<i64>,
    pub name: String,
    pub task: Task,
    /// Minute, hour, day of month, month, day of week.
    pub cron: String,
    pub timezone: String,
    /// Skip every second week.
    #[serde(default)]
    pub every_other_week: bool,
    /// Run once at start-up if PRISM was closed when it was due.
    #[serde(default)]
    pub catch_up: bool,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Schedule {
    #[serde(flatten)]
    pub input: ScheduleInput,
    /// The timing in words.
    pub timing: String,
    pub next_run: Option<Moment>,
    pub last_run: Option<Moment>,
    pub last_job: Option<i64>,
    pub last_state: Option<JobState>,
}

fn week(day: Day) -> i64 {
    // Weeks since a Monday, so parity does not jump at the end of a 53-week year.
    day.duration_since(Day::constant(1970, 1, 5)).as_hours().div_euclid(7 * 24)
}

impl ScheduleInput {
    fn cron(&self) -> Result<croner::Cron> {
        CronParser::builder().seconds(Seconds::Disallowed).build().parse(self.cron.trim()).map_err(
            |e| {
                Error::invalid("The timing is not a valid cron expression.")
                    .hint("Use five fields: minute, hour, day of month, month, day of week.")
                    .detail(e)
            },
        )
    }

    fn zone(&self) -> Result<TimeZone> {
        TimeZone::get(&self.timezone)
            .map_err(|_| Error::invalid(format!("\"{}\" is not a known time zone.", self.timezone)))
    }

    /// The first time after `after` that this should run.
    pub fn next_after(&self, after: Moment) -> Result<Moment> {
        let (cron, zone) = (self.cron()?, self.zone()?);
        let mut at = after.in_zone(zone);
        for _ in 0..20_000 {
            at = cron
                .find_next_occurrence(&at, false)
                .map_err(|e| Error::invalid("This timing never comes round.").detail(e))?;
            if !self.every_other_week || week(at.date()) % 2 == 0 {
                return Ok(at.timestamp().into());
            }
        }
        Err(Error::invalid("This timing never comes round."))
    }
}

type Row = (ScheduleInput, Option<Moment>, Option<Moment>, Option<i64>);

fn load(c: &Connection) -> Result<Vec<Row>> {
    let mut q = c.prepare_cached(
        "SELECT id, name, body, enabled, next_run, last_run, last_job FROM schedules ORDER BY name",
    )?;
    let rows = q.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, bool>(3)?,
            r.get(4)?,
            r.get(5)?,
            r.get(6)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (id, name, body, enabled, next, last, job) = row?;
        let Ok(input) = serde_json::from_str::<ScheduleInput>(&body) else { continue };
        out.push((ScheduleInput { id: Some(id), name, enabled, ..input }, next, last, job));
    }
    Ok(out)
}

impl Engine {
    pub fn schedules(&self) -> Result<Vec<Schedule>> {
        let rows = self.store.with(load)?;
        Ok(rows
            .into_iter()
            .map(|(input, next_run, last_run, last_job)| Schedule {
                timing: input.cron().map(|c| c.describe()).unwrap_or_default(),
                next_run: next_run.filter(|_| input.enabled),
                last_run,
                last_job,
                last_state: last_job.and_then(|j| self.job(j).ok()).map(|j| j.state),
                input,
            })
            .collect())
    }

    /// When a schedule would run, before it is saved.
    pub fn preview_schedule(&self, input: &ScheduleInput) -> Result<Vec<Moment>> {
        let mut at = Moment::now();
        (0..5)
            .map(|_| {
                at = input.next_after(at)?;
                Ok(at)
            })
            .collect()
    }

    pub fn save_schedule(&self, input: &ScheduleInput) -> Result<i64> {
        let name = input.name.trim();
        if name.is_empty() || name.chars().count() > 80 {
            return Err(Error::invalid("Give the schedule a name of up to 80 characters."));
        }
        let next = input.next_after(Moment::now())?;
        match &input.task {
            Task::Collect { query } => drop(parse_query::<DeviceRef>(query)?),
            Task::Sync { source } => drop(self.source(*source)?),
            Task::Report { report, .. } if !report.repeats() => {
                return Err(Error::invalid("This is not a report that a schedule can write."));
            }
            // Written once and thrown away, so a search that does not work is refused here.
            Task::Report { report, format, query } => drop(self.build(&ExportInput {
                kind: *report,
                format: *format,
                query: query.clone(),
                id: None,
            })?),
        }
        let body = serde_json::to_string(input)?;
        let id = self.store.tx(|t| {
            let id = match input.id {
                Some(id) => {
                    t.execute(
                        "UPDATE schedules SET name = ?2, body = ?3, enabled = ?4, next_run = ?5 WHERE id = ?1",
                        params![id, name, body, input.enabled, next],
                    )?;
                    id
                }
                None => {
                    t.execute(
                        "INSERT INTO schedules(name, body, enabled, next_run) VALUES (?1,?2,?3,?4)",
                        params![name, body, input.enabled, next],
                    )?;
                    t.last_insert_rowid()
                }
            };
            self.audit.append_in(t, &self.actor, "schedule.save", name, &json!({ "cron": input.cron, "task": input.task }))?;
            Ok(id)
        })?;
        self.changed("schedules");
        Ok(id)
    }

    pub fn remove_schedule(&self, id: i64) -> Result<()> {
        self.store.tx(|t| {
            let name: Option<String> = t
                .query_row("SELECT name FROM schedules WHERE id = ?1", [id], |r| r.get(0))
                .optional()?;
            t.execute("DELETE FROM schedules WHERE id = ?1", [id])?;
            self.audit.append_in(
                t,
                &self.actor,
                "schedule.remove",
                &name.ok_or_else(|| Error::missing("schedule"))?,
                &json!({}),
            )?;
            Ok(())
        })?;
        self.changed("schedules");
        Ok(())
    }

    /// Run a schedule now, whatever its timing says.
    pub fn run_schedule(self: &Arc<Self>, id: i64) -> Result<Job> {
        self.start_schedule(id, true)
    }

    fn start_schedule(self: &Arc<Self>, id: i64, by_hand: bool) -> Result<Job> {
        let (input, ..) = self
            .store
            .with(load)?
            .into_iter()
            .find(|(s, ..)| s.id == Some(id))
            .ok_or_else(|| Error::missing("schedule"))?;
        let job = match &input.task {
            Task::Collect { query } => {
                self.collect_many(self.matching_devices(query)?, input.name.clone(), by_hand)?
            }
            Task::Sync { source } => self.sync_source(*source)?,
            Task::Report { report, format, query } => {
                let request =
                    ExportInput { kind: *report, format: *format, query: query.clone(), id: None };
                let (engine, name) = (self.clone(), input.name.clone());
                self.start_job("report", input.name.clone(), None, move |p| async move {
                    p.total(1);
                    let file =
                        tokio::task::spawn_blocking(move || engine.write_report(&name, &request))
                            .await??;
                    p.end(&file, None, &Ok(()));
                    p.message(format!("Saved as {file}"));
                    Ok(())
                })?
            }
        };
        self.store.with(|c| {
            c.execute(
                "UPDATE schedules SET last_run = ?2, last_job = ?3 WHERE id = ?1",
                params![id, Moment::now(), job.id],
            )?;
            Ok(())
        })?;
        self.changed("schedules");
        Ok(job)
    }

    /// Start whatever is due. Returns how many things were started.
    pub fn tick(self: &Arc<Self>, now: Moment, starting: bool) -> Result<usize> {
        if !self.vault.is_ready() {
            // Without credentials everything would fail. It waits until someone unlocks PRISM.
            return Ok(0);
        }
        let mut started = 0;
        for (input, next, _, last_job) in self.store.with(load)? {
            let Some(id) = input.id else { continue };
            let Some(due) = next.filter(|n| input.enabled && *n <= now) else { continue };
            let upcoming = input.next_after(now).ok();
            self.store.with(|c| {
                c.execute(
                    "UPDATE schedules SET next_run = ?2 WHERE id = ?1",
                    params![id, upcoming],
                )?;
                Ok(())
            })?;
            let missed = starting && now - due > time::minutes(5);
            let busy = last_job
                .and_then(|j| self.job(j).ok())
                .is_some_and(|j| j.state == JobState::Running);
            if (missed && !input.catch_up) || busy {
                self.audit_event(
                    "schedule.skip",
                    &input.name,
                    json!({ "missed": missed, "busy": busy }),
                );
                continue;
            }
            match self.start_schedule(id, false) {
                Ok(_) => started += 1,
                Err(e) => {
                    tracing::warn!(schedule = %input.name, error = %e, "a schedule could not run");
                    self.audit_event("schedule.fail", &input.name, json!({ "error": e.message }));
                }
            }
        }
        for plan in self.plans(1000)?.into_iter().filter(|p| p.state == PlanState::Approved) {
            let Some(w) = plan.window.filter(|w| w.automatic && w.from <= now && now < w.until)
            else {
                continue;
            };
            match self.run_plan(plan.id) {
                Ok(_) => started += 1,
                // Tried every tick until the window closes, so one line per opening is enough.
                Err(e) if now - w.from < time::seconds(30) => {
                    self.audit_event(
                        "plan.start-refused",
                        &plan.title,
                        json!({ "plan": plan.id, "error": e.message }),
                    );
                }
                Err(_) => {}
            }
        }
        Ok(started)
    }

    /// Keep schedules, windows and time-dependent analysis going until shut down.
    pub fn start_background(self: &Arc<Self>) {
        let engine = self.clone();
        tokio::spawn(async move {
            let mut starting = true;
            let mut day = Moment::now().day();
            let mut live = engine.live().ok().flatten().is_some();
            loop {
                let now = Moment::now();
                if let Err(e) = engine.tick(now, starting) {
                    tracing::error!(error = %e, detail = ?e.detail, "schedules could not be checked");
                }
                starting &= !engine.vault.is_ready();
                // Idle days grow and exceptions run out even when nothing is collected.
                if now.day() != day {
                    day = now.day();
                    let engine = engine.clone();
                    let done = tokio::task::spawn_blocking(move || engine.reanalyze()).await;
                    if let Ok(Err(e)) = done {
                        tracing::error!(error = %e, "the daily analysis failed");
                    }
                }
                let open = engine.live().ok().flatten().is_some();
                if live != open {
                    live = open;
                    engine.emit(Event::Changed { what: "live".into() });
                }
                tokio::select! {
                    () = tokio::time::sleep(TICK) => {}
                    () = engine.stop.cancelled() => return,
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schedule(cron: &str, zone: &str) -> ScheduleInput {
        ScheduleInput {
            id: None,
            name: "Nightly".into(),
            task: Task::Collect { query: String::new() },
            cron: cron.into(),
            timezone: zone.into(),
            every_other_week: false,
            catch_up: false,
            enabled: true,
        }
    }

    #[test]
    fn local_time_is_kept_across_daylight_saving() {
        let s = schedule("30 2 * * *", "America/New_York");
        // 2026-03-08: clocks go from 02:00 to 03:00, so 02:30 does not exist that day.
        let mut at: Moment = "2026-03-06T12:00:00Z".parse().unwrap();
        let mut local = Vec::new();
        for _ in 0..4 {
            at = s.next_after(at).unwrap();
            local.push(at.in_zone(s.zone().unwrap()).strftime("%m-%d %H:%M").to_string());
        }
        assert_eq!(local[0], "03-07 02:30");
        assert_eq!(local[1][..5], *"03-08", "a run is never lost: {local:?}");
        assert_eq!(local[2], "03-09 02:30");
    }

    #[test]
    fn every_other_week_stays_even_across_new_year() {
        let s = ScheduleInput { every_other_week: true, ..schedule("0 6 * * 1", "Europe/Berlin") };
        let mut at: Moment = "2026-11-01T00:00:00Z".parse().unwrap();
        let mut runs = Vec::new();
        for _ in 0..8 {
            at = s.next_after(at).unwrap();
            runs.push(at.day());
        }
        assert!(runs.windows(2).all(|w| w[1].duration_since(w[0]) == time::days(14)), "{runs:?}");
    }

    #[test]
    fn nonsense_is_refused_with_a_reason() {
        for (cron, zone) in [
            ("61 * * * *", "UTC"),
            ("* * *", "UTC"),
            ("0 0 30 2 *", "UTC"),
            ("0 0 * * *", "Mars/Base"),
            ("* * * * * *", "UTC"),
        ] {
            assert!(schedule(cron, zone).next_after(Moment::now()).is_err(), "{cron} {zone}");
        }
    }
}
