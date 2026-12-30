//! Opening, locking and, if all else fails, starting over.

use std::sync::Arc;

use prism_core::time::Moment;
use serde::Serialize;
use serde_json::json;
use ts_rs::TS;

use crate::change::LiveAccess;
use crate::error::{Code, Error, Result};
use crate::lab::LabStatus;
use crate::settings::Theme;
use crate::{Engine, Event};

/// What has to be typed before everything encrypted is thrown away.
pub const START_OVER: &str = "start over";

/// The first thing a window asks for. While PRISM is locked it says little else.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AppStatus {
    pub version: String,
    pub locked: bool,
    /// The key for this data is missing from the operating system's credential store.
    pub broken: bool,
    pub has_passphrase: bool,
    pub theme: Theme,
    pub lock_after_minutes: u32,
    pub actor: String,
    pub devices: usize,
    pub collected: usize,
    pub lab: LabStatus,
    pub live: Option<LiveAccess>,
    pub data_folder: String,
    pub last_backup: Option<Moment>,
}

impl Engine {
    pub async fn app_status(&self) -> Result<AppStatus> {
        let settings = self.settings();
        let mut out = AppStatus {
            version: env!("CARGO_PKG_VERSION").into(),
            locked: self.vault.is_locked(),
            broken: self.vault.is_broken(),
            has_passphrase: self.vault.has_passphrase()?,
            theme: settings.theme,
            lock_after_minutes: settings.lock_after_minutes,
            actor: self.actor.clone(),
            devices: 0,
            collected: 0,
            lab: LabStatus::default(),
            live: None,
            data_folder: String::new(),
            last_backup: None,
        };
        if !out.locked && !out.broken {
            out.lab = self.lab_status().await;
            out.live = self.live()?;
            out.data_folder = self.dir.display().to_string();
            out.last_backup = self.last_backup()?;
            let estate = self.estate();
            out.devices = estate.devices.len();
            out.collected = estate.devices.values().filter(|r| r.view.is_some()).count();
        }
        Ok(out)
    }

    pub fn lock(&self) -> Result<()> {
        self.vault.lock()?;
        self.audit_event("vault.lock", "PRISM", json!({}));
        self.emit(Event::Lock { locked: true });
        Ok(())
    }

    /// Guessing leaves a trace, wherever it happens.
    pub(crate) fn wrong_passphrase(&self, e: &Error) {
        if e.code == Code::AuthFailed {
            self.audit_event("vault.unlock-failed", "PRISM", json!({}));
        }
    }

    pub fn unlock(&self, passphrase: &str) -> Result<()> {
        let first = !self.vault.is_ready();
        self.vault.unlock(passphrase).inspect_err(|e| self.wrong_passphrase(e))?;
        self.audit_event("vault.unlock", "PRISM", json!({}));
        if first {
            // Nothing could be decrypted before now.
            self.reanalyze()?;
        }
        self.emit(Event::Lock { locked: false });
        Ok(())
    }

    /// Set, change or remove (`None`) the passphrase.
    pub fn change_passphrase(&self, current: Option<&str>, new: Option<&str>) -> Result<()> {
        self.vault.set_passphrase(current, new).inspect_err(|e| self.wrong_passphrase(e))?;
        let what = if new.is_some() { "vault.passphrase-set" } else { "vault.passphrase-removed" };
        self.audit_event(what, "PRISM", json!({}));
        self.changed("vault");
        Ok(())
    }

    /// Throw away everything encrypted and make a new key. The only way back when the
    /// passphrase is forgotten or the key is gone. Credentials, configurations, plans and
    /// recordings go. Devices, their ports, policies, exceptions and the audit log stay.
    ///
    /// Whoever does this may not be who was here before. Nothing that person had going may
    /// be within reach afterwards: not their sessions, nor their permission for real switches.
    pub async fn start_over(self: &Arc<Self>, confirm: &str) -> Result<()> {
        if confirm.trim().to_lowercase() != START_OVER {
            return Err(Error::invalid(format!("Type \"{START_OVER}\" to confirm.")));
        }
        let _quiet = self.quiet().await?;
        let engine = self.clone();
        tokio::task::spawn_blocking(move || engine.erase()).await?
    }

    fn erase(&self) -> Result<()> {
        self.vault.reset()?;
        self.forget_terminals();
        self.store.tx(|t| {
            t.execute("DELETE FROM meta WHERE key = ?1", [crate::change::LIVE])?;
            t.execute_batch(
                "DELETE FROM credentials; DELETE FROM configs; DELETE FROM plans; DELETE FROM session_logs;
                 UPDATE snapshots SET config_id = NULL; DELETE FROM meta WHERE key = 'audit-head';",
            )?;
            // Signed with the new key, this vouches for the hash chain up to here.
            self.audit.append_in(t, &self.actor, crate::audit::RESET, "PRISM", &json!({}))?;
            Ok(())
        })?;
        self.restore_lab_login()?;
        self.reanalyze()?;
        self.emit(Event::Lock { locked: false });
        self.changed("live");
        Ok(())
    }
}
