//! Policies, exceptions, settings and configuration history against the simulated network.

use crate::common::Bench;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use prism_core::model::Severity;
use prism_core::policy::{Outcome, Pack, Rule};
use prism_engine::configs::ConfigSearch;
use prism_engine::error::Code;
use prism_engine::estate::{KEEP_PORT, Search};
use prism_engine::export::{ExportInput, Format, ReportKind};
use prism_engine::policies::{ExceptionInput, RuleChange};
use prism_engine::settings::Settings;

fn rule(id: &str, check: serde_json::Value) -> Rule {
    serde_json::from_value(serde_json::json!({
        "id": id, "title": "A rule of our own", "severity": "high", "scope": "port",
        "check": check, "rationale": "Because.",
    }))
    .expect("rule")
}

fn pack(id: &str, rules: Vec<Rule>) -> Pack {
    Pack {
        id: id.into(),
        name: "Ours".into(),
        version: "1".into(),
        description: String::new(),
        builtin: false,
        enabled: true,
        rules,
    }
}

fn exception(rule: &str, device_id: Option<i64>, port: Option<&str>) -> ExceptionInput {
    ExceptionInput {
        rule: rule.into(),
        device_id,
        port: port.map(String::from),
        reason: "Agreed with the site".into(),
        days: 30,
    }
}

/// A password hash from the running configuration of HQ-ASW01, as the device itself has it.
async fn secret(bench: &Bench) -> String {
    let raw = bench.engine.lab_configs("HQ-ASW01").await.expect("lab device").0.render();
    raw.lines()
        .find(|l| l.contains("secret 9 "))
        .and_then(|l| l.rsplit(' ').next())
        .expect("the lab has secrets")
        .to_string()
}

/// A rule that fails somewhere on the collected devices, with how often it does.
fn failing(bench: &Bench) -> (String, u32) {
    let e = &bench.engine;
    let worst = e.estate().rules(&e.policy()).into_iter().max_by_key(|r| r.fail).expect("rules");
    assert!(worst.fail > 0, "the lab has findings");
    (worst.rule, worst.fail)
}

