//! An engine connected to a fresh simulated network.

use prism_core::change::{Intent, PlanOptions};
use prism_engine::change::{Plan, PlanInput};
use prism_engine::jobs::Job;
use prism_engine::schedule::{ScheduleInput, Task};
use prism_engine::vault::KeyStore;
use prism_engine::{Engine, Options};
use std::sync::Arc;
use std::time::Duration;

pub struct Bench {
    pub engine: Arc<Engine>,
    pub dir: tempfile::TempDir,
    pub keys: KeyStore,
}

impl Bench {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().expect("temporary folder");
        let keys = KeyStore::memory();
        let engine = Engine::open(Options::at(dir.path(), keys.clone())).expect("engine");
        Self { engine, dir, keys }
    }

    /// What someone would find after closing PRISM and starting it again.
    pub async fn reopen(&self) -> Arc<Engine> {
        self.engine.close(Duration::from_secs(5)).await;
        Engine::open(Options::at(self.dir.path(), self.keys.clone())).expect("engine")
    }

    /// With the lab running and these devices collected.
    pub async fn with(devices: &[&str]) -> Self {
        let bench = Self::new();
        let options =
            prism_lab::Options { latency: Duration::ZERO, ..prism_lab::Options::default() };
        bench.engine.start_lab(options).await.expect("lab");
        for d in devices {
            bench.engine.collect(bench.id(d)).await.expect("collected");
        }
        bench
    }

    pub fn id(&self, hostname: &str) -> i64 {
        let estate = self.engine.estate();
        estate.devices.values().find(|r| r.device.hostname == hostname).expect("device").device.id
    }

    pub async fn finish(&self, job: Job) -> Job {
        self.engine.wait_job(job.id).await.expect("job")
    }

    /// Approve as the author and run to the end.
    pub async fn run(&self, plan: &Plan) -> Plan {
        self.engine.approve_lab_plan(plan.id).expect("approved");
        let job = self.engine.run_plan(plan.id).expect("started");
        self.finish(job).await;
        self.engine.plan(plan.id).expect("plan")
    }
}

pub fn input(title: &str, intent: Intent) -> PlanInput {
    PlanInput {
        title: title.into(),
        reason: "Test".into(),
        ticket: String::new(),
        intent,
        options: PlanOptions::default(),
        ports: Vec::new(),
        devices: Vec::new(),
        query: None,
        window: None,
    }
}

pub fn schedule(name: &str, task: Task) -> ScheduleInput {
    ScheduleInput {
        id: None,
        name: name.into(),
        task,
        cron: "0 3 * * *".into(),
        timezone: "Europe/Berlin".into(),
        every_other_week: false,
        catch_up: false,
        enabled: true,
    }
}

pub fn park() -> Intent {
    Intent::Park { vlan: None, note: "CHG1".into() }
}

pub fn custom(commands: &[&str]) -> Intent {
    Intent::Custom {
        commands: commands.iter().map(|c| (*c).to_string()).collect(),
        per_port: false,
    }
}
