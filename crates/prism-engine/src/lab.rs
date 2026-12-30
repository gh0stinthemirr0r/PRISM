//! Running the simulated network inside PRISM.

use prism_core::config::Config;
use prism_core::time::{self, Day};
use prism_lab::{Lab, estate as sim};
use rusqlite::params;
use serde::Serialize;
use serde_json::json;
use std::sync::atomic::Ordering;
use std::sync::{Arc, PoisonError};
use ts_rs::TS;

use crate::Engine;
use crate::error::{Error, Result};
use crate::inventory::{CredentialInput, SourceInput, SourceKind};
use crate::tls::TlsPolicy;

const CREDENTIAL: &str = "Simulated lab";
const CAMPUS: &str = "Lab Catalyst Center";
const DATA_CENTER: &str = "Lab data center";

#[derive(Debug, Clone, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LabStatus {
    pub running: bool,
    pub devices: usize,
    /// There is lab data in this workspace, running or not.
    pub present: bool,
}

impl Engine {
    pub async fn lab_status(&self) -> LabStatus {
        let lab = self.lab.lock().await;
        LabStatus {
            running: lab.is_some(),
            devices: lab.as_ref().map_or(0, |l| l.hosts.len()),
            present: self.estate().devices.values().any(|r| r.device.lab),
        }
    }

    /// Bring up the simulated network and connect PRISM to it. Safe to call again.
    pub async fn start_lab(self: &Arc<Self>, options: prism_lab::Options) -> Result<LabStatus> {
        let mut slot = self.lab.lock().await;
        if slot.is_none() {
            let lab = Lab::start(options).await.map_err(|e| {
                Error::internal(e).hint("Security software may be blocking local connections.")
            })?;
            self.connect_lab(&lab).await?;
            *self.lab_hosts.write().unwrap_or_else(PoisonError::into_inner) =
                lab.hosts.iter().map(|h| h.endpoint.to_string()).collect();
            *slot = Some(lab);
            self.audit_event("lab.start", "Simulated lab", json!({}));
        }
        drop(slot);
        self.changed("lab");
        Ok(self.lab_status().await)
    }

    /// The login of the simulated network. It is no secret, so it can always be made again.
    fn lab_credential(&self) -> Result<i64> {
        if let Some(c) = self.credentials()?.into_iter().find(|c| c.name == CREDENTIAL) {
            return Ok(c.id);
        }
        self.save_credential(CredentialInput {
            id: None,
            name: CREDENTIAL.into(),
            username: sim::USERNAME.into(),
            password: Some(sim::PASSWORD.into()),
            enable: Some(sim::ENABLE.into()),
            private_key: None,
        })
    }

    /// After all credentials were deleted: what is left of the simulated network needs its
    /// login back, or nothing of it could be read any more.
    pub(crate) fn restore_lab_login(&self) -> Result<()> {
        if !self.sources()?.iter().any(|s| s.lab) {
            return Ok(());
        }
        let credential = self.lab_credential()?;
        self.store.with(|c| {
            c.execute(
                "UPDATE sources SET cli_credential = ?1, api_credential = CASE kind WHEN 'catalyst' THEN ?1 END WHERE lab = 1",
                [credential],
            )?;
            Ok(())
        })
    }

    async fn connect_lab(self: &Arc<Self>, lab: &Lab) -> Result<()> {
        let credential = self.lab_credential()?;
        let existing = self.sources()?;
        let id_of = |name: &str| existing.iter().find(|s| s.lab && s.name == name).map(|s| s.id);
        let campus = self.save_source_as(
            SourceInput {
                id: id_of(CAMPUS),
                name: CAMPUS.into(),
                kind: SourceKind::Catalyst,
                url: lab.controller.clone(),
                tls: TlsPolicy::pin(&lab.controller_fingerprint),
                api_credential: Some(credential),
                cli_credential: Some(credential),
            },
            true,
        )?;
        let center = self.save_source_as(
            SourceInput {
                id: id_of(DATA_CENTER),
                name: DATA_CENTER.into(),
                kind: SourceKind::Manual,
                url: String::new(),
                tls: TlsPolicy::System,
                api_credential: None,
                cli_credential: Some(credential),
            },
            true,
        )?;
        // Nexus switches are not in Catalyst Center, so they arrive the way a file would.
        let csv: String = lab
            .hosts
            .iter()
            .map(|h| &h.device.spec)
            .filter(|s| s.os == prism_core::model::OsFamily::NxOs)
            .map(|s| {
                format!(
                    "{},{},{},{}\n",
                    s.hostname,
                    s.address,
                    s.site.split('/').next().unwrap_or("").trim(),
                    s.role
                )
            })
            .collect();
        self.import_devices(&format!("hostname,address,site,role\n{csv}"), Some(center))?;
        let sync = self.sync_source(campus)?;
        let done = self.wait_job(sync.id).await?;
        if let Some(e) = done.message.filter(|_| done.state != crate::jobs::JobState::Succeeded) {
            return Err(Error::internal(e));
        }
        // The addresses are invented; this is where the simulated switches really listen.
        self.store.tx(|t| {
            for h in &lab.hosts {
                t.execute(
                    "UPDATE devices SET connect_host = ?2, connect_port = ?3, lab = 1 WHERE address = ?1 AND source_id IN (?4, ?5)",
                    params![h.device.spec.address, h.endpoint.ip().to_string(), h.endpoint.port(), campus, center],
                )?;
                // Ports are handed out afresh each time, so old host keys mean nothing here.
                t.execute("DELETE FROM host_keys WHERE endpoint = ?1", [h.endpoint.to_string()])?;
            }
            Ok(())
        })?;
        self.reload_devices()
    }

