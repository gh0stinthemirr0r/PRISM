//! Long-running work with progress, cancellation and a record of what failed.

use prism_core::time::Moment;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;
use ts_rs::TS;

use crate::error::{Code, Error, Result};
use crate::{Engine, Event};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum JobState {
    Running,
    Succeeded,
    /// Finished, but some items failed.
    Partial,
    Failed,
    Cancelled,
    /// PRISM closed while it was running.
    Interrupted,
}

impl JobState {
    fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Succeeded => "succeeded",
            Self::Partial => "partial",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Interrupted => "interrupted",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct JobFailure {
    pub label: String,
    pub device_id: Option<i64>,
    pub error: Error,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub id: i64,
    pub kind: String,
    pub title: String,
    /// The change this belongs to.
    pub plan: Option<i64>,
    pub state: JobState,
    pub actor: String,
    pub started_at: Moment,
    pub finished_at: Option<Moment>,
    pub total: u32,
    pub done: u32,
    /// What is being worked on right now.
    pub current: Vec<String>,
    pub failures: Vec<JobFailure>,
    pub message: Option<String>,
}

struct Running {
    job: Arc<Mutex<Job>>,
    cancel: CancellationToken,
}

#[derive(Default)]
pub struct Jobs {
    running: Mutex<BTreeMap<i64, Running>>,
    /// Nothing new starts while PRISM starts over.
    paused: AtomicBool,
}

/// While this exists, no job runs and none can be started.
pub(crate) struct Quiet(Arc<Engine>);

impl Drop for Quiet {
    fn drop(&mut self) {
        self.0.jobs.paused.store(false, Ordering::Release);
    }
}

/// Handed to the work itself, to report progress.
#[derive(Clone)]
pub struct Progress {
    pub id: i64,
    pub cancel: CancellationToken,
    job: Arc<Mutex<Job>>,
    engine: Arc<Engine>,
    last: Arc<Mutex<Instant>>,
}

impl Progress {
    fn update(&self, now: bool, f: impl FnOnce(&mut Job)) {
        let copy = {
            let mut job = self.job.lock().unwrap_or_else(PoisonError::into_inner);
            f(&mut job);
            // A thousand devices should not mean a thousand repaints.
            let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
            if !now && last.elapsed() < Duration::from_millis(120) {
                return;
            }
            *last = Instant::now();
            job.clone()
        };
        self.engine.emit(Event::Job { job: copy });
    }

    pub fn total(&self, n: usize) {
        self.update(true, |j| j.total = n as u32);
    }

    pub fn begin(&self, label: &str) {
        self.update(false, |j| j.current.push(label.to_string()));
    }

    pub fn end(&self, label: &str, device_id: Option<i64>, result: &Result<()>) {
        let error = result.as_ref().err().map(|e| e.clone().noted(label));
        self.update(false, |j| {
            j.current.retain(|c| c != label);
            j.done += 1;
            if let Some(error) = error {
                j.failures.push(JobFailure { label: label.into(), device_id, error });
            }
        });
    }

    pub fn message(&self, text: impl Into<String>) {
        let text = text.into();
        self.update(true, |j| j.message = Some(text));
    }

    /// Do something that can be dropped halfway. `None` when somebody stopped the job.
    pub async fn unless_stopped<T>(&self, work: impl Future<Output = T>) -> Option<T> {
        tokio::select! {
            out = work => Some(out),
            () = self.cancel.cancelled() => None,
        }
    }
}

impl Engine {
    /// Start work in the background. Returns as soon as it is registered.
    pub fn start_job<F, Fut>(
        self: &Arc<Self>,
        kind: &str,
        title: impl Into<String>,
        plan: Option<i64>,
        work: F,
    ) -> Result<Job>
    where
        F: FnOnce(Progress) -> Fut + Send + 'static,
        Fut: Future<Output = Result<()>> + Send + 'static,
    {
        let mut job = Job {
            id: 0,
            kind: kind.into(),
            title: title.into(),
            plan,
            state: JobState::Running,
            actor: self.actor.clone(),
            started_at: Moment::now(),
            finished_at: None,
            total: 0,
            done: 0,
            current: Vec::new(),
            failures: Vec::new(),
            message: None,
        };
        let mut running = self.jobs.running.lock().unwrap_or_else(PoisonError::into_inner);
        if self.jobs.paused.load(Ordering::Acquire) {
            return Err(Error::new(Code::Busy, "PRISM is starting over."));
        }
        job.id = self.store.tx(|t| {
            t.execute("INSERT INTO jobs(state, body) VALUES ('running', '')", [])?;
            let id = t.last_insert_rowid();
            // Complete from the start, in case PRISM does not live to see the end of it.
            let body = serde_json::to_string(&Job { id, ..job.clone() })?;
            t.execute("UPDATE jobs SET body = ?2 WHERE id = ?1", params![id, body])?;
            Ok(id)
        })?;
        let cancel = self.stop.child_token();
        let shared = Arc::new(Mutex::new(job.clone()));
        running.insert(job.id, Running { job: shared.clone(), cancel: cancel.clone() });
        drop(running);
        let progress = Progress {
            id: job.id,
            cancel: cancel.clone(),
            job: shared.clone(),
            engine: self.clone(),
            last: Arc::new(Mutex::new(Instant::now())),
        };
        self.emit(Event::Job { job: job.clone() });
        let engine = self.clone();
        let title = job.title.clone();
        tokio::spawn(async move {
            // A panic in one job must not take the engine with it.
            let result = tokio::spawn(work(progress))
                .await
                .unwrap_or_else(|e| Err(Error::internal(e)))
                .map_err(|e| e.noted(&title));
            let finished = {
                let mut j = shared.lock().unwrap_or_else(PoisonError::into_inner);
                j.current.clear();
                j.finished_at = Some(Moment::now());
                j.state = match &result {
                    _ if cancel.is_cancelled() => JobState::Cancelled,
                    Err(e) => {
                        j.message = Some(match &e.reference {
                            Some(r) => format!("{} Reference {r}, also in PRISM's log.", e.message),
                            None => e.message.clone(),
                        });
                        JobState::Failed
                    }
                    Ok(()) if j.failures.is_empty() => JobState::Succeeded,
                    Ok(()) if j.failures.len() as u32 >= j.total => JobState::Failed,
                    Ok(()) => JobState::Partial,
                };
                j.clone()
            };
            let saved = serde_json::to_string(&finished).map_err(Error::from).and_then(|body| {
                engine.store.with(|c| {
                    c.execute(
                        "UPDATE jobs SET state = ?2, body = ?3 WHERE id = ?1",
                        params![finished.id, finished.state.as_str(), body],
                    )?;
                    c.execute("DELETE FROM jobs WHERE id <= (SELECT MAX(id) FROM jobs) - 500", [])?;
                    Ok(())
                })
            });
            if let Err(e) = saved {
                tracing::error!(error = %e, detail = ?e.detail, "could not store a finished job");
            }
            engine.jobs.running.lock().unwrap_or_else(PoisonError::into_inner).remove(&finished.id);
            engine.emit(Event::Job { job: finished });
        });
        Ok(job)
    }

