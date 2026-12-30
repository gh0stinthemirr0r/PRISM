//! Schedules, reports and exports.

use crate::common::{Bench, input, park, schedule};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use prism_core::time::{self, Moment};
use prism_engine::change::{PlanState, PortKey, Window, verify_evidence};
use prism_engine::error::Code;
use prism_engine::export::{ExportInput, Format, ReportKind};
use prism_engine::jobs::JobState;
use prism_engine::schedule::{ScheduleInput, Task};

fn export(kind: ReportKind, format: Format) -> ExportInput {
    ExportInput { kind, format, query: String::new(), id: None }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_schedule_runs_when_due_and_not_before() {
    let bench = Bench::with(&[]).await;
    let e = &bench.engine;
    let id = e
        .save_schedule(&schedule("Nightly", Task::Collect { query: "device:HQ-ASW01".into() }))
        .unwrap();
    let s = e.schedules().unwrap().remove(0);
    assert!(s.next_run.unwrap() > Moment::now() && !s.timing.is_empty());

    assert_eq!(e.tick(Moment::now(), false).unwrap(), 0, "nothing is due");
    let due = s.next_run.unwrap() + time::seconds(5);
    assert_eq!(e.tick(due, false).unwrap(), 1);
    let s = e.schedules().unwrap().remove(0);
    assert!(s.next_run.unwrap() > due, "the next run moves on");
    let job = e.wait_job(s.last_job.unwrap()).await.unwrap();
    assert_eq!(
        (job.state, job.total),
        (JobState::Succeeded, 1),
        "only the device that matches: {job:?}"
    );
    assert!(e.estate().get(bench.id("HQ-ASW01")).unwrap().view.is_some());
    assert_eq!(e.tick(due, false).unwrap(), 0, "one opening, one run");

    // Turned off, it stays off.
    e.save_schedule(&ScheduleInput { id: Some(id), enabled: false, ..s.input }).unwrap();
    assert_eq!(e.tick(due + time::days(9), false).unwrap(), 0);
    e.remove_schedule(id).unwrap();
    assert_eq!(e.remove_schedule(id).unwrap_err().code, Code::NotFound);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_missed_run_is_caught_up_only_when_asked() {
    let bench = Bench::with(&[]).await;
    let e = &bench.engine;
    let task = || Task::Collect { query: "device:HQ-ASW01".into() };
    e.save_schedule(&schedule("Leave it", task())).unwrap();
    e.save_schedule(&ScheduleInput { catch_up: true, ..schedule("Catch up", task()) }).unwrap();
    // PRISM starts two hours after both were due.
    let late = e.schedules().unwrap()[0].next_run.unwrap() + time::hours(2);
    assert_eq!(e.tick(late, true).unwrap(), 1);
    let ran: Vec<_> = e
        .schedules()
        .unwrap()
        .into_iter()
        .filter(|s| s.last_run.is_some())
        .map(|s| s.input.name)
        .collect();
    assert_eq!(ran, ["Catch up"]);
    assert!(
        e.audit.list("schedule.skip", None, 5).unwrap().iter().any(|x| x.subject == "Leave it"),
        "skipping leaves a trace"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_approved_plan_starts_by_itself_when_its_window_opens() {
    let bench = Bench::with(&["HQ-ASW01"]).await;
    let e = &bench.engine;
    let id = bench.id("HQ-ASW01");
    let port = {
        let estate = e.estate();
        let q = prism_engine::estate::parse_query::<prism_engine::estate::PortRef>("reclaim:ready")
            .unwrap();
        let policy = e.policy();
        estate.select(&q, &policy).next().expect("a port to park").port.facts.name.to_string()
    };
    let (from, until) = (Moment::now() + time::minutes(10), Moment::now() + time::hours(2));
    let mut request = input("Park tonight", park());
    request.ports = vec![PortKey { device_id: id, port }];
    request.window = Some(Window { from, until, automatic: true });
    let plan = e.create_plan(&request).unwrap();

    assert_eq!(e.tick(from + time::minutes(1), false).unwrap(), 0, "not approved, so not started");
    e.approve_lab_plan(plan.id).unwrap();
    assert_eq!(e.tick(from - time::minutes(1), false).unwrap(), 0, "the window is still closed");
    // The clock of the check itself is real, so opening it for a test means moving the window.
    assert_eq!(
        e.tick(from + time::minutes(1), false).unwrap(),
        0,
        "the engine checks the real time again"
    );
    assert_eq!(e.plan(plan.id).unwrap().status.state, PlanState::Approved);

    let mut now = request.clone();
    now.window = Some(Window { from: Moment::now() - time::seconds(1), until, automatic: true });
    let plan = e.create_plan(&now).unwrap();
    e.approve_lab_plan(plan.id).unwrap();
    assert_eq!(e.tick(Moment::now(), false).unwrap(), 1);
    let job = e.plan(plan.id).unwrap().status.job.expect("job");
    e.wait_job(job).await.unwrap();
    assert_eq!(e.plan(plan.id).unwrap().status.state, PlanState::Completed);
    assert_eq!(e.tick(Moment::now(), false).unwrap(), 0, "a plan runs once");
}

#[tokio::test(flavor = "multi_thread")]
async fn every_report_can_be_made_in_every_format_it_offers() {
    let bench = Bench::with(&["HQ-ASW01"]).await;
    let e = &bench.engine;
    let text = |f: prism_engine::export::ExportFile| {
        String::from_utf8(B64.decode(f.base64).unwrap()).unwrap()
    };
    for kind in [
        ReportKind::Devices,
        ReportKind::Ports,
        ReportKind::Compliance,
        ReportKind::Reclaim,
        ReportKind::Audit,
    ] {
        let csv = text(e.build_export(&export(kind, Format::Csv)).unwrap());
        assert!(csv.lines().count() > 1, "{kind:?} has rows");
        let json: serde_json::Value =
            serde_json::from_str(&text(e.build_export(&export(kind, Format::Json)).unwrap()))
                .unwrap();
        assert_eq!(
            json["rows"].as_array().unwrap().len(),
            csv.lines().count() - 1 + usize::from(kind == ReportKind::Audit),
            "{kind:?}"
        );
        assert!(
            text(e.build_export(&export(kind, Format::Html)).unwrap())
                .starts_with("<!doctype html>")
        );
        let xlsx = B64.decode(e.build_export(&export(kind, Format::Xlsx)).unwrap().base64).unwrap();
        assert!(xlsx.starts_with(b"PK"), "{kind:?}");
    }
    let version = e.device_detail(bench.id("HQ-ASW01")).unwrap().config_id.unwrap();
    let config = e
        .build_export(&ExportInput {
            id: Some(version),
            ..export(ReportKind::Config, Format::Text)
        })
        .unwrap();
    assert!(config.name.starts_with("HQ-ASW01-v"));
    assert!(text(config).contains("hostname HQ-ASW01"));
    assert!(
        e.build_export(&export(ReportKind::Evidence, Format::Json)).is_err(),
        "it needs a plan"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn exported_evidence_stands_on_its_own() {
    let bench = Bench::with(&["HQ-ASW01"]).await;
    let e = &bench.engine;
    let mut request = input("Note", crate::common::custom(&["banner motd ^PRISM test^"]));
    request.devices = vec![bench.id("HQ-ASW01")];
    let plan = e.create_plan(&request).unwrap();
    let plan = bench.run(&plan).await;
    assert_eq!(plan.status.state, PlanState::Completed, "{:?}", plan.runs);
    let file = e
        .build_export(&ExportInput {
            id: Some(plan.id),
            ..export(ReportKind::Evidence, Format::Json)
        })
        .unwrap();
    let text = String::from_utf8(B64.decode(file.base64).unwrap()).unwrap();
    let report = verify_evidence(&text).unwrap();
    assert!(report.trustworthy(), "{:?}", report.checks);
}

#[tokio::test(flavor = "multi_thread")]
async fn scheduled_reports_are_kept_and_only_they_can_be_read() {
    let bench = Bench::with(&["HQ-ASW01"]).await;
    let e = &bench.engine;
    let task = Task::Report {
        report: ReportKind::Ports,
        format: Format::Csv,
        query: "status:connected".into(),
    };
    let id = e.save_schedule(&schedule("Weekly ports / all", task)).unwrap();
    assert!(e.audit.list("export", None, 5).unwrap().is_empty(), "trying it out saves nothing");
    let job = e.run_schedule(id).unwrap();
    let job = e.wait_job(job.id).await.unwrap();
    assert_eq!(job.state, JobState::Succeeded, "{job:?}");
    let reports = e.reports().unwrap();
    assert_eq!(reports.len(), 1);
    assert!(reports[0].name.starts_with("Weekly-ports-all-"), "{}", reports[0].name);
    let written = &e.audit.list("schedule.report", None, 5).unwrap()[0];
    assert_eq!(written.subject, "Weekly ports / all");
    let read = |name: &str| {
        let input = ExportInput {
            kind: ReportKind::Report,
            format: Format::Csv,
            query: name.into(),
            id: None,
        };
        e.build_export(&input)
    };
    assert!(B64.decode(read(&reports[0].name).unwrap().base64).unwrap().len() > 100);
    for elsewhere in ["../prism.db", "..\\prism.db", "C:\\Windows\\win.ini", "/etc/passwd"] {
        assert_eq!(read(elsewhere).unwrap_err().code, Code::NotFound, "{elsewhere}");
    }
    let bad = Task::Report {
        report: ReportKind::Ports,
        format: Format::Csv,
        query: "stat:connected".into(),
    };
    assert!(
        e.save_schedule(&schedule("Typo", bad)).is_err(),
        "a mistake shows up now, not at three in the morning"
    );
    // One pack or one plan is something to save once, not every night.
    for report in [ReportKind::Pack, ReportKind::Evidence, ReportKind::Report, ReportKind::Config] {
        let task = Task::Report { report, format: Format::Json, query: "exposure".into() };
        let refused = e.save_schedule(&schedule("Once", task)).unwrap_err();
        assert_eq!(refused.code, Code::Invalid, "{report:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn snippets_and_views_are_kept() {
    let bench = Bench::new();
    let e = &bench.engine;
    let all = e.snippets().unwrap();
    assert!(all.len() > 500, "{}", all.len());
    assert!(all.iter().any(|s| s.warning.is_some()) && all.iter().any(|s| s.warning.is_none()));
    let everyday: Vec<_> = all.iter().filter(|s| s.favorite).collect();
    assert_eq!(everyday.len(), 10, "what everybody needs is at hand from the start");
    assert!(everyday.iter().all(|s| s.warning.is_none()));
    let unwanted = everyday[0].clone();
    e.favor_snippet(unwanted.id, false).unwrap();
    let first = all.iter().find(|s| !s.favorite).unwrap().clone();
    e.favor_snippet(first.id, true).unwrap();
    assert!(e.remove_snippet(first.id).is_err(), "built-in snippets stay");
    let mine = prism_engine::library::SnippetInput {
        id: None,
        name: "Mine".into(),
        category: "Ours".into(),
        command: "show clock".into(),
        description: String::new(),
    };
    let id = e.save_snippet(&mine).unwrap();
    let again = bench.reopen().await;
    let kept = again.snippets().unwrap();
    assert_eq!(kept.len(), all.len() + 1);
    assert!(kept.iter().any(|s| s.command == first.command && s.favorite));
    assert!(kept.iter().any(|s| s.command == unwanted.command && !s.favorite), "it stays that way");
    again.remove_snippet(id).unwrap();

    let view = |name: &str, q: &str| prism_engine::library::SavedView {
        id: 0,
        name: name.into(),
        page: "ports".into(),
        body: serde_json::json!({ "query": q }),
    };
    let a = e.save_view(&view("Idle", "idle:>90")).unwrap();
    assert_eq!(e.save_view(&view("Idle", "idle:>180")).unwrap(), a, "the same name replaces");
    assert_eq!(e.views().unwrap()[0].body["query"], "idle:>180");
    e.remove_view(a).unwrap();
}