    /// Four months of invented trend that lead to what was just measured, marked as such,
    /// so forecasts have something to show.
    pub(crate) fn seed_history(
        c: &rusqlite::Connection,
        today: Day,
        measured: &[(String, &'static str, f64)],
    ) -> Result<()> {
        if c.prepare("SELECT 1 FROM metrics WHERE day < ?1 LIMIT 1")?.exists([today])? {
            return Ok(());
        }
        for (i, (scope, name, now)) in measured.iter().enumerate() {
            let per_day = match *name {
                "score" => 0.085,
                "identity" => 0.16,
                "watts" => 1.6,
                "reclaimable" => -0.35,
                _ => [0.03, 0.012, 0.055, 0.004, 0.085, 0.02][i % 6],
            };
            let most = if matches!(*name, "watts" | "reclaimable") { f64::MAX } else { 100.0 };
            let wobble = |t: f64| ((t * 0.9 + i as f64).sin() + (t * 0.23).cos()) * 0.35;
            for ago in 1..=120_i64 {
                let t = ago as f64;
                let value = (now - per_day * t + wobble(t) - wobble(0.0)).clamp(0.0, most);
                c.prepare_cached("INSERT OR IGNORE INTO metrics(day, scope, name, value, simulated) VALUES (?1,?2,?3,?4,1)")?
                    .execute(params![today - time::days(ago), scope, name, value])?;
            }
        }
        Ok(())
    }

    /// Stop the simulator, and delete everything that came from it when asked.
    pub async fn stop_lab(&self, remove: bool) -> Result<LabStatus> {
        *self.lab.lock().await = None;
        self.lab_hosts.write().unwrap_or_else(PoisonError::into_inner).clear();
        if remove {
            for s in self.sources()?.iter().filter(|s| s.lab) {
                self.remove_source(s.id)?;
            }
            if let Some(c) = self.credentials()?.iter().find(|c| c.name == CREDENTIAL) {
                self.remove_credential(c.id)?;
            }
            self.store.with(|c| {
                c.execute("DELETE FROM metrics WHERE simulated = 1", [])?;
                Ok(())
            })?;
        }
        self.audit_event("lab.stop", "Simulated lab", json!({ "removed": remove }));
        self.changed("lab");
        Ok(self.lab_status().await)
    }

    /// How many logins the simulated switches have refused, for tests.
    pub async fn lab_refusals(&self) -> usize {
        let lab = self.lab.lock().await;
        let refused = |h: &prism_lab::Host| h.device.rejected.load(Ordering::Relaxed);
        lab.iter().flat_map(|l| &l.hosts).map(refused).sum()
    }

    /// The running and startup configuration as the simulated switch itself holds them.
    pub async fn lab_configs(&self, hostname: &str) -> Option<(Config, Config)> {
        let lab = self.lab.lock().await;
        let device = &lab.as_ref()?.host(hostname)?.device;
        Some((device.running(), device.startup()))
    }

    /// Edit a simulated switch behind PRISM's back, to see how drift is caught.
    pub async fn tamper_lab(&self, device: i64) -> Result<String> {
        let name = self.estate().get(device)?.device.hostname.clone();
        let lab = self.lab.lock().await;
        let host = lab
            .as_ref()
            .and_then(|l| l.host(&name))
            .ok_or_else(|| Error::invalid("Only a running lab device can be changed this way."))?;
        host.device.tamper(&[
            "ip http server",
            "snmp-server community public RO",
            "no logging host 10.0.0.60",
        ]);
        Ok(name)
    }
}