#[tokio::test(flavor = "multi_thread")]
async fn rules_can_be_tuned_and_the_estate_follows() {
    let bench = Bench::with(&["HQ-ASW01"]).await;
    let e = &bench.engine;
    let (id, fails) = failing(&bench);

    e.change_rule(&RuleChange {
        rule: id.clone(),
        severity: Some(Severity::Info),
        ..RuleChange::default()
    })
    .unwrap();
    let detail = e.rule_detail(&id).unwrap();
    assert_eq!(detail.rule.severity, Severity::Info);
    assert_eq!(
        detail.devices.iter().map(|d| d.fail).sum::<u32>(),
        fails,
        "severity does not change outcomes"
    );
    assert!(detail.devices[0].since.is_some(), "a finding knows when it was first seen");

    e.change_rule(&RuleChange { rule: id.clone(), enabled: Some(false), ..RuleChange::default() })
        .unwrap();
    assert!(
        e.estate().rules(&e.policy()).iter().all(|r| r.rule != id || r.fail == 0),
        "a rule that is off finds nothing"
    );

    // The change survives a restart, and turning the rule back on keeps its severity.
    let again = bench.reopen().await;
    assert!(
        again
            .packs()
            .unwrap()
            .iter()
            .flat_map(|p| &p.rules)
            .any(|r| r.id == id && !r.enabled && r.severity == Severity::Info)
    );
    e.change_rule(&RuleChange { rule: id.clone(), enabled: Some(true), ..RuleChange::default() })
        .unwrap();
    assert_eq!(e.rule_detail(&id).unwrap().rule.severity, Severity::Info);
    assert_eq!(
        e.change_rule(&RuleChange { rule: "nope".into(), ..RuleChange::default() })
            .unwrap_err()
            .code,
        Code::NotFound
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rule_is_tried_before_it_counts() {
    let bench = Bench::with(&["HQ-ASW01"]).await;
    let e = &bench.engine;
    let ours =
        rule("ours-1", serde_json::json!({ "kind": "line", "line": "spanning-tree portfast" }));

    let before = e.estate().revision;
    let trial = e.try_rule(ours.clone());
    let trial = trial.unwrap_or_else(|err| panic!("{} {:?}", err.message, err.detail));
    assert!(trial.pass + trial.fail > 0, "{trial:?}");
    assert!(trial.examples.iter().all(|x| x.port.is_some() && !x.explanation.evidence.is_empty()));
    assert_eq!(e.estate().revision, before, "trying a rule changes nothing");

    e.save_pack(pack("ours", vec![ours.clone()])).unwrap();
    let detail = e.rule_detail("ours-1").unwrap();
    assert_eq!(detail.devices[0].fail, trial.fail, "the trial told the truth");
    assert!(!detail.builtin);

    let file = e
        .build_export(&ExportInput {
            kind: ReportKind::Pack,
            format: Format::Json,
            query: "ours".into(),
            id: None,
        })
        .unwrap();
    let copy: Pack = serde_json::from_slice(&B64.decode(file.base64).unwrap()).unwrap();
    assert_eq!(copy.rules[0].check, ours.check, "a pack survives the way out and back in");

    let clash = e.save_pack(pack("identity-access", vec![])).unwrap_err();
    assert_eq!(clash.code, Code::Invalid);
    let mut harmful = ours;
    harmful.id = "ours-2".into();
    harmful.fix = vec!["reload".into()];
    let refused = e.save_pack(pack("ours-too", vec![harmful])).unwrap_err();
    assert!(refused.message.contains("reload"), "{}", refused.message);

    e.remove_pack("ours").unwrap();
    assert_eq!(e.rule_detail("ours-1").unwrap_err().code, Code::NotFound);
    assert!(e.remove_pack("identity-access").is_err(), "built-in packs stay");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_exception_waives_exactly_what_it_names() {
    let bench = Bench::with(&["HQ-ASW01", "HQ-ASW02"]).await;
    let e = &bench.engine;
    let detail = {
        let (estate, policy) = (e.estate(), e.policy());
        let mut rules = estate.rules(&policy);
        drop(estate);
        rules.sort_by_key(|r| std::cmp::Reverse(r.fail));
        rules
            .iter()
            .map(|r| e.rule_detail(&r.rule).unwrap())
            .find(|d| {
                d.devices.len() == 2 && d.devices.iter().all(|x| x.fail > 1 && !x.ports.is_empty())
            })
            .expect("a port rule failing on both")
    };
    let (rule, one, other) = (&detail.rule.id, &detail.devices[0], &detail.devices[1]);
    let id = e.add_exception(&exception(rule, Some(one.device_id), Some(&one.ports[0]))).unwrap();

    let after = e.rule_detail(rule).unwrap();
    let find = |d: i64| after.devices.iter().find(|x| x.device_id == d).unwrap().clone();
    assert_eq!(
        (find(one.device_id).fail, find(one.device_id).waived),
        (one.fail - 1, one.waived + 1)
    );
    assert_eq!(find(other.device_id).fail, other.fail, "other devices are not affected");
    let port = e.port_detail(one.device_id, &one.ports[0]).unwrap();
    assert!(port.rules.iter().any(|r| r.explanation.rule == *rule && r.waived));
    assert_eq!(port.exceptions.len(), 1);

    e.remove_exception(id).unwrap();
    assert_eq!(
        e.rule_detail(rule).unwrap().devices.iter().map(|d| d.fail).sum::<u32>(),
        detail.devices.iter().map(|d| d.fail).sum::<u32>()
    );

    for bad in [
        ExceptionInput { reason: "no".into(), ..exception(rule, None, None) },
        ExceptionInput { days: 0, ..exception(rule, None, None) },
        ExceptionInput { days: 4000, ..exception(rule, None, None) },
        exception(KEEP_PORT, Some(one.device_id), None),
        exception("no-such-rule", None, None),
    ] {
        assert!(e.add_exception(&bad).is_err(), "{bad:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_protected_port_is_no_longer_offered_for_reclaiming() {
    let bench = Bench::with(&["HQ-ASW01"]).await;
    let e = &bench.engine;
    let id = bench.id("HQ-ASW01");
    let ready = |q: &str| {
        let s = Search { query: q.into(), limit: 500, ..Search::default() };
        let page = e.estate().ports(&s, &e.policy()).unwrap();
        page.rows.into_iter().map(|r| r.port).collect::<Vec<_>>()
    };
    let before = ready("reclaim:ready");
    let first = before.first().expect("something to reclaim").clone();
    e.add_exception(&exception(KEEP_PORT, Some(id), Some(&first))).unwrap();
    let after = ready("reclaim:ready");
    assert_eq!(after.len(), before.len() - 1);
    assert!(!after.contains(&first));
}

#[tokio::test(flavor = "multi_thread")]
async fn evidence_quotes_the_configuration_without_its_secrets() {
    let bench = Bench::with(&["HQ-ASW01"]).await;
    let e = &bench.engine;
    let id = bench.id("HQ-ASW01");
    let port = e.port_detail(id, "Gi1/0/1").unwrap();
    assert!(!port.rules.is_empty());
    assert!(
        port.rules.windows(2).all(|w| {
            (w[0].explanation.outcome == Outcome::Fail && !w[0].waived)
                || w[1].explanation.outcome != Outcome::Fail
                || w[1].waived
        }),
        "failures come first"
    );
    let all: Vec<_> = e.policy().rules.iter().map(|r| r.rule.id.clone()).collect();
    for r in all {
        let Ok(x) = e.explain(id, None, &r) else { continue };
        for line in x.evidence {
            assert!(
                !line.text.contains("lab-only") && !line.text.contains("lab-enable"),
                "{}",
                line.text
            );
        }
    }
    let version = e.device_detail(id).unwrap().config_id.unwrap();
    let text = e.config_text(version).unwrap();
    assert!(text.contains("interface GigabitEthernet1/0/1"));
    let secret = secret(&bench).await;
    assert!(!text.contains(&secret), "secrets are hidden");
}

#[tokio::test(flavor = "multi_thread")]
async fn history_shows_what_changed_and_search_finds_where() {
    let bench = Bench::with(&["HQ-ASW01", "HQ-ASW02"]).await;
    let e = &bench.engine;
    let id = bench.id("HQ-ASW01");
    assert_eq!(e.config_versions(id).unwrap().len(), 1);
    assert!(e.config_changes(10).unwrap().is_empty(), "a first collection is not a change");

    let what = e.tamper_lab(id).await.unwrap();
    e.collect(id).await.unwrap();
    let versions = e.config_versions(id).unwrap();
    assert_eq!(versions.len(), 2, "{what}");
    assert_eq!(versions[0].plan, None, "nobody planned this one");
    let changes = e.config_changes(10).unwrap();
    assert_eq!((changes.len(), changes[0].hostname.as_str()), (1, "HQ-ASW01"));
    let diff = e.config_diff(changes[0].previous.unwrap(), changes[0].version.id).unwrap();
    assert!(diff.added + diff.removed > 0);
    assert_eq!(
        (versions[0].added as usize, versions[0].removed as usize),
        (diff.added as usize, diff.removed as usize)
    );

    let search = |text: &str, regex, section: &str, missing| {
        e.search_configs(&ConfigSearch {
            text: text.into(),
            regex,
            section: section.into(),
            missing,
        })
        .unwrap()
    };
    let hits = search("HOSTNAME hq-asw", false, "", false);
    assert_eq!((hits.searched, hits.devices, hits.total), (2, 2, 2));
    let hits = search(r"^\s*switchport access vlan \d+$", true, "interface", false);
    assert!(
        hits.total > 20
            && hits
                .hits
                .iter()
                .all(|h| h.section.as_deref().is_some_and(|s| s.starts_with("interface")))
    );
    assert_eq!(search("switchport access vlan", false, "router", false).total, 0);
    assert_eq!(search("hostname HQ-ASW01", false, "", true).hits[0].hostname, "HQ-ASW02");
    // A section on its own is shown whole, with its heading above it and not among its lines.
    let whole = search("", false, "line vty", false);
    assert_eq!(whole.devices, 2);
    assert!(whole.hits.iter().all(|h| {
        h.section.as_deref().is_some_and(|s| s.starts_with("line vty")) && !h.line.is_empty()
    }));
    assert!(whole.hits.iter().any(|h| h.line.starts_with("transport input")));
    let single = search("", false, "hostname", false);
    assert_eq!((single.total, single.hits[0].line.as_str()), (2, "hostname HQ-ASW01"));
    assert_eq!(search("", false, "router bgp", true).devices, 2, "neither has one");
    // A search must not become a way to guess secrets.
    let secret = secret(&bench).await;
    assert_eq!(search(&secret, false, "", false).total, 0);
    for (text, section) in [("(", ""), ("", ""), ("", "x"), ("x", "interface")] {
        let input = ConfigSearch {
            text: text.into(),
            regex: true,
            section: section.into(),
            missing: false,
        };
        assert_eq!(e.search_configs(&input).unwrap_err().code, Code::Invalid, "{text:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn settings_are_checked_kept_and_take_effect() {
    let bench = Bench::with(&["HQ-ASW01"]).await;
    let e = &bench.engine;
    let count = || e.device_detail(bench.id("HQ-ASW01")).unwrap().reclaimable;
    let before = count();
    assert!(before > 0);
    let mut s = (*e.settings()).clone();
    s.guard.min_idle_days = 3000;
    e.save_settings(s.clone()).unwrap();
    assert_eq!(count(), 0, "a stricter limit applies at once");
    s.guard.min_idle_days = 90;
    e.save_settings(s.clone()).unwrap();
    assert_eq!(count(), before);
    let refused = |change: fn(&mut Settings)| {
        let mut s = s.clone();
        change(&mut s);
        assert_eq!(e.save_settings(s).unwrap_err().code, Code::Invalid);
    };
    refused(|s| s.collection.concurrency = 0);
    // These decide what may be changed, so they have limits in both directions.
    refused(|s| s.guard.stale_after_hours = 0);
    refused(|s| s.guard.stale_after_hours = 24 * 365);
    refused(|s| s.guard.mac_recency_days = 0);
    refused(|s| s.guard.protected_vlans.push(4095));
    refused(|s| s.guard.protected_keywords.push(" ".into()));
    refused(|s| s.site_pattern.0 = "(".into());
    refused(|s| {
        s.parameters.insert("ntp_server".into(), "10.0.0.1\nno aaa new-model".into());
    });
    assert_eq!(*e.settings(), s, "a refused change is not half applied");
}

#[tokio::test(flavor = "multi_thread")]
async fn one_search_box_finds_devices_sites_ports_and_endpoints() {
    let bench = Bench::with(&["HQ-ASW01", "HQ-DSW01"]).await;
    let e = &bench.engine;
    let hits = e.find("hq-asw01", 20);
    assert_eq!(hits[0].title, "HQ-ASW01");
    let mac = {
        let estate = e.estate();
        let record = estate.get(bench.id("HQ-ASW01")).unwrap();
        let view = record.view.clone().unwrap();
        let port =
            view.ports.iter().find(|p| p.role.is_edge() && !p.facts.macs.is_empty()).unwrap();
        (port.facts.macs[0].mac.clone(), port.facts.name.short())
    };
    let written = mac.0.replace(['.', ':', '-'], "").to_uppercase();
    let dashed = written
        .as_bytes()
        .chunks(2)
        .map(|c| std::str::from_utf8(c).unwrap())
        .collect::<Vec<_>>()
        .join("-");
    let hits = e.find(&dashed, 20);
    assert_eq!(
        hits[0].title,
        format!("HQ-ASW01 {}", mac.1),
        "the port it is plugged into comes first: {hits:?}"
    );
    assert!(e.find("", 20).is_empty());
}