    pub fn cancel_job(&self, id: i64) -> Result<()> {
        let running = self.jobs.running.lock().unwrap_or_else(PoisonError::into_inner);
        running
            .get(&id)
            .ok_or_else(|| Error::new(Code::NotFound, "That job is no longer running."))?
            .cancel
            .cancel();
        Ok(())
    }

    pub(crate) fn has_jobs(&self) -> bool {
        !self.jobs.running.lock().unwrap_or_else(PoisonError::into_inner).is_empty()
    }

    pub fn running_jobs(&self) -> Vec<Job> {
        let running = self.jobs.running.lock().unwrap_or_else(PoisonError::into_inner);
        running
            .values()
            .map(|r| r.job.lock().unwrap_or_else(PoisonError::into_inner).clone())
            // A job is still listed for a moment after its end.
            .filter(|j| j.state == JobState::Running)
            .collect()
    }

    /// The change that is being carried out, if there is one.
    pub fn running_change(&self) -> Option<Job> {
        self.running_jobs().into_iter().find(|j| j.kind == "change")
    }

    /// Stop everything that runs. A change is never cut off in the middle, so while one is
    /// being carried out this is refused.
    pub(crate) async fn quiet(self: &Arc<Self>) -> Result<Quiet> {
        let running = || self.jobs.running.lock().unwrap_or_else(PoisonError::into_inner);
        self.jobs.paused.store(true, Ordering::Release);
        let quiet = Quiet(self.clone());
        if self.running_change().is_some() {
            return Err(Error::new(Code::Busy, "A change is being carried out.")
                .hint("PRISM always finishes a switch it has started. Try again after that."));
        }
        running().values().for_each(|r| r.cancel.cancel());
        for _ in 0..500 {
            if running().is_empty() {
                return Ok(quiet);
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        Err(Error::new(Code::Busy, "Something is still running.").hint("Try again in a moment."))
    }

    pub fn job(&self, id: i64) -> Result<Job> {
        if let Some(r) = self.jobs.running.lock().unwrap_or_else(PoisonError::into_inner).get(&id) {
            return Ok(r.job.lock().unwrap_or_else(PoisonError::into_inner).clone());
        }
        let body: Option<String> = self.store.with(|c| {
            Ok(c.query_row("SELECT body FROM jobs WHERE id = ?1", [id], |r| r.get(0)).optional()?)
        })?;
        Ok(serde_json::from_str(&body.ok_or_else(|| Error::missing("job"))?)?)
    }

    /// Running jobs first, then the most recent ones.
    pub fn list_jobs(&self, limit: u32) -> Result<Vec<Job>> {
        let mut out: Vec<Job> = self
            .jobs
            .running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .rev()
            .map(|r| r.job.lock().unwrap_or_else(PoisonError::into_inner).clone())
            .collect();
        let past: Vec<String> = self.store.with(|c| {
            let mut q = c.prepare_cached(
                "SELECT body FROM jobs WHERE state != 'running' ORDER BY id DESC LIMIT ?1",
            )?;
            Ok(q.query_map([limit.min(500)], |r| r.get(0))?.collect::<Result<_, _>>()?)
        })?;
        out.extend(past.iter().filter_map(|b| serde_json::from_str(b).ok()));
        Ok(out)
    }

    /// Wait for a job to end. For the command line, schedules and tests.
    pub async fn wait_job(&self, id: i64) -> Result<Job> {
        loop {
            let job = self.job(id)?;
            if job.state != JobState::Running {
                return Ok(job);
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Jobs that were running when PRISM last closed did not finish.
    pub(crate) fn close_stale_jobs(&self) -> Result<()> {
        self.store.tx(|t| {
            let stale: Vec<String> = t
                .prepare("SELECT body FROM jobs WHERE state = 'running'")?
                .query_map([], |r| r.get(0))?
                .collect::<Result<_, _>>()?;
            for body in stale {
                let mut job: Job = serde_json::from_str(&body)?;
                job.state = JobState::Interrupted;
                job.finished_at = Some(Moment::now());
                job.message = Some("PRISM was closed while this was running.".into());
                t.execute(
                    "UPDATE jobs SET state = 'interrupted', body = ?2 WHERE id = ?1",
                    params![job.id, serde_json::to_string(&job)?],
                )?;
            }
            Ok(())
        })
    }
}
