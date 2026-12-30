//! Changes from plan to proof, against simulated switches over real SSH.

use crate::common::{Bench, custom, input, park};
use ed25519_dalek::SigningKey;
use prism_core::change::Intent;
use prism_core::config::Config;
use prism_core::time::{self, Moment};
use prism_engine::change::{
    ApprovalCode, PlanBody, PlanInput, PlanState, PortKey, RunState, StepKind, Trial, Window,
    hash_of, verify_evidence,
};
use prism_engine::error::Code;
use prism_engine::estate::Search;
use prism_engine::inventory::{DeviceInput, Overlap, SourceInput};
use prism_engine::jobs::JobState;
use std::process::Command;

impl Bench {
    /// The simulated switch's own view of itself.
    async fn configs(&self, host: &str) -> (Config, Config) {
        self.engine.lab_configs(host).await.expect("lab device")
    }
}

fn steps(run: &prism_engine::change::DeviceRun) -> Vec<(StepKind, bool)> {
    run.steps.iter().map(|s| (s.kind, s.ok)).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_is_made_verified_saved_and_can_be_taken_back() {
    let b = Bench::with(&["HQ-ASW01"]).await;
    let (start, _) = b.configs("HQ-ASW01").await;
    let ready = PlanInput {
        query: Some("device:HQ-ASW01 reclaim:ready".into()),
        ..input("Reclaim HQ", park())
    };
    let plan = b.engine.create_plan(&ready).expect("plan");
    let ports = plan.body.devices[0].plan.ports.clone();
    assert!(!ports.is_empty() && plan.body.lab);

    // Nothing runs without an approval.
    assert_eq!(b.engine.run_plan(plan.id).expect_err("not approved").code, Code::Conflict);
    assert_eq!(b.configs("HQ-ASW01").await.0, start, "planning sends nothing");

    let rehearsal = b.engine.rehearse_plan(plan.id).expect("rehearsal");
    b.finish(rehearsal).await;
    let trial = b.engine.plan(plan.id).expect("plan").status.rehearsal.expect("rehearsed");
    assert_eq!(trial.devices[0].outcome, Trial::Passed, "{}", trial.devices[0].detail);
    assert_eq!(b.configs("HQ-ASW01").await.0, start, "a rehearsal never touches the device");

    let done = b.run(&plan).await;
    assert_eq!(done.status.state, PlanState::Completed, "{:#?}", done.runs);
    use StepKind::{Check, Configure, Connect, Save, Verify};
    assert_eq!(
        steps(&done.runs[0]),
        [(Connect, true), (Check, true), (Configure, true), (Verify, true), (Save, true)]
    );
    let (running, startup) = b.configs("HQ-ASW01").await;
    assert_eq!(running, startup, "a verified change is saved");
    assert_eq!(start.diff(&running), done.body.devices[0].plan.diff, "exactly what was promised");
    let history = b.engine.config_versions(b.id("HQ-ASW01")).expect("versions");
    let by: Vec<Option<i64>> = history.iter().map(|v| v.plan).collect();
    assert_eq!(by, [Some(plan.id), None], "each version says which change made it");
    let parked = b
        .engine
        .estate()
        .ports(&Search { query: "reclaim:parked".into(), ..Search::default() }, &b.engine.policy());
    assert!(parked.expect("search").total >= ports.len(), "the estate knows at once");
    assert_eq!(b.engine.run_plan(plan.id).expect_err("already done").code, Code::Conflict);

    let undo = b.engine.undo_plan(plan.id).expect("undo");
    let undone = b.run(&undo).await;
    assert_eq!(undone.status.state, PlanState::Completed, "{:#?}", undone.runs);
    let (back, _) = b.configs("HQ-ASW01").await;
    assert!(back.normalized().diff(&start.normalized()).is_empty());
    assert_eq!(b.engine.plan(plan.id).expect("plan").status.undone_by, Some(undo.id));
    assert_eq!(b.engine.undo_plan(plan.id).expect_err("once is enough").code, Code::Conflict);

    // The evidence stands on its own, and any edit to it shows.
    let evidence = b.engine.evidence(plan.id).expect("evidence");
    let report = verify_evidence(&evidence).expect("readable");
    assert!(report.trustworthy() && report.complete, "{:#?}", report.checks);
    let forged = evidence.replacen("shutdown", "no shutdown", 1);
    assert!(!verify_evidence(&forged).expect("readable").trustworthy());
    assert!(b.engine.audit.verify().expect("audit").intact);
}

/// On an evening in America it is tomorrow already in UTC. A process has only one time zone, so
/// this test starts itself once for each of two places. Whatever time it is, the date in one of
/// them is not the one in UTC.
#[tokio::test(flavor = "multi_thread")]
async fn people_read_the_date_on_their_own_clock() {
    let Ok(ahead) = std::env::var("PRISM_TEST_HOURS_AHEAD") else {
        for (zone, ahead) in [("Etc/GMT+12", "-12"), ("Pacific/Kiritimati", "14")] {
            let run = Command::new(std::env::current_exe().expect("this program"))
                .args(["--exact", "change::people_read_the_date_on_their_own_clock"])
                .envs([("TZ", zone), ("PRISM_TEST_HOURS_AHEAD", ahead)])
                .output()
                .expect("started");
            let said = String::from_utf8_lossy(&run.stdout);
            assert!(run.status.success() && said.contains("1 passed"), "{zone}: {said}");
        }
        return;
    };
    let ahead = time::hours(ahead.parse().expect("hours"));
    let date = || (Moment::now() + ahead).day();
    let b = Bench::with(&["HQ-ASW01"]).await;
    let ready = PlanInput {
        query: Some("device:HQ-ASW01 reclaim:ready".into()),
        ..input("Reclaim HQ", park())
    };
    let before = date();
    let plan = b.engine.create_plan(&ready).expect("plan");
    b.engine.record_metrics().expect("measured");
    // Midnight may have passed in between.
    let dates = [before, date()];
    let commands = plan.body.devices[0].plan.commands.join("\n");
    let parked = dates.map(|d| format!(" description PARKED {d} CHG1"));
    assert!(parked.iter().any(|p| commands.contains(p)), "{parked:?} in:\n{commands}");
    let measured = b.engine.trend("", "used", 7).expect("trend").pop().expect("a value").day;
    assert!(dates.contains(&measured), "measured on {measured}, and it is {dates:?}");
}

/// Switches rarely show a line the way it was typed. They leave out defaults, put lists
/// together, use words of their own, and may keep VLANs out of their configuration.
#[tokio::test(flavor = "multi_thread")]
async fn a_change_is_recognized_although_the_switch_words_it_differently() {
    // Its VTP mode is the one it came with, so it does not list its VLANs.
    let b = Bench::with(&["PLT-ASW01"]).await;
    let (start, _) = b.configs("PLT-ASW01").await;
    let commands = [
        "vlan 77",
        " name LAB",
        "interface GigabitEthernet1/0/40",
        " switchport access vlan 1",
        " spanning-tree portfast",
        " storm-control broadcast level 2",
        " speed auto",
        "line vty 0 4",
        " exec-timeout 10",
        "logging 10.9.9.9",
        "ip domain-name changed.example",
        "ip name-server 10.9.9.1 10.9.9.2",
        "snmp-server community Extra ro",
        "spanning-tree vlan 10,20 priority 8192",
        "username ann privilege 15 secret 9 $9$LabOnly",
    ];
    let devices = vec![b.id("PLT-ASW01")];
    let plan = b
        .engine
        .create_plan(&PlanInput { devices, ..input("In other words", custom(&commands)) })
        .expect("plan");
    let risk = &plan.body.devices[0].plan.risk;
    assert!(risk.reasons.iter().any(|r| r.text.starts_with("VTP is on")), "{risk:#?}");

    b.finish(b.engine.rehearse_plan(plan.id).expect("rehearsal")).await;
    let trial = b.engine.plan(plan.id).expect("plan").status.rehearsal.expect("rehearsed");
    assert_eq!(trial.devices[0].outcome, Trial::Passed, "{}", trial.devices[0].detail);

    let done = b.run(&plan).await;
    assert_eq!(done.status.state, PlanState::Completed, "{:#?}", done.runs);
    assert_eq!(done.runs[0].notes, [""; 0]);
    let version = b.engine.config_versions(b.id("PLT-ASW01")).expect("versions")[0].id;
    let text = b.engine.config_text(version).expect("text");
    for shown in [
        "vlan 77\n name LAB\n",
        " spanning-tree portfast edge\n",
        " storm-control broadcast level 2.00\n",
        "logging host 10.9.9.9\n",
        "ip domain name changed.example\n",
    ] {
        assert!(text.contains(shown), "{shown}: {text}");
    }
    assert!(!text.contains("speed auto") && !text.contains("exec-timeout 10"), "{text}");

    let undone = b.run(&b.engine.undo_plan(plan.id).expect("undo")).await;
    assert_eq!(undone.status.state, PlanState::Completed, "{:#?}", undone.runs);
    let (back, _) = b.configs("PLT-ASW01").await;
    let left = back.normalized().diff(&start.normalized());
    assert!(left.is_empty(), "{left:#?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_that_changed_since_the_plan_is_left_alone() {
    let b = Bench::with(&["HQ-ASW01", "HQ-ASW02"]).await;
    let intent = custom(&["ntp server 10.0.0.77"]);
    let plan = b
        .engine
        .create_plan(&PlanInput { devices: vec![b.id("HQ-ASW01")], ..input("NTP", intent.clone()) })
        .expect("plan");
    // Someone edits the same part by hand, between approval and execution.
    b.engine.tamper_lab(b.id("HQ-ASW01")).await.expect("tampered");
    let (tampered, _) = b.configs("HQ-ASW01").await;
    let done = b.run(&plan).await;
    assert_eq!(done.status.state, PlanState::Failed);
    let run = &done.runs[0];
    assert_eq!(
        (run.state, run.error.as_ref().map(|e| e.code)),
        (RunState::Unchanged, Some(Code::Conflict))
    );
    assert_eq!(b.configs("HQ-ASW01").await.0, tampered, "nothing was sent");

    // Doing the same thing twice is harmless: the second plan has nothing to send.
    let id = b.id("HQ-ASW02");
    let twice = || PlanInput { devices: vec![id], ..input("NTP", intent.clone()) };
    let (first, second) = (
        b.engine.create_plan(&twice()).expect("one"),
        b.engine.create_plan(&twice()).expect("two"),
    );
    assert_eq!(b.run(&first).await.status.state, PlanState::Completed);
    let again = b.run(&second).await;
    assert_eq!(again.status.state, PlanState::Completed);
    assert_eq!(steps(&again.runs[0]), [(StepKind::Connect, true), (StepKind::Check, true)]);
    let nothing = b.engine.create_plan(&twice()).expect_err("already configured");
    assert!(nothing.message.contains("nothing to change"), "{nothing:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lying_device_is_caught_put_back_and_stops_the_rest() {
    // DEN-ASW02 accepts `shutdown` without a word and does not do it.
    let hosts = ["DEN-ASW01", "DEN-ASW02", "HQ-ASW01", "HQ-ASW02"];
    let b = Bench::with(&hosts).await;
    let (before, _) = b.configs("DEN-ASW02").await;
    let query = "device:DEN-ASW02 reclaim:ready,review".to_string();
    let options = prism_core::change::PlanOptions { include_review: true, ..Default::default() };
    let plan = b
        .engine
        .create_plan(&PlanInput { query: Some(query), options, ..input("Park", park()) })
        .expect("plan");
    let done = b.run(&plan).await;
    let run = &done.runs[0];
    assert_eq!(run.state, RunState::RolledBack, "{run:#?}");
    assert!(run.error.as_ref().is_some_and(|e| e.message.contains("promised")));
    assert_eq!(steps(run).last(), Some(&(StepKind::RollBack, true)));
    assert_eq!(b.configs("DEN-ASW02").await.0, before, "back exactly as it was");

    // As the canary of a larger plan, it protects everyone else.
    let query = Some("device:DEN-ASW01,DEN-ASW02,HQ-ASW01,HQ-ASW02 reclaim:ready,review".into());
    let mut all = b
        .engine
        .create_plan(&PlanInput { query, options, ..input("Park all", park()) })
        .expect("plan");
    assert_eq!(all.body.devices.len(), 4);
    let canary = all.body.devices.iter().find(|d| d.wave == 0).expect("canary").hostname.clone();
    all = b.run(&all).await;
    assert_eq!(all.status.state, PlanState::Failed);
    let state = |h: &str| all.runs.iter().find(|r| r.device_id == b.id(h)).expect("run").state;
    assert_eq!(state("DEN-ASW02"), RunState::RolledBack);
    if canary == "DEN-ASW02" {
        assert!(
            hosts.iter().filter(|h| **h != canary).all(|h| state(h) == RunState::Waiting),
            "{:#?}",
            all.runs
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_that_locks_people_out_is_taken_back_over_the_open_session() {
    let b = Bench::with(&["HQ-ASW01"]).await;
    let (before, _) = b.configs("HQ-ASW01").await;
    let devices = vec![b.id("HQ-ASW01")];
    // One line still takes SSH, so the plan is not refused. PRISM's own session is on it.
    let intent = custom(&["line vty 1 15", " transport input none"]);
    let plan = b
        .engine
        .create_plan(&PlanInput { devices: devices.clone(), ..input("Fewer lines", intent) })
        .expect("plan");
    let done = b.run(&plan).await;
    let run = &done.runs[0];
    assert_eq!(run.state, RunState::RolledBack, "{run:#?}");
    assert!(run.error.as_ref().is_some_and(|e| e.message.contains("sign in again")), "{run:#?}");
    let left = before.diff(&b.configs("HQ-ASW01").await.0);
    assert!(left.is_empty(), "back as it was, however the lines are grouped: {left:#?}");

    // With no line left at all, it is not even planned.
    let intent = custom(&["line vty 0 15", "tr in none"]);
    let refused = b
        .engine
        .create_plan(&PlanInput { devices, ..input("No lines", intent) })
        .map(|p| p.body.devices[0].plan.blockers.clone());
    assert!(refused.expect("planned")[0].contains("No VTY line would accept SSH"));
}

#[tokio::test(flavor = "multi_thread")]
async fn what_else_happened_to_the_switch_is_said() {
    let b = Bench::with(&["HQ-ASW01"]).await;
    // Putting a port into a VLAN that does not exist creates the VLAN.
    let commands = ["interface range gi1/0/3 - 4", "sw acc vl 77"];
    let devices = vec![b.id("HQ-ASW01")];
    let plan = b
        .engine
        .create_plan(&PlanInput { devices, ..input("Move two ports", custom(&commands)) })
        .expect("plan");
    assert_eq!(plan.body.devices[0].plan.ports, ["Gi1/0/3", "Gi1/0/4"]);
    let done = b.run(&plan).await;
    assert_eq!(done.status.state, PlanState::Completed, "{:#?}", done.runs);
    let notes = done.runs[0].notes.join("\n");
    assert!(notes.contains("without being in the plan: “vlan 77” was added"), "{notes}");
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_starts_over_in_the_middle_of_a_change() {
    let b = Bench::with(&["HQ-ASW01"]).await;
    let devices = vec![b.id("HQ-ASW01")];
    let intent = custom(&["ntp server 10.0.0.77"]);
    let plan = b.engine.create_plan(&PlanInput { devices, ..input("NTP", intent) }).expect("plan");
    b.engine.approve_lab_plan(plan.id).expect("approved");
    let job = b.engine.run_plan(plan.id).expect("started");
    let refused = b.engine.start_over("start over").await.expect_err("a change is running");
    assert_eq!(refused.code, Code::Busy);
    b.finish(job).await;
    let done = b.engine.plan(plan.id).expect("plan");
    assert_eq!(done.status.state, PlanState::Completed, "{:#?}", done.runs);
    b.engine.start_over("start over").await.expect("now it can");
}

#[tokio::test(flavor = "multi_thread")]
async fn refusals_leave_no_trace() {
    let b = Bench::with(&["HQ-ASW01", "PLT-ASW04"]).await;
    let (start, _) = b.configs("HQ-ASW01").await;
    let commands = custom(&[
        "ntp server 10.0.0.77",
        "interface Gi1/0/3",
        " description NEW",
        "exit",
        "flurble everything",
    ]);
    let plan = b
        .engine
        .create_plan(&PlanInput { devices: vec![b.id("HQ-ASW01")], ..input("Typo", commands) })
        .expect("plan");
    let done = b.run(&plan).await;
    let run = &done.runs[0];
    assert_eq!(run.state, RunState::RolledBack, "{run:#?}");
    assert!(
        run.error
            .as_ref()
            .is_some_and(|e| e.code == Code::Refused && e.message.contains("flurble")),
        "{run:#?}"
    );
    let (back, _) = b.configs("HQ-ASW01").await;
    assert!(
        back.normalized().diff(&start.normalized()).is_empty(),
        "the lines before it were taken back"
    );

    // This account may look but not configure.
    let plan = PlanInput {
        devices: vec![b.id("PLT-ASW04")],
        ..input("NTP", custom(&["ntp server 10.0.0.77"]))
    };
    let done = b.run(&b.engine.create_plan(&plan).expect("plan")).await;
    assert_eq!(done.runs[0].state, RunState::Unchanged, "{:#?}", done.runs);
    assert_eq!(done.runs[0].error.as_ref().map(|e| e.code), Some(Code::Denied));
}

#[tokio::test(flavor = "multi_thread")]
async fn real_devices_need_someone_else_and_an_open_switch() {
    let b = Bench::with(&["HQ-ASW01"]).await;
    let e = &b.engine;
    // From here on this is a production switch as far as PRISM knows.
    e.store.with(|c| Ok(c.execute("UPDATE devices SET lab = 0", [])?)).expect("updated");
    e.reload_devices().expect("reloaded");
    let request = PlanInput {
        devices: vec![b.id("HQ-ASW01")],
        ..input("NTP", custom(&["ntp server 10.0.0.77"]))
    };
    let plan = e.create_plan(&request).expect("plan");
    assert!(!plan.body.lab);
    assert_eq!(e.approve_lab_plan(plan.id).expect_err("not a lab plan").code, Code::Denied);
    assert_eq!(
        e.add_approver(&e.actor, Some("long enough"), None).expect_err("yourself").code,
        Code::Invalid
    );

    let maria = e.add_approver("Maria", Some("correct horse"), None).expect("approver");
    assert_eq!(
        e.approve_plan(plan.id, maria, "wrong horse").expect_err("wrong passphrase").code,
        Code::AuthFailed
    );
    e.approve_plan(plan.id, maria, "correct horse").expect("approved");
    let closed = e.run_plan(plan.id).expect_err("switched off by default");
    assert!(closed.message.contains("switched off"), "{closed:?}");
    e.allow_live("CHG1, NTP rollout", 1).expect("allowed");

    // An approval dies with the approver's rights.
    e.revoke_approver(maria).expect("revoked");
    assert_eq!(e.run_plan(plan.id).expect_err("revoked").code, Code::Denied);

    // Someone on another computer, known only by a public key.
    let key = SigningKey::from_bytes(&[7; 32]);
    let code = |plan: i64, hash: &str, minutes: i64| {
        ApprovalCode::sign(&key, plan, hash, Moment::now() + time::minutes(minutes))
            .encode()
            .expect("code")
    };
    let valid = code(plan.id, &plan.body.hash, 30);
    let changed = |change: &dyn Fn(&mut ApprovalCode)| {
        let mut c = ApprovalCode::decode(&valid).expect("code");
        change(&mut c);
        c.encode().expect("code")
    };
    let forger = SigningKey::from_bytes(&[8; 32]);
    let forged = changed(&|c| {
        c.signature = ApprovalCode::sign(&forger, c.plan, &c.hash, c.expires_at).signature
    });
    let stretched = changed(&|c| c.expires_at += time::days(30));
    assert_eq!(e.approve_with_code(plan.id, &valid).expect_err("a stranger").code, Code::Denied);
    let public = ApprovalCode::decode(&valid).expect("code").public_key;
    e.add_approver("Jonas", None, Some(&public)).expect("approver");
    for (what, bad, why) in [
        ("another plan", code(plan.id + 1, &plan.body.hash, 30), "different plan"),
        ("another version", code(plan.id, &"0".repeat(64), 30), "different plan"),
        ("expired", code(plan.id, &plan.body.hash, -1), "expired"),
        ("signed by someone else", forged, "signature is not valid"),
        ("made to last longer", stretched, "signature is not valid"),
    ] {
        let refused = e.approve_with_code(plan.id, &bad).expect_err(what);
        assert_eq!(refused.code, Code::Denied, "{what}");
        assert!(refused.message.contains(why), "{what}: {refused:?}");
    }
    e.approve_with_code(plan.id, &format!(" {valid}\n")).expect("approved");
    let job = e.run_plan(plan.id).expect("started");
    assert_eq!(b.finish(job).await.state, JobState::Succeeded);
    let report = verify_evidence(&e.evidence(plan.id).expect("evidence")).expect("readable");
    assert!(report.trustworthy(), "{:#?}", report.checks);
    assert!(report.checks.iter().any(|c| c.detail.contains("Jonas")));

    // The switch closes again, and a window outside now keeps a plan from running.
    e.stop_live().expect("stopped");
    assert!(e.live().expect("live").is_none());
    let (from, until) = (Moment::now() + time::hours(1), Moment::now() + time::hours(2));
    let later = PlanInput { window: Some(Window { from, until, automatic: false }), ..request };
    let later = PlanInput { intent: custom(&["ntp server 10.0.0.78"]), ..later };
    let later = e.create_plan(&later).expect("plan");
    e.approve_with_code(later.id, &code(later.id, &later.body.hash, 200)).expect("approved");
    assert!(e.run_plan(later.id).expect_err("too early").message.contains("not started"));
}

#[tokio::test(flavor = "multi_thread")]
async fn configuration_and_links_are_each_checked() {
    let b = Bench::with(&["DEN-ASW02", "HQ-ASW01"]).await;
    // This one drops the line without a word, and no link tells.
    let ntp = PlanInput {
        devices: vec![b.id("DEN-ASW02")],
        ..input("NTP", custom(&["ntp server 10.0.0.77"]))
    };
    let done = b.run(&b.engine.create_plan(&ntp).expect("plan")).await;
    let (run, detail) = (&done.runs[0], |r: &prism_engine::change::DeviceRun| {
        r.error.clone().and_then(|e| e.detail).unwrap_or_default()
    });
    assert_eq!(run.state, RunState::RolledBack, "{run:#?}");
    assert!(detail(run).contains("ntp server 10.0.0.77"), "{run:#?}");

    // This one does as it is told, and an uplink that nobody mentioned goes down.
    let udld = PlanInput {
        devices: vec![b.id("HQ-ASW01")],
        ..input("UDLD", custom(&["udld aggressive"]))
    };
    let (before, _) = b.configs("HQ-ASW01").await;
    let done = b.run(&b.engine.create_plan(&udld).expect("plan")).await;
    let run = &done.runs[0];
    assert_eq!(run.state, RunState::RolledBack, "{run:#?}");
    assert!(detail(run).contains("lost its link, and it was not part of the plan"), "{run:#?}");
    assert!(b.configs("HQ-ASW01").await.0.normalized().diff(&before.normalized()).is_empty());
    assert!(run.notes.iter().any(|n| n.contains("still without a link")), "{run:#?}");
}

/// Everything that must stop a plan which was fine when it was approved.
#[tokio::test(flavor = "multi_thread")]
async fn an_approved_plan_is_checked_again_when_it_starts() {
    let b = Bench::with(&["HQ-ASW01", "HQ-ASW02"]).await;
    let e = &b.engine;
    let ntp = |host: &str, server: &str| {
        let commands = custom(&[&format!("ntp server {server}")]);
        PlanInput { devices: vec![b.id(host)], ..input("NTP", commands) }
    };
    let approved = |request: &PlanInput| {
        let plan = e.create_plan(request).expect("plan");
        e.approve_lab_plan(plan.id).expect("approved");
        plan
    };

    // Two plans never work on one device at the same time.
    let (first, second) =
        (approved(&ntp("HQ-ASW01", "10.0.0.71")), approved(&ntp("HQ-ASW01", "10.0.0.72")));
    let job = e.run_plan(first.id).expect("started");
    let busy = e.run_plan(second.id).expect_err("the device is taken");
    assert_eq!(busy.code, Code::Busy, "{busy:?}");
    assert_eq!(b.finish(job).await.state, JobState::Succeeded);

    // Commands that were edited after the approval, by someone who could even decrypt them.
    let plan = approved(&ntp("HQ-ASW02", "10.0.0.73"));
    let mut body = plan.body.clone();
    body.devices[0].plan.commands = vec!["ntp server 10.6.6.6".into()];
    let sealed = e
        .vault
        .seal(&format!("plan:{}", plan.id), &prism_engine::store::pack(&body).expect("packed"))
        .expect("sealed");
    let edit = |sql: &str, values: &[&dyn rusqlite::ToSql]| {
        assert_eq!(e.store.with(|c| Ok(c.execute(sql, values)?)).expect("edited"), 1, "{sql}");
    };
    edit("UPDATE plans SET sealed = ?2 WHERE id = ?1", &[&plan.id, &sealed]);
    let refused = e.run_plan(plan.id).expect_err("altered");
    assert!(refused.message.contains("altered"), "{refused:?}");

    // A window that has passed.
    let window = Window {
        from: Moment::now() - time::hours(1),
        until: Moment::now() + time::millis(900),
        automatic: false,
    };
    let plan = approved(&PlanInput { window: Some(window), ..ntp("HQ-ASW02", "10.0.0.74") });
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    let refused = e.run_plan(plan.id).expect_err("too late");
    assert!(refused.message.contains("window is over"), "{refused:?}");

    // The name now belongs to another device.
    let plan = approved(&ntp("HQ-ASW02", "10.0.0.75"));
    edit("UPDATE devices SET address = '10.99.99.99' WHERE id = ?1", &[&b.id("HQ-ASW02")]);
    e.reload_devices().expect("reloaded");
    let refused = e.run_plan(plan.id).expect_err("another device");
    assert!(refused.message.contains("no longer leads to the switch"), "{refused:?}");
}

/// A plan for simulated switches needs no second person. That must never open a way to
/// a real one.
#[tokio::test(flavor = "multi_thread")]
async fn a_plan_for_the_lab_stays_in_the_lab() {
    let b = Bench::with(&["HQ-ASW01"]).await;
    let e = &b.engine;
    let id = b.id("HQ-ASW01");
    let ntp = |server: &str| {
        let commands = custom(&[&format!("ntp server {server}")]);
        let plan = e
            .create_plan(&PlanInput { devices: vec![id], ..input("NTP", commands) })
            .expect("plan");
        e.approve_lab_plan(plan.id).expect("approved");
        plan
    };

    // Through the front door.
    let elsewhere = |input: DeviceInput| {
        e.save_device(DeviceInput { id: Some(id), ..input }).expect_err("moved").code
    };
    let to = |text: &str| Some(text.to_string());
    assert_eq!(
        elsewhere(DeviceInput { connect: to("10.0.0.1"), ..Default::default() }),
        Code::Denied
    );
    assert_eq!(elsewhere(DeviceInput { connect: to(""), ..Default::default() }), Code::Denied);
    assert_eq!(
        elsewhere(DeviceInput { address: to("10.0.0.1"), ..Default::default() }),
        Code::Denied
    );
    e.save_device(DeviceInput { id: Some(id), notes: to("Fine"), ..Default::default() })
        .expect("anything else may change");
    let lab = e.sources().expect("sources").into_iter().find(|s| s.lab).expect("lab source");
    let moved = SourceInput {
        id: Some(lab.id),
        name: lab.name,
        kind: lab.kind,
        url: "https://10.0.0.1".into(),
        tls: lab.tls,
        api_credential: lab.api_credential,
        cli_credential: lab.cli_credential,
    };
    assert_eq!(e.save_source(moved).expect_err("moved").code, Code::Denied);

    // Through the database, before and after the plan is made.
    let before = ntp("10.0.0.71");
    let point = |port: u16| {
        let done = e.store.with(|c| {
            Ok(c.execute(
                "UPDATE devices SET connect_host = '127.0.0.1', connect_port = ?2 WHERE id = ?1",
                rusqlite::params![id, port],
            )?)
        });
        assert_eq!(done.expect("edited"), 1);
        e.reload_devices().expect("reloaded");
    };
    let at = e.estate().get(id).expect("device").device.connect_port.expect("port");
    point(9);
    let after = ntp("10.0.0.72");
    for plan in [&before, &after] {
        let refused = e.run_plan(plan.id).expect_err("not in the lab");
        assert_eq!(refused.code, Code::Denied);
        assert!(refused.message.contains("no longer leads to the switch"), "{refused:?}");
    }
    point(at);
    e.stop_lab(false).await.expect("stopped");
    let refused = e.run_plan(before.id).expect_err("no lab");
    assert!(refused.message.contains("not running"), "{refused:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_switch_that_two_sources_list_is_changed_once() {
    let b = Bench::with(&["HQ-ASW01"]).await;
    let e = &b.engine;
    let known = e.estate().get(b.id("HQ-ASW01")).expect("device").device.clone();
    let lab = e.sources().expect("sources").into_iter().find(|s| s.lab).expect("lab source");
    let add = |connect: String| {
        e.save_device(DeviceInput {
            hostname: Some("ASW01-AGAIN".into()),
            address: Some(known.address.clone()),
            connect: Some(connect),
            credential_id: lab.cli_credential,
            ..Default::default()
        })
    };
    let refused = add(known.endpoint().to_string()).expect_err("there already");
    assert!(refused.message.contains("HQ-ASW01 from Lab Catalyst Center"), "{refused:?}");
    // It can still happen: a source that is synchronized brings what it has.
    let again = add("127.0.0.1:9".into()).expect("added");
    let port = known.connect_port;
    e.store
        .with(|c| {
            Ok(c.execute(
                "UPDATE devices SET connect_port = ?2 WHERE id = ?1",
                rusqlite::params![again, port],
            )?)
        })
        .expect("moved");
    e.reload_devices().expect("reloaded");
    e.collect(again).await.expect("read");
    let own = e.estate().get(again).expect("device").device.clone();
    assert_eq!(own.endpoint(), known.endpoint());

    let overlaps = |id: i64| e.source(id).expect("source").overlaps;
    assert_eq!(overlaps(own.source_id), [Overlap { source: known.source.clone(), devices: 1 }]);
    assert_eq!(overlaps(known.source_id), [Overlap { source: own.source.clone(), devices: 1 }]);

    let both = PlanInput {
        devices: vec![known.id, again],
        ..input("NTP", custom(&["ntp server 10.0.0.71"]))
    };
    let plan = e.create_plan(&both).expect("plan");
    assert_eq!(plan.body.devices.len(), 1);
    assert_eq!(plan.body.excluded.len(), 1);
    assert!(plan.body.excluded[0].reason.contains("in this plan already"), "{:?}", plan.body);

    // Two plans, each for one of the records, still never meet on the switch.
    let one = |id: i64, server: &str| {
        let commands = custom(&[&format!("ntp server {server}")]);
        e.create_plan(&PlanInput { devices: vec![id], ..input("NTP", commands) }).expect("plan")
    };
    let (first, second) = (one(known.id, "10.0.0.72"), one(again, "10.0.0.73"));
    assert!(first.body.lab && !second.body.lab, "a record made by hand is never simulated");
    e.approve_lab_plan(first.id).expect("approved");
    let key = SigningKey::from_bytes(&[7; 32]);
    let code =
        ApprovalCode::sign(&key, second.id, &second.body.hash, Moment::now() + time::hours(1));
    e.add_approver("Jonas", None, Some(&code.public_key)).expect("approver");
    e.approve_with_code(second.id, &code.encode().expect("code")).expect("approved");
    e.allow_live("Test of two records", 1).expect("allowed");
    let job = e.run_plan(first.id).expect("started");
    assert_eq!(e.run_plan(second.id).expect_err("the switch is taken").code, Code::Busy);
    assert_eq!(b.finish(job).await.state, JobState::Succeeded);

    // What was approved is a switch, not a record: this one leads somewhere else now.
    e.save_device(DeviceInput {
        id: Some(again),
        connect: Some("127.0.0.1:9".into()),
        ..Default::default()
    })
    .expect("a real record may move");
    let refused = e.run_plan(second.id).expect_err("somewhere else");
    assert!(refused.message.contains("no longer leads to the switch"), "{refused:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_approval_covers_everything_the_approver_saw() {
    let b = Bench::with(&["HQ-ASW01"]).await;
    let request = PlanInput {
        devices: vec![b.id("HQ-ASW01")],
        ..input("NTP", custom(&["ntp server 10.0.0.71"]))
    };
    let body = b.engine.create_plan(&request).expect("plan").body;
    assert_eq!(hash_of(&body).expect("hash"), body.hash);
    type Edit = (&'static str, fn(&mut PlanBody));
    let edits: [Edit; 9] = [
        ("author", |p| p.created_by = "Someone else".into()),
        ("reason", |p| p.input.reason = "Harmless".into()),
        ("lab", |p| p.lab = !p.lab),
        ("risk", |p| p.risk.score += 1),
        ("switch", |p| p.devices[0].hostname = "HQ-ASW02".into()),
        ("endpoint", |p| p.devices[0].endpoint = "10.0.0.1:22".into()),
        ("command", |p| p.devices[0].plan.commands[0].push('0')),
        ("way back", |p| p.devices[0].plan.rollback.clear()),
        ("difference", |p| p.devices[0].plan.diff.sections.clear()),
    ];
    for (what, edit) in edits {
        let mut changed = body.clone();
        edit(&mut changed);
        assert_ne!(hash_of(&changed).expect("hash"), body.hash, "{what}");
    }
}

/// Approvals for real devices, attacked through the database.
#[tokio::test(flavor = "multi_thread")]
async fn edited_approvals_do_not_count() {
    let b = Bench::with(&["HQ-ASW01"]).await;
    let e = &b.engine;
    e.store.with(|c| Ok(c.execute("UPDATE devices SET lab = 0", [])?)).expect("updated");
    e.reload_devices().expect("reloaded");
    e.allow_live("CHG1, NTP rollout", 1).expect("allowed");
    let request = PlanInput {
        devices: vec![b.id("HQ-ASW01")],
        ..input("NTP", custom(&["ntp server 10.0.0.77"]))
    };
    let plan = e.create_plan(&request).expect("plan");
    let maria = e.add_approver("Maria", Some("correct horse"), None).expect("approver");
    e.approve_plan(plan.id, maria, "correct horse").expect("approved");

    let edit = |sql: &str| {
        assert_eq!(e.store.with(|c| Ok(c.execute(sql, [])?)).expect("edited"), 1, "{sql}")
    };
    let refused = || e.run_plan(plan.id).expect_err("refused").message;
    let keep: String = e
        .store
        .with(|c| Ok(c.query_row("SELECT status FROM plans", [], |r| r.get(0))?))
        .expect("status");
    edit(
        "UPDATE plans SET status = json_set(status, '$.approval.signature', NULL, '$.approval.publicKey', NULL)",
    );
    assert!(refused().contains("need an approver's signature"), "{}", refused());
    e.store.with(|c| Ok(c.execute("UPDATE plans SET status = ?1", [&keep])?)).expect("restored");

    // The author, dressed up as an approver.
    e.store
        .with(|c| Ok(c.execute("UPDATE approvers SET name = ?1", [&e.actor])?))
        .expect("renamed");
    assert!(refused().contains("other than the author"), "{}", refused());
    edit("UPDATE approvers SET name = 'Maria'");
    let job = e.run_plan(plan.id).expect("nothing is wrong with it now");
    assert_eq!(b.finish(job).await.state, JobState::Succeeded);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plan_that_was_cut_off_is_never_called_finished() {
    let b = Bench::with(&["HQ-ASW01"]).await;
    let e = &b.engine;
    let request = PlanInput {
        devices: vec![b.id("HQ-ASW01")],
        ..input("NTP", custom(&["ntp server 10.0.0.77"]))
    };
    let done = b.run(&e.create_plan(&request).expect("plan")).await;
    // What the database looks like when the power fails in the middle of a device.
    e.store
        .with(|c| {
            c.execute("UPDATE plans SET state = 'running', status = json_set(status, '$.state', 'running', '$.finishedAt', NULL)", [])?;
            c.execute("UPDATE plan_runs SET state = 'running', body = json_set(body, '$.state', 'running')", [])?;
            c.execute("UPDATE jobs SET state = 'running'", [])?;
            Ok(())
        })
        .expect("edited");
    let engine = b.reopen().await;
    let jobs = engine.list_jobs(10).expect("jobs");
    let job = jobs.iter().find(|j| j.kind == "change").expect("the job is still listed");
    assert_eq!((job.state, job.plan), (JobState::Interrupted, Some(done.id)));
    assert!(job.finished_at.is_some() && job.message.is_some());
    let again = engine.plan(done.id).expect("plan");
    assert_eq!(
        (again.status.state, again.runs[0].state),
        (PlanState::Interrupted, RunState::Unknown),
        "{again:#?}"
    );
    assert!(again.status.finished_at.is_some());
    assert!(again.runs[0].notes.iter().any(|n| n.contains("PRISM closed")));
}

#[tokio::test(flavor = "multi_thread")]
async fn plans_refuse_what_cannot_be_done_safely() {
    let b = Bench::with(&["HQ-ASW01"]).await;
    let id = b.id("HQ-ASW01");
    let e = &b.engine;
    let whole = |intent| PlanInput { devices: vec![id], ..input("Test", intent) };

    // A plan that is not runnable can be looked at, never approved.
    for commands in [["reload"], ["do write erase"], ["no aaa new-model"]] {
        let plan = e.create_plan(&whole(custom(&commands)));
        if let Ok(plan) = plan {
            assert!(!plan.body.devices[0].plan.blockers.is_empty(), "{commands:?}");
            assert_eq!(
                e.approve_lab_plan(plan.id).expect_err("blocked").code,
                Code::Denied,
                "{commands:?}"
            );
        }
    }
    // Live ports are never parked, however they are selected.
    let busy = e
        .estate()
        .ports(
            &Search { query: "status:connected role:access".into(), ..Search::default() },
            &e.policy(),
        )
        .expect("ports");
    let ports = busy.rows.iter().map(|p| PortKey { device_id: id, port: p.port.clone() }).collect();
    let refused = e
        .create_plan(&PlanInput { ports, ..input("Park", park()) })
        .expect_err("nothing may be parked");
    assert_eq!(refused.code, Code::Invalid);
    assert_eq!(
        e.create_plan(&whole(Intent::Park { vlan: Some(1003), note: String::new() }))
            .expect_err("vlan")
            .code,
        Code::Invalid
    );
    assert_eq!(
        e.create_plan(&input("Empty", park())).expect_err("no selection").code,
        Code::Invalid
    );
    let unread = PlanInput {
        devices: vec![b.id("HQ-ASW02")],
        ..input("Unread", custom(&["ntp server 1.1.1.1"]))
    };
    assert!(
        e.create_plan(&unread)
            .expect_err("never read")
            .detail
            .is_some_and(|d| d.contains("not been read"))
    );
    // Secrets typed into a plan are not shown again.
    let plan = e.create_plan(&whole(custom(&["username ops secret Sup3rS3cret"]))).expect("plan");
    assert!(
        !serde_json::to_string(&plan_for_people(e, plan.id)).expect("json").contains("Sup3rS3cret")
    );
    assert!(!e.evidence(plan.id).expect("evidence").contains("Sup3rS3cret"));
}

fn plan_for_people(e: &prism_engine::Engine, id: i64) -> prism_engine::change::Plan {
    e.plan(id).expect("plan")
}
