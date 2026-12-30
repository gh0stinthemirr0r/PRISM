//! Backups without a window: for a scheduled task, or to move PRISM to another computer.

use anyhow::{Result, bail};
use prism_engine::backup::{self, Made};
use prism_engine::error::Code;
use prism_engine::vault::KeyStore;
use prism_engine::{Options, vault::MIN_PASSPHRASE};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

/// The passphrase of a backup, for tasks that run without a person.
const OF_BACKUP: &str = "PRISM_BACKUP_PASSPHRASE";
/// The passphrase of PRISM itself, if it has one.
const OF_PRISM: &str = "PRISM_PASSPHRASE";

fn options(data: Option<PathBuf>) -> Result<Options> {
    match data {
        Some(dir) => Ok(Options::at(dir, KeyStore::Os)),
        None => Options::usual().map_err(crate::human),
    }
}

fn given(name: &str) -> Option<Zeroizing<String>> {
    std::env::var(name).ok().filter(|v| !v.is_empty()).map(Zeroizing::new)
}

fn ask(question: &str) -> Result<Zeroizing<String>> {
    Ok(Zeroizing::new(rpassword::prompt_password(question)?))
}

pub fn make(file: &Path, data: Option<PathBuf>, replace: bool) -> Result<()> {
    let options = options(data)?;
    if file.exists() && !replace {
        bail!("{} exists already. Use --replace to replace it", file.display());
    }
    let passphrase = match given(OF_BACKUP) {
        Some(p) => p,
        None => {
            let first =
                ask(&format!("Passphrase for the backup, at least {MIN_PASSPHRASE} characters: "))?;
            if *first != *ask("Again: ")? {
                bail!("the two do not match");
            }
            first
        }
    };
    let own = given(OF_PRISM);
    let write = |own: Option<&str>| backup::back_up(&options, file, &passphrase, own);
    let made: Made = match write(own.as_ref().map(|p| p.as_str())) {
        // Only now is it known that PRISM has a passphrase of its own.
        Err(e) if e.code == Code::AuthFailed && own.is_none() => {
            write(Some(&ask("PRISM's own passphrase: ")?)).map_err(crate::human)?
        }
        other => other.map_err(crate::human)?,
    };
    println!("{} holds everything of {}", file.display(), made.at.local("%Y-%m-%d %H:%M"));
    println!("Only the passphrase opens it. Keep the two apart.");
    Ok(())
}

pub fn restore(file: &Path, data: Option<PathBuf>) -> Result<()> {
    let options = options(data)?;
    let passphrase = match given(OF_BACKUP) {
        Some(p) => p,
        None => ask("Passphrase of the backup: ")?,
    };
    let done = backup::restore(&options, file, &passphrase).map_err(crate::human)?;
    println!("{} is as it was on {}", options.dir.display(), done.made_at.local("%Y-%m-%d %H:%M"));
    if done.protected {
        println!("From now on PRISM asks for the passphrase of the backup.");
    }
    if let Some(before) = done.before {
        println!("What was there before is in {}", before.display());
    }
    Ok(())
}
