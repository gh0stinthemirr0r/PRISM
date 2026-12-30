//! `prism bench`: how long the things take that people wait for.

use anyhow::Result;
use prism_engine::estate::{PortRef, Search, parse_query};
use prism_engine::vault::KeyStore;
use prism_engine::{Engine, Options, rpc};
use std::hint::black_box;
use std::time::{Duration, Instant};

/// Median and slowest of repeated runs.
fn measure(name: &str, times: usize, mut work: impl FnMut()) {
    let mut all: Vec<Duration> = (0..times)
        .map(|_| {
            let t = Instant::now();
            work();
            t.elapsed()
        })
        .collect();
    all.sort_unstable();
    println!(
        "{name:<44} {:>9.2} ms median {:>9.2} ms worst of {times}",
        ms(all[times / 2]),
        ms(all[times - 1])
    );
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

pub async fn run(devices: u32) -> Result<()> {
    let dir = std::env::temp_dir().join(format!("prism-bench-{}", std::process::id()));
    let engine =
        Engine::open(Options::at(dir.clone(), KeyStore::memory())).map_err(crate::human)?;
    let mut settings = (*engine.settings()).clone();
    settings.collection.concurrency = 64;
    engine.save_settings(settings).map_err(crate::human)?;

    let t = Instant::now();
    let lab = prism_lab::Options {
        extra: devices.saturating_sub(24) as usize,
        latency: Duration::ZERO,
        ..prism_lab::Options::default()
    };
    engine.start_lab(lab).await.map_err(crate::human)?;
    println!(
        "{:<44} {:>9.0} ms",
        format!("Start {devices} simulated devices and sync"),
        ms(t.elapsed())
    );

    let t = Instant::now();
    let job = engine.collect_some(None, None).map_err(crate::human)?;
    let job = engine.wait_job(job.id).await.map_err(crate::human)?;
    let took = t.elapsed();
    let ports: usize = engine
        .estate()
        .devices
        .values()
        .filter_map(|r| r.view.as_ref())
        .map(|v| v.ports.len())
        .sum();
    println!(
        "{:<44} {:>9.0} ms ({} of {} devices, {ports} ports, {:.0} devices a second)",
        "Read everything over SSH",
        ms(took),
        job.total as usize - job.failures.len(),
        job.total,
        f64::from(job.total) / took.as_secs_f64(),
    );

    let policy = engine.policy();
    let page = |query: &str, sort: &str| Search {
        query: query.into(),
        sort: Some(sort.into()),
        limit: 200,
        ..Search::default()
    };
    measure("Analyze everything again", 5, || drop(black_box(engine.reanalyze())));
    measure("Overview", 20, || drop(black_box(engine.overview())));
    measure("Port table, sorted by idle time", 20, || {
        drop(black_box(engine.estate().ports(&page("", "idle"), &policy)))
    });
    measure("Port table, with a search", 20, || {
        drop(black_box(
            engine
                .estate()
                .ports(&page("role:access idle:>90 -description:printer", "device"), &policy),
        ));
    });
    measure("Search box, by MAC address", 20, || drop(black_box(engine.find("00:11:22", 20))));
    measure("Select ports for a change", 20, || {
        if let Ok(q) = parse_query::<PortRef>("reclaim:ready") {
            black_box(engine.estate().select(&q, &policy).count());
        }
    });
    let search = prism_engine::configs::ConfigSearch {
        text: "spanning-tree".into(),
        regex: false,
        section: String::new(),
        missing: false,
    };
    measure("Search every configuration", 5, || drop(black_box(engine.search_configs(&search))));

    let t = Instant::now();
    let wall = rpc::dispatch(&engine, "estate.wall", serde_json::json!({ "query": "" }))
        .await
        .map_err(crate::human)?;
    println!(
        "{:<44} {:>9.2} ms ({:.1} MB)",
        "Every port as JSON, for the wall",
        ms(t.elapsed()),
        wall.len() as f64 / 1e6
    );

    engine.close(std::time::Duration::from_secs(5)).await;
    drop(engine);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}
