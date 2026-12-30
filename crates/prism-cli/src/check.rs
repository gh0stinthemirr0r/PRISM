//! `prism check`: the same policies as the app, for files in a repository.

use anyhow::{Context, Result, bail};
use clap::ValueEnum;
use prism_core::config::Config;
use prism_core::ifname::IfName;
use prism_core::model::{OsFamily, Probe, Severity};
use prism_core::policy::{self, EvidenceKind, Outcome, Pack, Scope, Subject};
use prism_core::redact;
use prism_core::snapshot::{Capture, ProbeOutput, assemble};
use prism_core::time::Moment;
use serde::Serialize;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(clap::Args)]
pub struct Args {
    /// Configuration files, or folders to look for them in
    #[arg(required = true)]
    paths: Vec<PathBuf>,
    #[arg(long, value_enum, default_value_t = Format::Text)]
    format: Format,
    /// Fail when a finding is at least this severe
    #[arg(long, value_enum, default_value_t = Level::High)]
    fail_on: Level,
    /// More policy packs, as JSON
    #[arg(long)]
    policy: Vec<PathBuf>,
}

#[derive(Clone, Copy, ValueEnum)]
enum Format {
    Text,
    Json,
    /// For code scanning, such as GitHub's
    Sarif,
}

#[derive(Clone, Copy, ValueEnum)]
enum Level {
    Critical,
    High,
    Medium,
    Low,
    Info,
    Never,
}

