//! The engine against the simulated network, over real SSH and HTTPS.

use crate::common::schedule;
use prism_core::analysis::Reclaim;
use prism_core::model::{OsFamily, Severity};
use prism_core::time::{self, Moment};
use prism_engine::error::Code;
use prism_engine::estate::{Freshness, ReclaimSite, Search};
use prism_engine::inventory::{
    AlgorithmChoice, CredentialInput, DeviceInput, SourceInput, SourceKind,
};
use prism_engine::jobs::JobState;
use prism_engine::schedule::Task;
use prism_engine::tls::{TRUST, TlsPolicy};
use prism_engine::vault::KeyStore;
use prism_engine::{Engine, Options};
use std::sync::Arc;
use std::time::Duration;

fn lab_options() -> prism_lab::Options {
    prism_lab::Options { latency: Duration::ZERO, ..prism_lab::Options::default() }
}

async fn engine() -> (Arc<Engine>, tempfile::TempDir) {
    let dir = tempfile::tempdir().expect("temporary folder");
    let engine = Engine::open(Options::at(dir.path(), KeyStore::memory())).expect("engine");
    (engine, dir)
}

fn search(query: &str) -> Search {
    Search { query: query.into(), limit: 5000, ..Search::default() }
}

#[tokio::test(flavor = "multi_thread")]
async fn collects_the_whole_estate_and_reports_what_failed() {
    let (engine, _dir) = engine().await;
    let status = engine.start_lab(lab_options()).await.expect("lab");
    assert_eq!(status.devices, 24);
    assert_eq!(engine.estate().devices.len(), 24, "Catalyst Center plus the data center");

    let job = engine.collect_some(None, None).expect("job");
    let job = engine.wait_job(job.id).await.expect("finished");
    assert_eq!(job.state, JobState::Partial, "{:?}", job.message);
    assert_eq!((job.total, job.done), (24, 24));
    let mut failed: Vec<(&str, Code)> =
        job.failures.iter().map(|f| (f.label.as_str(), f.error.code)).collect();
    failed.sort_by_key(|f| f.0);
    assert_eq!(
        failed,
        [
            ("AUS-ASW02", Code::Unreachable),
            ("DC-NSW04", Code::Algorithms),
            ("HQ-ASW07", Code::AuthFailed),
        ],
        "{:#?}",
        job.failures
    );

    let estate = engine.estate();
    let policy = engine.policy();
    let now = Moment::now();
    let devices = estate.devices(&search(""), 24, now).expect("devices");
    assert_eq!(devices.total, 24);
    assert_eq!(devices.rows.iter().filter(|d| d.data == Freshness::Current).count(), 21);
    assert!(
        devices
            .rows
            .iter()
            .filter(|d| d.data == Freshness::Current)
            .all(|d| d.score.is_some() && d.ports > 0)
    );
    assert!(devices.rows.iter().any(|d| d.os == OsFamily::NxOs));

    let all = estate.ports(&search(""), &policy).expect("ports");
    assert!(all.total > 700, "{} ports", all.total);
    let ready = estate.ports(&search("reclaim:ready"), &policy).expect("ready");
    assert!(ready.total > 0);
    assert!(ready.rows.iter().all(|p| p.reclaim == Reclaim::Ready));
    let bad = estate.ports(&search("sttus:up"), &policy).expect_err("unknown field");
    assert_eq!(bad.code, Code::Invalid);

    let overview = estate.overview(&policy, &engine.settings(), now);
    assert_eq!(overview.devices, 24);
    assert!(!overview.attention.is_empty());
    assert_eq!(overview.idle.iter().sum::<u32>() + overview.edge_used, overview.edge_ports);

    let unused = estate.reclaim(engine.settings().guard.min_idle_days);
    let sum = |f: fn(&ReclaimSite) -> u32| unused.sites.iter().map(f).sum::<u32>();
    assert_eq!(sum(|s| s.ready), ready.total as u32);
    let left = [sum(|s| s.ready), sum(|s| s.review), sum(|s| s.waiting), sum(|s| s.blocked)];
    assert_eq!(unused.idle.iter().sum::<u32>(), left.iter().sum::<u32>(), "parked ports are done");
    assert!(!unused.reasons.is_empty());
    for r in &unused.reasons {
        let found = estate
            .ports(&search(&format!("guard:{} reclaim:review,blocked", r.id)), &policy)
            .unwrap_or_else(|e| panic!("{}: {e:?}", r.id));
        assert_eq!(found.total as u32, r.ports, "the search for {} finds what was counted", r.id);
    }

    let topology = estate.topology(24, now);
    assert!(topology.links.iter().any(|l| l.from == "hq-asw01" || l.to == "hq-asw01"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wrong_password_is_not_tried_on_the_whole_network() {
    let (engine, _dir) = engine().await;
    engine.start_lab(lab_options()).await.expect("lab");
    let credential = engine.credentials().expect("credentials").remove(0);
    let change = |password: &str| CredentialInput {
        id: Some(credential.id),
        name: credential.name.clone(),
        username: credential.username.clone(),
        password: Some(password.into()),
        enable: None,
        private_key: None,
    };
    engine.save_credential(change("not the password")).expect("saved");
    let job = engine.collect_some(None, None).expect("job");
    let job = tokio::time::timeout(Duration::from_secs(60), engine.wait_job(job.id)).await;
    let job = job.expect("the switches that wait are told to stop").expect("finished");
    assert_eq!(job.state, JobState::Failed);
    let count = |code| job.failures.iter().filter(|f| f.error.code == code).count();
    assert_eq!(count(Code::AuthFailed), 3, "{:#?}", job.failures);
    assert!(count(Code::Busy) >= 18, "the others were spared");
    assert_eq!(engine.lab_refusals().await, 3);

    // A schedule does not try it at all, or the account would be locked by the morning.
    let nightly = schedule("Nightly", Task::Collect { query: String::new() });
    engine.save_schedule(&nightly).expect("saved");
    let run = |days: i64| {
        assert_eq!(engine.tick(Moment::now() + time::days(days), false).expect("due"), 1);
        let job = engine.schedules().expect("schedules")[0].last_job.expect("job");
        engine.wait_job(job)
    };
    let job = run(2).await.expect("finished");
    assert_eq!((job.failures.len() as u32, job.state), (job.total, JobState::Failed));
    assert_eq!(engine.lab_refusals().await, 3, "{:#?}", job.failures);
    // Until somebody has looked at it.
    engine.save_credential(change("not this one either")).expect("saved");
    run(4).await.expect("finished");
    assert_eq!(engine.lab_refusals().await, 6);

    // A person may try again. Once it is right, everything goes ahead.
    engine.save_credential(change(prism_lab::estate::PASSWORD)).expect("saved");
    let job = engine.collect_some(None, None).expect("job");
    let job = engine.wait_job(job.id).await.expect("finished");
    assert_eq!(job.failures.len(), 3, "{:#?}", job.failures);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_invented_past_leads_to_what_was_measured() {
    let (engine, _dir) = engine().await;
    engine.start_lab(lab_options()).await.expect("lab");
    let one = engine.estate().devices.values().next().expect("device").device.id;
    let job = engine.collect_some(Some(vec![one]), None).expect("job");
    engine.wait_job(job.id).await.expect("finished");
    let past = |engine: &Engine| {
        engine.capacity().expect("capacity").trends.iter().map(|t| t.points.len()).max()
    };
    assert!(past(&engine) <= Some(1), "one switch does not speak for the whole network");

    let job = engine.collect_some(None, None).expect("job");
    engine.wait_job(job.id).await.expect("finished");
    let capacity = engine.capacity().expect("capacity");
    assert_eq!(capacity.trends.len(), capacity.sites.len());
    for t in &capacity.trends {
        let [.., before, now] = t.points.as_slice() else { panic!("{} has no past", t.name) };
        assert!(before.simulated && !now.simulated);
        assert!((before.value - now.value).abs() < 1.5, "{} jumps to {}", before.value, now.value);
    }
    assert!(capacity.sites.iter().all(|s| s.forecast.is_some()));
    let voice = capacity.vlans.iter().find(|v| v.names.iter().any(|n| n == "VOICE"));
    assert!(voice.is_some_and(|v| v.ports > 0), "phones use their VLAN too");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restart_brings_back_the_same_analysis() {
    let dir = tempfile::tempdir().expect("temporary folder");
    let keys = KeyStore::memory();
    let engine = Engine::open(Options::at(dir.path(), keys.clone())).expect("engine");
    engine.start_lab(lab_options()).await.expect("lab");
    let id = engine
        .estate()
        .devices
        .values()
        .find(|r| r.device.hostname == "HQ-ASW01")
        .expect("switch")
        .device
        .id;
    engine.collect(id).await.expect("collected");
    let before = engine.estate().get(id).expect("record").view.clone().expect("view");
    engine.stop_lab(false).await.expect("stopped");
    let taken = Engine::open(Options::at(dir.path(), keys.clone()));
    assert_eq!(taken.err().map(|e| e.code), Some(Code::Busy), "one PRISM at a time");
    engine.close(Duration::from_secs(5)).await;

    let engine = Engine::open(Options::at(dir.path(), keys)).expect("engine again");
    let after = engine.estate().get(id).expect("record").view.clone().expect("view");
    assert_eq!(before.score, after.score);
    assert_eq!(before.collected_at, after.collected_at);
    let key = |v: &prism_engine::estate::View| {
        v.ports
            .iter()
            .map(|p| (p.facts.name.to_string(), p.role, p.identity, p.failing.clone(), p.reclaim))
            .collect::<Vec<_>>()
    };
    assert_eq!(key(&before), key(&after));
}

#[tokio::test(flavor = "multi_thread")]
async fn stored_files_hold_no_secrets() {
    let (engine, dir) = engine().await;
    engine.start_lab(lab_options()).await.expect("lab");
    let id = engine
        .estate()
        .devices
        .values()
        .find(|r| r.device.hostname == "HQ-ASW01")
        .expect("switch")
        .device
        .id;
    engine.collect(id).await.expect("collected");
    engine.close(Duration::from_secs(5)).await;
    let mut bytes = Vec::new();
    for f in std::fs::read_dir(dir.path()).expect("folder") {
        bytes.extend(std::fs::read(f.expect("file").path()).expect("readable"));
    }
    for secret in ["lab-only", "lab-enable", "snmp-server community", "username prism"] {
        assert!(
            !bytes.windows(secret.len()).any(|w| w == secret.as_bytes()),
            "{secret} was stored in the clear"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_switch_added_by_its_address_learns_its_name() {
    let (engine, _dir) = engine().await;
    engine.start_lab(lab_options()).await.expect("lab");
    let known = engine
        .estate()
        .devices
        .values()
        .find(|r| r.device.hostname == "HQ-ASW01")
        .expect("switch")
        .device
        .clone();
    let (host, port) = (known.connect_host.expect("host"), known.connect_port.expect("port"));
    let credential = engine.credentials().expect("credentials")[0].id;
    let input = DeviceInput {
        address: Some(host.clone()),
        connect: Some(format!("{host}:{port}")),
        credential_id: Some(credential),
        algorithms: Some(AlgorithmChoice::Legacy),
        ..DeviceInput::default()
    };
    let taken = engine.save_device(input.clone()).expect_err("PRISM knows this switch");
    assert!(taken.message.contains("HQ-ASW01 from Lab Catalyst Center"), "{taken:?}");
    engine.remove_devices(&[known.id]).expect("removed");
    let id = engine.save_device(input).expect("saved without a name");
    let device = || engine.estate().get(id).expect("device").device.clone();
    assert_eq!(device().hostname, host);
    engine.collect(id).await.expect("read");
    assert_eq!(device().hostname, "HQ-ASW01", "the switch says what it is called");
    assert!(!device().site.is_empty(), "and its name says where it is");

    // A name that somebody gave it stays, and settings of its own can be given up again.
    let change = |f: fn(&mut DeviceInput)| {
        let mut input = DeviceInput { id: Some(id), ..DeviceInput::default() };
        f(&mut input);
        engine.save_device(input)
    };
    change(|i| i.hostname = Some("Lobby".into())).expect("renamed");
    engine.collect(id).await.expect("read");
    assert_eq!(device().hostname, "Lobby");
    assert!(device().algorithms.is_some() && device().credential_id.is_some());
    change(|i| {
        i.algorithms = Some(AlgorithmChoice::Default);
        i.credential_id = Some(0);
        i.connect = Some(String::new());
    })
    .expect("back to the defaults");
    let d = device();
    assert_eq!((d.algorithms, d.credential_id, d.connect_host), (None, None, None));
}

/// A controller with a certificate nobody vouches for is trusted for a year. Then a person looks again.
#[tokio::test(flavor = "multi_thread")]
async fn trust_in_a_controller_has_to_be_renewed() {
    let (e, _dir) = engine().await;
    e.start_lab(lab_options()).await.expect("lab");
    let lab = e.sources().expect("sources").into_iter().find(|s| s.lab).expect("campus");
    let TlsPolicy::Pinned { sha256, .. } = lab.tls else { panic!("{:?}", lab.tls) };
    let login = CredentialInput {
        id: None,
        name: "Controller".into(),
        username: prism_lab::estate::USERNAME.into(),
        password: Some(prism_lab::estate::PASSWORD.into()),
        enable: None,
        private_key: None,
    };
    let login = e.save_credential(login).expect("credential");
    let save = |id, until| {
        e.save_source(SourceInput {
            id,
            name: "Campus".into(),
            kind: SourceKind::Catalyst,
            url: lab.url.clone(),
            tls: TlsPolicy::Pinned { sha256: sha256.clone(), until },
            api_credential: Some(login),
            cli_credential: None,
        })
    };
    let sync = async |id| {
        let job = e.sync_source(id).expect("job");
        e.wait_job(job.id).await.expect("finished")
    };
    let asked = || {
        let all = e.overview().expect("overview").attention;
        all.into_iter().find(|a| a.page == "sources").map(|a| (a.severity, a.title))
    };
    let now = Moment::now();

    let id = save(None, Some(now + time::days(5000))).expect("saved");
    let source = e.source(id).expect("source");
    let TlsPolicy::Pinned { until: Some(until), .. } = source.tls else { panic!("no end") };
    assert!(until < now + TRUST + time::days(1), "nobody can trust it for longer: {until}");
    assert_eq!((source.confirm_by, asked()), (None, None));
    assert_eq!(sync(id).await.state, JobState::Succeeded);

    // A month before the end PRISM asks, and still works.
    let soon = Moment::now() + time::days(9) + time::hours(1);
    save(Some(id), Some(soon)).expect("saved");
    assert_eq!(e.source(id).expect("source").confirm_by, Some(soon));
    assert_eq!(asked(), Some((Severity::Medium, "The trust in Campus ends in 9 days".into())));
    assert_eq!(sync(id).await.state, JobState::Succeeded);

    // Afterwards it does not even send the password.
    let ended = Moment::now() - time::seconds(1);
    assert_eq!(save(Some(id), Some(ended)).expect_err("ended").code, Code::Tls);
    let policy = TlsPolicy::Pinned { sha256: sha256.clone(), until: Some(ended) };
    let policy = serde_json::to_string(&policy).expect("JSON");
    let a_year_later = |id: i64| {
        let set = "UPDATE sources SET tls = ?2 WHERE id = ?1";
        e.store.with(|c| Ok(c.execute(set, (id, &policy))?)).expect("a year has passed");
    };
    a_year_later(id);
    assert_eq!(asked(), Some((Severity::Medium, "The trust in Campus has ended".into())));
    assert_eq!(sync(id).await.state, JobState::Failed);
    let failed = e.source(id).expect("source");
    assert_eq!(failed.last_error.expect("why").code, Code::Tls);
    assert_eq!(asked(), Some((Severity::High, "Campus could not be synchronized".into())));

    save(Some(id), None).expect("confirmed again");
    assert_eq!(sync(id).await.state, JobState::Succeeded);
    assert_eq!(asked(), None);

    // Nobody can compare the certificate of a simulated controller that is switched off.
    a_year_later(lab.id);
    assert_eq!((e.source(lab.id).expect("campus").confirm_by, asked()), (None, None));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_list_is_shown_before_it_is_added() {
    let (engine, _dir) = engine().await;
    let list = "10.1.0.1\nSW2 10.1.0.2\nnothing useful here\n";
    let preview = engine.preview_import(list, None).expect("preview");
    assert_eq!((preview.added, preview.updated, preview.skipped.len()), (2, 0, 1));
    assert!(engine.estate().devices.is_empty(), "a preview adds nothing");

    let report = engine.import_devices(list, None).expect("import");
    assert_eq!((report.added, report.updated), (2, 0));
    let source = engine.sources().expect("sources")[0].id;
    engine
        .import_devices("name;ip;site;tags\nSW1;10.1.0.1;Lisbon;floor-1", Some(source))
        .expect("import");
    let preview = engine.preview_import("10.1.0.1\n10.1.0.9", Some(source)).expect("preview");
    assert_eq!((preview.added, preview.updated), (1, 1));
    assert_eq!(preview.rows.iter().map(|r| r.known).collect::<Vec<_>>(), [true, false]);

    // Another list cannot have the same switch once more. Another port is another switch.
    let more = "10.1.0.1:22\n10.1.0.1:2222\n10.1.0.1:2223";
    let other = engine.preview_import(more, None).expect("preview");
    assert_eq!((other.added, other.updated, other.taken.len()), (2, 0, 1), "{other:?}");
    assert!(other.taken[0].contains("SW1 from "), "{other:?}");
    let report = engine.import_devices(more, Some(source)).expect("import");
    assert_eq!((report.added, report.updated), (2, 1), "{report:?}");

    // A bare address says nothing about name, site or tags, so they stay.
    engine.import_devices("10.1.0.1", Some(source)).expect("import");
    let estate = engine.estate();
    let d = &estate.devices.values().find(|r| r.device.address == "10.1.0.1").unwrap().device;
    assert_eq!((d.hostname.as_str(), d.site.as_str(), d.tags.len()), ("SW1", "Lisbon", 1));
    assert!(engine.import_devices("no address in here at all", None).is_err());
}
