//! Approving a change on another computer than the one that will carry it out.

use anyhow::{Context, Result, bail};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use ed25519_dalek::SigningKey;
use prism_core::config::DiffOp;
use prism_core::time::{self, Moment};
use prism_engine::change::{ApprovalCode, EvidenceReport, PlanState, verify_evidence};
use prism_engine::vault::{Kdf, MIN_PASSPHRASE, open_with, seal_with};
use serde::{Deserialize, Serialize};
use std::io::Write as _;
use std::path::Path;
use std::process::ExitCode;
use zeroize::Zeroizing;

const CONTEXT: &str = "approver-key/1";

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct KeyFile {
    format: String,
    public_key: String,
    kdf: Kdf,
    sealed: String,
}

fn make(passphrase: &str) -> Result<KeyFile> {
    if passphrase.chars().count() < MIN_PASSPHRASE {
        bail!("use at least {MIN_PASSPHRASE} characters");
    }
    let mut seed = Zeroizing::new([0u8; 32]);
    rand::fill(seed.as_mut_slice());
    let kdf = Kdf::fresh();
    let key = kdf.derive(passphrase).map_err(crate::human)?;
    let sealed = seal_with(&key, CONTEXT, seed.as_slice()).map_err(crate::human)?;
    Ok(KeyFile {
        format: "prism-approver-key/1".into(),
        public_key: B64.encode(SigningKey::from_bytes(&seed).verifying_key().to_bytes()),
        kdf,
        sealed: B64.encode(sealed),
    })
}

fn open(file: &KeyFile, passphrase: &str) -> Result<SigningKey> {
    let key = file.kdf.derive(passphrase).map_err(crate::human)?;
    let seed = open_with(&key, CONTEXT, &B64.decode(&file.sealed)?)
        .map_err(|_| anyhow::anyhow!("that passphrase is not right"))?;
    let seed: Zeroizing<[u8; 32]> =
        Zeroizing::new(seed.as_slice().try_into().context("the key file is damaged")?);
    Ok(SigningKey::from_bytes(&seed))
}

pub fn new_key(path: &Path) -> Result<()> {
    let first = Zeroizing::new(rpassword::prompt_password("Choose a passphrase: ")?);
    if *first != *Zeroizing::new(rpassword::prompt_password("Again: ")?) {
        bail!("the two do not match");
    }
    let file = make(&first)?;
    // Never replaces a file, because a lost key cannot be made again.
    let mut out = std::fs::File::create_new(path)
        .with_context(|| format!("{} could not be created", path.display()))?;
    out.write_all(serde_json::to_string_pretty(&file)?.as_bytes())?;
    println!("Wrote {}. Keep it to yourself.\n", path.display());
    println!(
        "Give this public key to whoever runs PRISM. They add it under Settings, Approvers:\n{}",
        file.public_key
    );
    Ok(())
}

/// What an approver has to see before saying yes.
fn describe(report: &EvidenceReport) -> String {
    let p = &report.plan.body;
    let mut out =
        format!("Plan {}: {}\nReason: {}\n", report.plan.id, p.input.title, p.input.reason);
    if !p.input.ticket.is_empty() {
        out.push_str(&format!("Ticket: {}\n", p.input.ticket));
    }
    out.push_str(&format!(
        "Made by {} on {}\nRisk: {:?}\n",
        p.created_by,
        p.created_at.utc("%Y-%m-%d %H:%M UTC"),
        p.risk.level
    ));
    for r in &p.risk.reasons {
        out.push_str(&format!("  {}\n", r.text));
    }
    if let Some(w) = &p.input.window {
        out.push_str(&format!(
            "Window: {} to {}\n",
            w.from.utc("%Y-%m-%d %H:%M"),
            w.until.utc("%Y-%m-%d %H:%M UTC")
        ));
    }
    if let Some(r) = &report.plan.status.rehearsal {
        out.push_str(&format!("Rehearsed on {}\n", r.at.utc("%Y-%m-%d %H:%M UTC")));
        for d in &r.devices {
            out.push_str(&format!("  {}: {:?}. {}\n", d.hostname, d.outcome, d.detail));
        }
    }
    for d in &p.devices {
        out.push_str(&format!("\n{} ({}), wave {}\n", d.hostname, d.endpoint, d.wave + 1));
        for s in &d.plan.diff.sections {
            out.push_str(&format!(
                "  {}\n",
                if s.path.is_empty() { "(global)".into() } else { s.path.join(" > ") }
            ));
            for l in s.lines.iter().filter(|l| l.op != DiffOp::Context) {
                out.push_str(&format!(
                    "    {} {}\n",
                    if l.op == DiffOp::Add { '+' } else { '-' },
                    l.text
                ));
            }
        }
        out.push_str("  Commands:\n");
        for c in &d.plan.commands {
            out.push_str(&format!("    {c}\n"));
        }
    }
    out.push('\n');
    for c in &report.checks {
        let mark = match c.ok {
            Some(true) => "ok  ",
            Some(false) => "FAIL",
            None => "?   ",
        };
        out.push_str(&format!("{mark} {}: {}\n", c.name, c.detail));
    }
    out
}