impl Level {
    fn reached(self, s: Severity) -> bool {
        match self {
            Self::Critical => s >= Severity::Critical,
            Self::High => s >= Severity::High,
            Self::Medium => s >= Severity::Medium,
            Self::Low => s >= Severity::Low,
            Self::Info => true,
            Self::Never => false,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Finding {
    file: String,
    /// The line to look at, counted from 1.
    line: usize,
    hostname: String,
    severity: Severity,
    rule: String,
    title: String,
    port: Option<String>,
    evidence: Vec<String>,
    fix: Vec<String>,
}

const EXTENSIONS: &[&str] = &["cfg", "conf", "config", "txt", "ios", "nxos"];

fn files(paths: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    let mut todo: Vec<PathBuf> = paths.to_vec();
    while let Some(p) = todo.pop() {
        if p.is_dir() {
            for entry in std::fs::read_dir(&p)? {
                let entry = entry?;
                let (path, kind) = (entry.path(), entry.file_type()?);
                let hidden = entry.file_name().to_string_lossy().starts_with('.');
                let wanted = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| EXTENSIONS.contains(&e));
                // Links are not followed, so a loop cannot trap this.
                if !hidden && (kind.is_dir() || (kind.is_file() && wanted)) {
                    todo.push(path);
                }
            }
        } else {
            out.push(p);
        }
    }
    out.sort();
    if out.is_empty() {
        bail!("there are no configuration files here");
    }
    Ok(out)
}

/// The line a finding is about: the interface, or the line that shows the problem.
fn locate(text: &str, port: Option<&IfName>, quoted: Option<&str>) -> usize {
    let is = |line: &str| match port {
        Some(p) => line.strip_prefix("interface ").and_then(IfName::parse).as_ref() == Some(p),
        None => quoted.is_some_and(|q| line.trim() == q),
    };
    text.lines().position(is).map_or(1, |i| i + 1)
}

fn inspect(path: &Path, engine: &policy::Engine) -> Result<Vec<Finding>> {
    let raw =
        std::fs::read(path).with_context(|| format!("{} could not be read", path.display()))?;
    let text = String::from_utf8_lossy(&raw).into_owned();
    let mut capture = Capture::default();
    capture.insert(Probe::RunningConfig, ProbeOutput::Text(text.clone()));
    let snapshot = assemble(&capture, Moment::now());
    let os = snapshot.facts.os;
    let config = Config::parse(&text, os);
    if config.interfaces().next().is_none()
        || os == OsFamily::Unknown && config.hostname().is_none()
    {
        bail!("{} does not look like a Cisco configuration", path.display());
    }
    let ports: Vec<_> =
        snapshot.ports.iter().map(|p| (p, prism_core::analysis::classify(p).0)).collect();
    let mut out = Vec::new();
    for rule in &engine.rules {
        let targets: Vec<_> = match rule.rule.scope {
            Scope::Device => vec![None],
            Scope::Port => ports.iter().map(|(p, role)| Some((*p, *role))).collect(),
        };
        for port in targets {
            let x = rule.explain(Subject { os, config: Some(&config), port });
            if x.outcome != Outcome::Fail {
                continue;
            }
            let name = port.map(|(p, _)| p.name.clone());
            let quoted = x
                .evidence
                .iter()
                .find(|e| e.kind == EvidenceKind::Forbidden)
                .map(|e| e.text.trim());
            let quoted = quoted.or_else(|| x.sections.first().map(String::as_str));
            out.push(Finding {
                file: path.display().to_string().replace('\\', "/"),
                line: locate(&text, name.as_ref(), quoted),
                hostname: snapshot.facts.hostname.clone(),
                severity: rule.rule.severity,
                rule: rule.rule.id.clone(),
                title: rule.rule.title.clone(),
                port: name.map(|n| n.short()),
                evidence: x
                    .evidence
                    .iter()
                    .filter(|e| e.kind != EvidenceKind::Found)
                    .map(|e| {
                        let text = redact::line(e.text.trim());
                        match e.kind {
                            EvidenceKind::Missing => format!("missing: {text}"),
                            _ => format!("present: {text}"),
                        }
                    })
                    .collect(),
                fix: rule.rule.fix.clone(),
            });
        }
    }
    Ok(out)
}

fn sarif(findings: &[Finding], engine: &policy::Engine) -> serde_json::Value {
    let level = |s: Severity| match s {
        Severity::Critical | Severity::High => "error",
        Severity::Medium => "warning",
        _ => "note",
    };
    let rules: Vec<_> = engine
        .rules
        .iter()
        .map(|r| {
            json!({
                "id": r.rule.id,
                "shortDescription": { "text": r.rule.title },
                "fullDescription": { "text": r.rule.rationale },
                "defaultConfiguration": { "level": level(r.rule.severity) },
            })
        })
        .collect();
    let results: Vec<_> = findings
        .iter()
        .map(|f| {
            let place = f
                .port
                .as_ref()
                .map_or_else(|| f.hostname.clone(), |p| format!("{} {p}", f.hostname));
            json!({
                "ruleId": f.rule,
                "level": level(f.severity),
                "message": { "text": format!("{place}: {}. {}", f.title, f.evidence.join("; ")) },
                "locations": [{ "physicalLocation": {
                    "artifactLocation": { "uri": f.file },
                    "region": { "startLine": f.line },
                } }],
            })
        })
        .collect();
    json!({
        "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
        "version": "2.1.0",
        "runs": [{
            "tool": { "driver": { "name": "PRISM", "version": env!("CARGO_PKG_VERSION"), "rules": rules } },
            "results": results,
        }],
    })
}

pub fn run(args: &Args) -> Result<ExitCode> {
    let mut packs = policy::builtin_packs();
    for p in &args.policy {
        let text = std::fs::read_to_string(p)
            .with_context(|| format!("{} could not be read", p.display()))?;
        let pack: Pack = serde_json::from_str(&text)
            .with_context(|| format!("{} is not a policy pack", p.display()))?;
        packs.push(pack);
    }
    let engine = policy::Engine::compile(packs).map_err(|e| anyhow::anyhow!(e.join("\n")))?;
    let files = files(&args.paths)?;
    let mut findings = Vec::new();
    for f in &files {
        findings.extend(inspect(f, &engine)?);
    }
    findings.sort_by(|a, b| {
        b.severity.cmp(&a.severity).then_with(|| (&a.file, a.line).cmp(&(&b.file, b.line)))
    });
    match args.format {
        Format::Json => println!("{}", serde_json::to_string_pretty(&findings)?),
        Format::Sarif => println!("{}", serde_json::to_string_pretty(&sarif(&findings, &engine))?),
        Format::Text => {
            for f in &findings {
                let place = f.port.as_ref().map(|p| format!(" {p}")).unwrap_or_default();
                println!(
                    "{}:{}: {} [{}]{place}: {}",
                    f.file,
                    f.line,
                    f.severity.as_str(),
                    f.rule,
                    f.title
                );
                for e in &f.evidence {
                    println!("    {e}");
                }
            }
            println!("{} findings in {} files", findings.len(), files.len());
        }
    }
    let failed = findings.iter().any(|f| args.fail_on.reached(f.severity));
    Ok(if failed { ExitCode::FAILURE } else { ExitCode::SUCCESS })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "version 17.9\nhostname SW1\nip http server\nenable secret 9 $9$abcdefghijklmnop\ninterface GigabitEthernet1/0/1\n switchport mode access\n switchport access vlan 20\nline vty 0 4\n transport input telnet ssh\nend\n";

    #[test]
    fn findings_point_at_the_line_and_hide_secrets() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("sw1.cfg");
        std::fs::write(&file, TEXT).unwrap();
        let engine = policy::Engine::compile(policy::builtin_packs()).unwrap();
        let found = inspect(&file, &engine).unwrap();
        assert!(
            found.iter().any(|f| f.port.as_deref() == Some("Gi1/0/1") && f.line == 5),
            "ports point at their interface"
        );
        assert!(
            found.iter().any(|f| f.line == 8 || f.line == 9),
            "telnet on the vty lines is found where it is"
        );
        let text = serde_json::to_string(&found).unwrap();
        assert!(!text.contains("abcdefghijklmnop"));
        let s = sarif(&found, &engine);
        assert_eq!(s["runs"][0]["results"].as_array().unwrap().len(), found.len());
        assert!(s["runs"][0]["results"].as_array().unwrap().iter().all(|r| {
            r["locations"][0]["physicalLocation"]["region"]["startLine"].as_u64().unwrap() > 0
        }));

        std::fs::write(dir.path().join("notes.txt"), "Shopping list\n").unwrap();
        assert!(
            inspect(&dir.path().join("notes.txt"), &engine).is_err(),
            "other files are not silently clean"
        );
        assert_eq!(files(&[dir.path().into()]).unwrap().len(), 2);
    }
}
