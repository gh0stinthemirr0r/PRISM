//! PRISM without a window: checks for pipelines, approvals from another computer,
//! evidence that can be verified anywhere, and PRISM in a browser.

mod approve;
mod backup;
mod bench;
mod check;
mod serve;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use prism_core::config::{Config, DiffOp};
use prism_core::model::OsFamily;
use prism_engine::change::verify_evidence;
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Parser)]
#[command(name = "prism", version, about = "Cisco network operations without the guesswork")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Check configuration files against policy, without any device
    Check(check::Args),
    /// Compare two configurations by section, and show the commands between them
    Diff {
        from: PathBuf,
        to: PathBuf,
        /// Print the commands that turn the first into the second
        #[arg(long)]
        commands: bool,
    },
    /// Check an evidence file on its own
    Verify { file: PathBuf },
    /// Make a key for approving changes on this computer
    Key {
        /// Where to write the encrypted key
        file: PathBuf,
    },
    /// Review a plan from another computer and approve it with your key
    Approve {
        /// The plan, as exported from PRISM
        plan: PathBuf,
        #[arg(long)]
        key: PathBuf,
        /// How long the approval stays valid
        #[arg(long, default_value_t = 24, value_parser = clap::value_parser!(u32).range(1..=168))]
        hours: u32,
    },
    /// Write everything PRISM knows to one encrypted file. PRISM may be running
    Backup {
        file: PathBuf,
        /// Where the data is. The desktop app's folder by default
        #[arg(long)]
        data: Option<PathBuf>,
        /// Replace the file if it exists
        #[arg(long)]
        replace: bool,
    },
    /// Put a backup in place of PRISM's data, on this computer or a new one
    Restore {
        file: PathBuf,
        /// Where the data goes. The desktop app's folder by default
        #[arg(long)]
        data: Option<PathBuf>,
    },
    /// Run PRISM in a browser on this computer
    Serve(serve::Args),
    /// Run the simulated network on its own
    Lab {
        /// Devices to add to the 24 that are always there
        #[arg(long, default_value_t = 0, value_parser = clap::value_parser!(u32).range(0..=976))]
        extra: u32,
    },
    /// Measure collection, analysis and search on a simulated network
    Bench {
        #[arg(long, default_value_t = 500, value_parser = clap::value_parser!(u32).range(24..=1000))]
        devices: u32,
    },
    /// Write the TypeScript types of the interface, or check that they are current
    #[command(hide = true)]
    Types {
        file: PathBuf,
        #[arg(long)]
        check: bool,
    },
}

fn read(path: &PathBuf) -> Result<String> {
    let raw =
        std::fs::read(path).with_context(|| format!("{} could not be read", path.display()))?;
    Ok(String::from_utf8_lossy(&raw).into_owned())
}

fn config(path: &PathBuf) -> Result<Config> {
    let text = read(path)?;
    let os = match prism_core::cli::os_of_config(&text) {
        OsFamily::Unknown => OsFamily::IosXe,
        os => os,
    };
    Ok(Config::parse(&text, os))
}

fn diff(from: &PathBuf, to: &PathBuf, commands: bool) -> Result<ExitCode> {
    let (a, b) = (config(from)?.normalized(), config(to)?.normalized());
    if commands {
        match a.transition(&b) {
            Ok(lines) => lines.iter().for_each(|l| println!("{l}")),
            Err(refused) => {
                for r in refused {
                    eprintln!("{}: {}", r.section, r.reason);
                }
                bail!("some sections need a person");
            }
        }
        return Ok(ExitCode::SUCCESS);
    }
    let d = a.diff(&b);
    for s in &d.sections {
        println!("{}", if s.path.is_empty() { "(global)".into() } else { s.path.join(" › ") });
        for l in &s.lines {
            let mark = match l.op {
                DiffOp::Add => '+',
                DiffOp::Remove => '-',
                DiffOp::Context => ' ',
            };
            println!("  {mark} {}", prism_core::redact::line(&l.text));
        }
    }
    println!("{} added, {} removed", d.added, d.removed);
    // Like diff: 1 when there are differences.
    Ok(ExitCode::from(u8::from(!d.is_empty())))
}

fn verify(file: &PathBuf) -> Result<ExitCode> {
    let report = verify_evidence(&read(file)?).map_err(human)?;
    println!("Plan {}: {}", report.plan.id, report.plan.body.input.title);
    for c in &report.checks {
        let mark = match c.ok {
            Some(true) => "ok  ",
            Some(false) => "FAIL",
            None => "?   ",
        };
        println!("  {mark} {}: {}", c.name, c.detail);
    }
    Ok(if report.trustworthy() { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}

/// Engine errors carry a hint and a detail that people should see too.
pub(crate) fn human(e: prism_engine::error::Error) -> anyhow::Error {
    let mut text = e.message;
    let reference = e.reference.map(|r| format!("Reference {r}, also in the log"));
    for more in [e.hint, e.detail, reference].into_iter().flatten() {
        text.push_str("\n  ");
        text.push_str(&more);
    }
    anyhow::anyhow!(text)
}

/// Pipelines have to tell "something is wrong with the network" (1) from "PRISM could not
/// even look" (2).
#[tokio::main]
async fn main() -> ExitCode {
    // A certificate that nobody vouches for is shown to the person. It is not a fault of PRISM.
    let filter = tracing_subscriber::EnvFilter::try_from_env("PRISM_LOG")
        .unwrap_or_else(|_| "warn,rustls_platform_verifier=off".into());
    tracing_subscriber::fmt().with_env_filter(filter).with_writer(std::io::stderr).init();
    run(Cli::parse()).await.unwrap_or_else(|e| {
        eprintln!("Error: {e:?}");
        ExitCode::from(2)
    })
}

async fn run(cli: Cli) -> Result<ExitCode> {
    match cli.command {
        Command::Check(args) => check::run(&args),
        Command::Diff { from, to, commands } => diff(&from, &to, commands),
        Command::Verify { file } => verify(&file),
        Command::Key { file } => approve::new_key(&file).map(|()| ExitCode::SUCCESS),
        Command::Approve { plan, key, hours } => approve::approve(&plan, &key, hours),
        Command::Backup { file, data, replace } => {
            backup::make(&file, data, replace).map(|()| ExitCode::SUCCESS)
        }
        Command::Restore { file, data } => backup::restore(&file, data).map(|()| ExitCode::SUCCESS),
        Command::Serve(args) => serve::run(args).await.map(|()| ExitCode::SUCCESS),
        Command::Bench { devices } => bench::run(devices).await.map(|()| ExitCode::SUCCESS),
        Command::Lab { extra } => {
            let options =
                prism_lab::Options { extra: extra as usize, ..prism_lab::Options::default() };
            let lab = prism_lab::Lab::start(options).await?;
            println!(
                "Sign in as {} with {}",
                prism_lab::estate::USERNAME,
                prism_lab::estate::PASSWORD
            );
            println!("Catalyst Center: {}", lab.controller);
            for h in &lab.hosts {
                println!("{:<12} {}", h.device.spec.hostname, h.endpoint);
            }
            tokio::signal::ctrl_c().await?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Types { file, check } => {
            let text = prism_engine::rpc::typescript();
            if check {
                let current = read(&file)?.replace("\r\n", "\n");
                if current != text {
                    bail!(
                        "{} is out of date. Run `cargo run -p prism-cli -- types {0}`.",
                        file.display()
                    );
                }
            } else {
                std::fs::write(&file, text)?;
            }
            Ok(ExitCode::SUCCESS)
        }
    }
}