fn sign(report: &EvidenceReport, key: &SigningKey, expires_at: Moment) -> Result<String> {
    ApprovalCode::sign(key, report.plan.id, &report.plan.body.hash, expires_at)
        .encode()
        .map_err(crate::human)
}

pub fn approve(plan: &Path, key: &Path, hours: u32) -> Result<ExitCode> {
    let text = std::fs::read_to_string(plan)
        .with_context(|| format!("{} could not be read", plan.display()))?;
    let report = verify_evidence(&text).map_err(crate::human)?;
    print!("{}", describe(&report));
    if !report.trustworthy() {
        bail!("this file was changed or damaged, so it cannot be approved");
    }
    if !matches!(report.plan.status.state, PlanState::Draft | PlanState::Approved) {
        bail!("this plan is no longer waiting for approval");
    }
    if !report.complete {
        println!(
            "\nLines with secrets are hidden. If you approve, you also approve what they say."
        );
    }
    let file: KeyFile = serde_json::from_str(
        &std::fs::read_to_string(key)
            .with_context(|| format!("{} could not be read", key.display()))?,
    )
    .context("this is not an approver key")?;
    print!("\nType the plan number to approve it, or anything else to stop: ");
    std::io::stdout().flush()?;
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer)?;
    if answer.trim() != report.plan.id.to_string() {
        println!("Not approved.");
        return Ok(ExitCode::FAILURE);
    }
    let key = open(&file, &Zeroizing::new(rpassword::prompt_password("Your passphrase: ")?))?;
    let until = report
        .plan
        .body
        .input
        .window
        .as_ref()
        .map_or(Moment::now(), |w| w.until)
        .max(Moment::now() + time::hours(hours.into()));
    println!(
        "\nSend this code back. It is valid until {} and only for this plan:\n\n{}",
        until.utc("%Y-%m-%d %H:%M UTC"),
        sign(&report, &key, until)?
    );
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use prism_core::change::{Intent, PlanOptions};
    use prism_engine::change::PlanInput;
    use prism_engine::vault::KeyStore;
    use prism_engine::{Engine, Options};

    #[tokio::test(flavor = "multi_thread")]
    async fn a_plan_can_be_approved_on_another_computer() {
        // One computer makes the plan.
        let dir = tempfile::tempdir().unwrap();
        let engine = Engine::open(Options::at(dir.path(), KeyStore::memory())).unwrap();
        let options = prism_lab::Options {
            latency: std::time::Duration::ZERO,
            ..prism_lab::Options::default()
        };
        engine.start_lab(options).await.unwrap();
        let id = engine
            .estate()
            .devices
            .values()
            .find(|r| r.device.hostname == "HQ-ASW01")
            .unwrap()
            .device
            .id;
        engine.collect(id).await.unwrap();
        let input = PlanInput {
            title: "Clock".into(),
            reason: "Logs need one time zone".into(),
            ticket: "CHG7".into(),
            intent: Intent::Custom {
                commands: vec!["clock timezone CET 1 0".into()],
                per_port: false,
            },
            options: PlanOptions::default(),
            ports: vec![],
            devices: vec![id],
            query: None,
            window: None,
        };
        let plan = engine.create_plan(&input).unwrap();

        // Another reviews and signs it, with only the exported file and a key.
        let file = make("a long passphrase").unwrap();
        assert!(open(&file, "a wrong passphrase").is_err());
        let key = open(&file, "a long passphrase").unwrap();
        let report = verify_evidence(&engine.evidence(plan.id).unwrap()).unwrap();
        let shown = describe(&report);
        for part in
            ["Clock", "Logs need one time zone", "CHG7", "HQ-ASW01", "+ clock timezone CET 1 0"]
        {
            assert!(shown.contains(part), "{part:?} is missing from:\n{shown}");
        }
        let code = sign(&report, &key, Moment::now() + time::hours(4)).unwrap();

        assert!(
            engine.approve_with_code(plan.id, &code).is_err(),
            "an unknown key approves nothing"
        );
        engine.add_approver("Kim", None, Some(&file.public_key)).unwrap();
        let approved = engine.approve_with_code(plan.id, &code).unwrap();
        assert_eq!(approved.status.approval.unwrap().approver, "Kim");
        let other =
            engine.create_plan(&PlanInput { title: "Clock again".into(), ..input }).unwrap();
        assert!(engine.approve_with_code(other.id, &code).is_err(), "a code is for one plan only");
        assert!(make("short").is_err());
    }
}
