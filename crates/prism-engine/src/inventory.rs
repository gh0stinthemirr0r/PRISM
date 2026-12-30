//! Credentials, sources and devices: what PRISM manages and how it gets in.

use prism_core::model::OsFamily;
use prism_core::time::Moment;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use ts_rs::TS;
use zeroize::Zeroizing;

use crate::catalyst::{ApiDevice, Catalyst, base_url};
use crate::error::{Code, Error, Result};
use crate::estate::{Device, Record};
use crate::jobs::Job;
use crate::ssh::{Algorithms, Endpoint, Login};
use crate::tls::{TlsPolicy, client_config};
use crate::{Engine, Event, brake};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum SourceKind {
    Catalyst,
    /// Entered by hand or imported from a file.
    Manual,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Credential {
    pub id: i64,
    pub name: String,
    pub username: String,
    pub uses_key: bool,
    pub has_enable: bool,
    pub used_by: u32,
    pub updated_at: Moment,
}

/// `None` keeps the stored secret. Secrets are write-only: PRISM never sends them back.
#[derive(Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(optional_fields = nullable)]
pub struct CredentialInput {
    pub id: Option<i64>,
    pub name: String,
    pub username: String,
    /// Also the passphrase of the private key, if there is one.
    pub password: Option<String>,
    pub enable: Option<String>,
    pub private_key: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
struct Secrets {
    password: String,
    enable: Option<String>,
    private_key: Option<String>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub id: i64,
    pub name: String,
    pub kind: SourceKind,
    pub url: String,
    pub tls: TlsPolicy,
    /// When the trust in its certificate ends, if that is soon. Then a person has to look at it again.
    pub confirm_by: Option<Moment>,
    pub api_credential: Option<i64>,
    pub cli_credential: Option<i64>,
    pub lab: bool,
    pub devices: u32,
    /// Its switches that other sources have too. PRISM counts them twice.
    pub overlaps: Vec<Overlap>,
    pub last_sync: Option<Moment>,
    pub last_error: Option<Error>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Overlap {
    /// The other source.
    pub source: String,
    pub devices: u32,
}

#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(optional_fields = nullable)]
pub struct SourceInput {
    pub id: Option<i64>,
    pub name: String,
    pub kind: SourceKind,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub tls: TlsPolicy,
    pub api_credential: Option<i64>,
    pub cli_credential: Option<i64>,
}

/// The algorithms that one device may use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum AlgorithmChoice {
    /// Whatever the settings say.
    Default,
    Modern,
    Compatible,
    Legacy,
}

impl AlgorithmChoice {
    fn own(self) -> Option<Algorithms> {
        match self {
            Self::Default => None,
            Self::Modern => Some(Algorithms::Modern),
            Self::Compatible => Some(Algorithms::Compatible),
            Self::Legacy => Some(Algorithms::Legacy),
        }
    }
}

/// Everything a person can edit about a device. Unset fields are left alone.
#[derive(Debug, Clone, Default, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(optional_fields = nullable)]
pub struct DeviceInput {
    pub id: Option<i64>,
    pub source_id: Option<i64>,
    pub hostname: Option<String>,
    pub address: Option<String>,
    pub site: Option<String>,
    pub role: Option<String>,
    pub tags: Option<Vec<String>>,
    pub notes: Option<String>,
    /// `host` or `host:port`; empty goes back to the management address.
    pub connect: Option<String>,
    /// 0 goes back to the source's credential.
    pub credential_id: Option<i64>,
    pub algorithms: Option<AlgorithmChoice>,
}

#[derive(Debug, Clone, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ImportReport {
    pub added: u32,
    pub updated: u32,
    pub missing: u32,
    pub skipped: Vec<String>,
    /// Left out, because another source has them.
    pub taken: Vec<String>,
}

pub(crate) fn json_column<T: serde::de::DeserializeOwned>(
    r: &Row,
    name: &str,
) -> rusqlite::Result<Option<T>> {
    Ok(r.get::<_, Option<String>>(name)?.and_then(|t| serde_json::from_str(&t).ok()))
}

fn device_from(r: &Row) -> rusqlite::Result<Device> {
    Ok(Device {
        id: r.get("id")?,
        source_id: r.get("source_id")?,
        source: r.get("source")?,
        hostname: r.get("hostname")?,
        address: r.get("address")?,
        site: r.get("site")?,
        role: r.get("role")?,
        os: OsFamily::from_key(&r.get::<_, String>("os")?),
        model: r.get("model")?,
        version: r.get("version")?,
        serial: r.get("serial")?,
        tags: json_column(r, "tags")?.unwrap_or_default(),
        notes: r.get("notes")?,
        connect_host: r.get("connect_host")?,
        connect_port: r.get("connect_port")?,
        credential_id: r.get("credential_id")?,
        algorithms: json_column(r, "algorithms")?,
        reachability: r.get("reachability")?,
        lab: r.get("lab")?,
        security: json_column(r, "security")?,
        last_error: json_column(r, "last_error")?,
        last_attempt: r.get("last_attempt")?,
        missing_since: r.get("missing_since")?,
    })
}

const DEVICE: &str =
    "SELECT d.*, s.name AS source FROM devices d JOIN sources s ON s.id = d.source_id";

pub(crate) fn load_device(c: &Connection, id: i64) -> Result<Device> {
    c.prepare_cached(&format!("{DEVICE} WHERE d.id = ?1"))?
        .query_row([id], device_from)
        .optional()?
        .ok_or_else(|| Error::missing("device"))
}

pub(crate) fn load_devices(c: &Connection) -> Result<Vec<Device>> {
    Ok(c.prepare(DEVICE)?.query_map([], device_from)?.collect::<Result<_, _>>()?)
}

pub(crate) fn named(what: &str, name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 80 || name.contains(char::is_control) {
        return Err(Error::invalid(format!("Give the {what} a name of up to 80 characters.")));
    }
    Ok(name.to_string())
}

/// A host name or address with nothing else in it.
pub(crate) fn host(text: &str) -> Result<String> {
    let text = text.trim();
    let ok = !text.is_empty()
        && text.len() <= 253
        && !text.starts_with('-')
        && text.chars().all(|c| c.is_ascii_alphanumeric() || ".-_:".contains(c));
    if ok {
        Ok(text.to_string())
    } else {
        Err(Error::invalid(format!("\"{text}\" is not a host name or address.")))
    }
}

fn host_port(text: &str) -> Result<(String, u16)> {
    match text.trim().rsplit_once(':') {
        // More than one colon is an IPv6 address without a port.
        Some((h, p)) if !h.contains(':') => {
            let port =
                p.parse().map_err(|_| Error::invalid(format!("\"{p}\" is not a port number.")))?;
            Ok((host(h)?, port))
        }
        _ => Ok((host(text)?, 22)),
    }
}

impl Engine {
    // ───────────────────────────── credentials ──────────────────────────────

    pub fn credentials(&self) -> Result<Vec<Credential>> {
        self.store.with(|c| {
            let mut q = c.prepare_cached(
                "SELECT id, name, username, kind, has_enable, updated_at,
                   (SELECT COUNT(*) FROM sources s WHERE s.api_credential = c.id OR s.cli_credential = c.id)
                 + (SELECT COUNT(*) FROM devices d WHERE d.credential_id = c.id)
                 FROM credentials c ORDER BY name COLLATE NOCASE",
            )?;
            let rows = q.query_map([], |r| {
                Ok(Credential {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    username: r.get(2)?,
                    uses_key: r.get::<_, String>(3)? == "key",
                    has_enable: r.get(4)?,
                    updated_at: r.get(5)?,
                    used_by: r.get(6)?,
                })
            })?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
    }

    fn secrets(&self, c: &Connection, id: i64) -> Result<(String, Secrets)> {
        let (username, sealed): (String, Vec<u8>) = c
            .prepare_cached("SELECT username, sealed FROM credentials WHERE id = ?1")?
            .query_row([id], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?
            .ok_or_else(|| Error::missing("credential"))?;
        let plain = self.vault.open_sealed(&format!("credential:{id}"), &sealed)?;
        Ok((username, serde_json::from_slice(&plain)?))
    }

    pub fn save_credential(&self, input: CredentialInput) -> Result<i64> {
        let name = named("credential", &input.name)?;
        let username = named("user", &input.username)?;
        let id = self.store.tx(|t| {
            let mut secrets = match input.id {
                Some(id) => self.secrets(t, id)?.1,
                None => Secrets::default(),
            };
            if let Some(p) = &input.password {
                secrets.password.clone_from(p);
            }
            if let Some(e) = &input.enable {
                secrets.enable = (!e.is_empty()).then(|| e.clone());
            }
            if let Some(k) = &input.private_key {
                secrets.private_key = (!k.trim().is_empty()).then(|| k.clone());
            }
            if let Some(key) = &secrets.private_key {
                let pass = (!secrets.password.is_empty()).then_some(secrets.password.as_str());
                russh::keys::decode_secret_key(key, pass).map_err(|e| {
                    Error::invalid("The private key could not be read. Check it and its passphrase.").detail(e)
                })?;
            } else if secrets.password.is_empty() {
                return Err(Error::invalid("Enter a password or a private key."));
            }
            let kind = if secrets.private_key.is_some() { "key" } else { "password" };
            let now = Moment::now();
            let id = match input.id {
                Some(id) => id,
                None => {
                    t.execute(
                        "INSERT INTO credentials(name, username, kind, sealed, created_at, updated_at) VALUES (?1,?2,?3,x'',?4,?4)",
                        params![name, username, kind, now],
                    )?;
                    t.last_insert_rowid()
                }
            };
            let plain = Zeroizing::new(serde_json::to_vec(&secrets)?);
            let sealed = self.vault.seal(&format!("credential:{id}"), &plain)?;
            t.execute(
                "UPDATE credentials SET name = ?2, username = ?3, kind = ?4, has_enable = ?5, sealed = ?6, updated_at = ?7 WHERE id = ?1",
                params![id, name, username, kind, secrets.enable.is_some(), sealed, now],
            )?;
            let action = if input.id.is_some() { "credential.update" } else { "credential.create" };
            self.audit.append_in(t, &self.actor, action, &name, &json!({ "username": username }))?;
            Ok(id)
        })?;
        // Whatever was wrong with it may be right now.
        brake::lock(&self.stopped).remove(&id);
        self.changed("credentials");
        Ok(id)
    }

    pub fn remove_credential(&self, id: i64) -> Result<()> {
        self.store.tx(|t| {
            let name: String =
                t.query_row("SELECT name FROM credentials WHERE id = ?1", [id], |r| r.get(0))?;
            t.execute("DELETE FROM credentials WHERE id = ?1", [id])?;
            self.audit.append_in(t, &self.actor, "credential.delete", &name, &json!({}))?;
            Ok(())
        })?;
        self.changed("credentials");
        Ok(())
    }

    pub fn login(&self, credential: i64) -> Result<Login> {
        let (username, s) = self.store.with(|c| self.secrets(c, credential))?;
        Ok(Login {
            username,
            password: Zeroizing::new(s.password),
            enable: s.enable.map(Zeroizing::new),
            private_key: s.private_key.map(Zeroizing::new),
        })
    }

    /// How to reach a device and who to log in as.
    pub fn access(&self, device: &Device) -> Result<(Endpoint, Login, Algorithms)> {
        let login = self.login(self.credential_of(device)?)?;
        let tier = device.algorithms.unwrap_or(self.settings().algorithms);
        Ok((device.endpoint(), login, tier))
    }

    /// The device's own credential, or the one of the source it belongs to.
    pub(crate) fn credential_of(&self, device: &Device) -> Result<i64> {
        match device.credential_id {
            Some(id) => Ok(id),
            None => self
                .store
                .with(|c| {
                    Ok(c.query_row(
                        "SELECT cli_credential FROM sources WHERE id = ?1",
                        [device.source_id],
                        |r| r.get::<_, Option<i64>>(0),
                    )?)
                })?
                .ok_or_else(|| {
                    Error::invalid(format!("No login is set for {}.", device.hostname)).hint(
                        "Choose a credential for the device, or for the source it belongs to.",
                    )
                }),
        }
    }

    // ─────────────────────────────── sources ────────────────────────────────

    pub fn sources(&self) -> Result<Vec<Source>> {
        let mut sources = self.load_sources()?;
        let overlaps = self.estate().overlaps();
        for s in &mut sources {
            s.overlaps = overlaps.get(&s.id).cloned().unwrap_or_default();
        }
        Ok(sources)
    }

    fn load_sources(&self) -> Result<Vec<Source>> {
        let now = Moment::now();
        self.store.with(|c| {
            let mut q = c.prepare_cached(
                "SELECT s.*, (SELECT COUNT(*) FROM devices d WHERE d.source_id = s.id) AS devices FROM sources s ORDER BY name",
            )?;
            let rows = q.query_map([], |r| {
                let tls: TlsPolicy = json_column(r, "tls")?.unwrap_or_default();
                let lab = r.get("lab")?;
                Ok(Source {
                    id: r.get("id")?,
                    name: r.get("name")?,
                    kind: if r.get::<_, String>("kind")? == "catalyst" { SourceKind::Catalyst } else { SourceKind::Manual },
                    url: r.get("url")?,
                    // The simulated controller gets a new certificate at every start.
                    confirm_by: if lab { None } else { tls.confirm_by(now) },
                    tls,
                    api_credential: r.get("api_credential")?,
                    cli_credential: r.get("cli_credential")?,
                    lab,
                    devices: r.get("devices")?,
                    overlaps: Vec::new(),
                    last_sync: r.get("last_sync")?,
                    last_error: json_column(r, "last_error")?,
                })
            })?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
    }

    pub fn source(&self, id: i64) -> Result<Source> {
        self.sources()?.into_iter().find(|s| s.id == id).ok_or_else(|| Error::missing("source"))
    }

    pub fn save_source(&self, input: SourceInput) -> Result<i64> {
        // Whatever comes from these counts as simulated, so they must not lead anywhere else.
        if let Some(id) = input.id
            && self.source(id)?.lab
        {
            return Err(Error::denied("PRISM looks after the simulated network by itself."));
        }
        self.save_source_as(input, false)
    }

    pub(crate) fn save_source_as(&self, input: SourceInput, lab: bool) -> Result<i64> {
        let name = named("source", &input.name)?;
        let policy = input.tls.bounded();
        let (kind, url) = match input.kind {
            SourceKind::Catalyst => {
                client_config(&policy)?;
                if input.api_credential.is_none() {
                    return Err(Error::invalid("Choose the credential for Catalyst Center."));
                }
                ("catalyst", base_url(&input.url)?)
            }
            SourceKind::Manual => ("manual", String::new()),
        };
        let tls = serde_json::to_string(&policy)?;
        let id = self.store.tx(|t| {
            let id = match input.id {
                Some(id) => {
                    t.execute(
                        "UPDATE sources SET name = ?2, url = ?3, tls = ?4, api_credential = ?5, cli_credential = ?6 WHERE id = ?1",
                        params![id, name, url, tls, input.api_credential, input.cli_credential],
                    )?;
                    id
                }
                None => {
                    t.execute(
                        "INSERT INTO sources(name, kind, url, tls, api_credential, cli_credential, lab, created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
                        params![name, kind, url, tls, input.api_credential, input.cli_credential, lab, Moment::now()],
                    )?;
                    t.last_insert_rowid()
                }
            };
            let action = if input.id.is_some() { "source.update" } else { "source.create" };
            self.audit.append_in(t, &self.actor, action, &name, &json!({ "kind": kind, "url": url, "tls": policy }))?;
            Ok(id)
        })?;
        self.changed("sources");
        self.reload_devices()?;
        Ok(id)
    }

    /// Remove a source together with its devices and everything collected from them.
    pub fn remove_source(&self, id: i64) -> Result<()> {
        let source = self.source(id)?;
        self.store.tx(|t| {
            t.execute("DELETE FROM sources WHERE id = ?1", [id])?;
            self.audit.append_in(
                t,
                &self.actor,
                "source.delete",
                &source.name,
                &json!({ "devices": source.devices }),
            )?;
            Ok(())
        })?;
        self.changed("sources");
        self.reload_devices()
    }

    pub fn catalyst(&self, source: &Source) -> Result<Catalyst> {
        let credential = source
            .api_credential
            .ok_or_else(|| Error::invalid("This source has no API credential."))?;
        let login = self.login(credential)?;
        Catalyst::new(&source.url, &source.tls, login.username, login.password)
    }

    pub fn sync_source(self: &Arc<Self>, id: i64) -> Result<Job> {
        let source = self.source(id)?;
        if source.kind != SourceKind::Catalyst {
            return Err(Error::invalid("Only Catalyst Center can be synchronized."));
        }
        let engine = self.clone();
        self.start_job("sync", format!("Synchronize {}", source.name), None, move |p| async move {
            p.total(1);
            let Some(result) = p.unless_stopped(engine.sync(&source)).await else {
                return Ok(());
            };
            let error = result.as_ref().err().map(serde_json::to_string).transpose()?;
            engine.store.with(|c| {
                c.execute(
                    "UPDATE sources SET last_error = ?2, last_sync = COALESCE(?3, last_sync) WHERE id = ?1",
                    params![source.id, error, result.is_ok().then(Moment::now)],
                )?;
                Ok(())
            })?;
            engine.changed("sources");
            let report = result?;
            p.end(&source.name, None, &Ok(()));
            let counts = [
                (report.added, "added"),
                (report.updated, "updated"),
                (report.missing, "no longer there"),
                (u32::try_from(report.skipped.len()).unwrap_or(u32::MAX), "left out"),
            ];
            let said: Vec<_> =
                counts.iter().filter(|c| c.0 > 0).map(|(n, what)| format!("{n} {what}")).collect();
            p.message(if said.is_empty() { "It has no switches".into() } else { said.join(", ") });
            Ok(())
        })
    }

    async fn sync(&self, source: &Source) -> Result<ImportReport> {
        let devices = self.catalyst(source)?.devices().await?;
        let pattern = self.settings().site_pattern.clone();
        let mut report = ImportReport::default();
        self.store.tx(|t| {
            let mut seen = BTreeSet::new();
            for d in &devices {
                let Some(row) = usable(d) else {
                    report.skipped.push(d.hostname.clone().unwrap_or_else(|| d.id.clone()));
                    continue;
                };
                seen.insert(d.id.clone());
                let location = d.snmp_location.as_deref().or(d.location_name.as_deref()).unwrap_or("").trim();
                let site = match location.split('/').next().map(str::trim) {
                    Some(s) if !s.is_empty() => s.to_string(),
                    _ => pattern.site(row.0),
                };
                let first = |v: &Option<String>| v.as_deref().and_then(|v| v.split(',').next()).map(|v| v.trim().to_string());
                let os = match d.software_type.as_deref().unwrap_or("") {
                    "IOS-XE" | "Cisco IOS XE" => "ios-xe",
                    "IOS" => "ios",
                    "NX-OS" => "nx-os",
                    _ => "unknown",
                };
                let new = !t
                    .prepare_cached("SELECT 1 FROM devices WHERE source_id = ?1 AND external_id = ?2")?
                    .exists(params![source.id, d.id])?;
                t.prepare_cached(
                    "INSERT INTO devices(source_id, external_id, hostname, address, site, role, os, model, version, serial, reachability, lab, created_at)
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)
                     ON CONFLICT(source_id, external_id) DO UPDATE SET hostname = ?3, address = ?4,
                       site = CASE site WHEN '' THEN ?5 ELSE site END, role = ?6, reachability = ?11, missing_since = NULL",
                )?
                .execute(params![
                    source.id, d.id, row.0, row.1, site, d.role.as_deref().unwrap_or(""), os,
                    first(&d.platform_id), d.software_version, first(&d.serial_number),
                    d.reachability_status, source.lab, Moment::now()
                ])?;
                if new { report.added += 1 } else { report.updated += 1 }
            }
            // Devices that disappeared are kept and marked: their history still matters.
            let known: Vec<(i64, String)> = t
                .prepare("SELECT id, external_id FROM devices WHERE source_id = ?1 AND missing_since IS NULL")?
                .query_map([source.id], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Result<_, _>>()?;
            for (id, _) in known.iter().filter(|(_, e)| !seen.contains(e)) {
                t.execute("UPDATE devices SET missing_since = ?2 WHERE id = ?1", params![id, Moment::now()])?;
                report.missing += 1;
            }
            self.audit.append_in(t, &self.actor, "source.sync", &source.name,
                &json!({ "added": report.added, "updated": report.updated, "missing": report.missing }))?;
            Ok(())
        })?;
        self.reload_devices()?;
        Ok(report)
    }

    // ─────────────────────────────── devices ────────────────────────────────

    /// Read the device list again and keep what was collected for devices that remain.
    pub fn reload_devices(&self) -> Result<()> {
        let devices = self.store.with(load_devices)?;
        let mut estate = self.estate_mut();
        let keep: BTreeSet<i64> = devices.iter().map(|d| d.id).collect();
        estate.devices.retain(|id, _| keep.contains(id));
        for device in devices {
            let view = estate.devices.get(&device.id).and_then(|r| r.view.clone());
            estate.devices.insert(device.id, Arc::new(Record { device, view }));
        }
        estate.revision += 1;
        let revision = estate.revision;
        drop(estate);
        self.emit(Event::Estate { revision, device_id: None });
        Ok(())
    }

    pub fn save_device(&self, input: DeviceInput) -> Result<i64> {
        let connect = match input.connect.as_deref().map(str::trim) {
            None => None,
            Some("") => Some((None, None)),
            Some(text) => {
                let (h, p) = host_port(text)?;
                Some((Some(h), Some(p)))
            }
        };
        let tags = input.tags.map(|t| {
            let clean: BTreeSet<String> = t
                .iter()
                .map(|t| t.trim().to_lowercase())
                .filter(|t| !t.is_empty() && t.len() <= 40)
                .collect();
            clean.into_iter().collect::<Vec<_>>()
        });
        // Without a name it goes by its address, until the switch says what it is called.
        let hostname = input.hostname.as_deref().map(str::trim).filter(|h| !h.is_empty());
        let id = self.store.tx(|t| {
            let others = endpoints(t)?;
            let id = match input.id {
                Some(id) => id,
                None => {
                    let address = host(input.address.as_deref().unwrap_or(""))?;
                    let hostname = named("device", hostname.unwrap_or(&address))?;
                    let source = match input.source_id {
                        Some(s) => s,
                        None => manual_source(t)?,
                    };
                    let site = self.settings().site_pattern.site(&hostname);
                    t.execute(
                        "INSERT INTO devices(source_id, external_id, hostname, address, site, created_at) VALUES (?1,?2,?3,?2,?4,?5)",
                        params![source, address, hostname, site, Moment::now()],
                    )?;
                    t.last_insert_rowid()
                }
            };
            let before = load_device(t, id)?;
            let hostname = hostname.map(|h| named("device", h)).transpose()?;
            let address = input.address.as_deref().map(host).transpose()?;
            if before.lab {
                let moved = address.as_ref().is_some_and(|a| *a != before.address)
                    || connect.as_ref().is_some_and(|(h, p)| {
                        *h != before.connect_host || *p != before.connect_port
                    });
                if moved {
                    return Err(Error::denied(
                        "PRISM decides where simulated switches are. Everything else about them can be changed.",
                    ));
                }
            }
            t.execute(
                "UPDATE devices SET hostname = COALESCE(?2, hostname), address = COALESCE(?3, address), site = COALESCE(?4, site),
                   role = COALESCE(?5, role), tags = COALESCE(?6, tags), notes = COALESCE(?7, notes) WHERE id = ?1",
                params![
                    id, hostname, address, input.site.as_deref().map(str::trim), input.role.as_deref().map(str::trim),
                    tags.as_ref().map(serde_json::to_string).transpose()?, input.notes
                ],
            )?;
            if let Some((h, p)) = &connect {
                t.execute("UPDATE devices SET connect_host = ?2, connect_port = ?3 WHERE id = ?1", params![id, h, p])?;
            }
            let at = load_device(t, id)?.endpoint();
            if (input.id.is_none() || at != before.endpoint())
                && let Some(other) = others.get(&at).filter(|o| o.id != id)
            {
                return Err(Error::invalid(format!("{at} is {other} already.")));
            }
            if let Some(c) = input.credential_id {
                t.execute("UPDATE devices SET credential_id = ?2 WHERE id = ?1", params![id, (c > 0).then_some(c)])?;
            }
            if let Some(a) = input.algorithms.map(AlgorithmChoice::own) {
                let text = a.map(|a| serde_json::to_string(&a)).transpose()?;
                t.execute("UPDATE devices SET algorithms = ?2 WHERE id = ?1", params![id, text])?;
                // Allowing old cryptography deserves its own line in the audit log.
                if before.algorithms != a {
                    self.audit.append_in(t, &self.actor, "device.algorithms", &before.hostname, &json!({ "allow": a }))?;
                }
            }
            let action = if input.id.is_some() { "device.update" } else { "device.create" };
            self.audit.append_in(t, &self.actor, action, &before.hostname, &json!({}))?;
            Ok(id)
        })?;
        self.refresh_device(id)?;
        Ok(id)
    }

    pub fn remove_devices(&self, ids: &[i64]) -> Result<()> {
        self.store.tx(|t| {
            for id in ids {
                let d = load_device(t, *id)?;
                t.execute("DELETE FROM devices WHERE id = ?1", [id])?;
                self.audit.append_in(
                    t,
                    &self.actor,
                    "device.delete",
                    &d.hostname,
                    &json!({ "address": d.address }),
                )?;
            }
            Ok(())
        })?;
        self.reload_devices()
    }

    /// Accept a device's new host key.
    pub fn trust_host_key(&self, id: i64) -> Result<()> {
        let record = self.estate().get(id)?;
        let (endpoint, _, _) = self.access(&record.device)?;
        self.host_keys.forget(&endpoint.to_string())?;
        self.audit.append(
            &self.actor,
            "device.trust-host-key",
            &record.device.hostname,
            &json!({ "endpoint": endpoint.to_string() }),
        )?;
        Ok(())
    }

    /// Load one device row again after it changed.
    pub(crate) fn refresh_device(&self, id: i64) -> Result<()> {
        let device = self.store.with(|c| load_device(c, id))?;
        let mut estate = self.estate_mut();
        let view = estate.devices.get(&id).and_then(|r| r.view.clone());
        estate.put(Record { device, view });
        let revision = estate.revision;
        drop(estate);
        self.emit(Event::Estate { revision, device_id: Some(id) });
        Ok(())
    }
}

/// The source for devices entered by hand, created the first time it is needed.
pub(crate) fn manual_source(c: &Connection) -> Result<i64> {
    let found = c
        .query_row(
            "SELECT id FROM sources WHERE kind = 'manual' AND lab = 0 ORDER BY id LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(id) = found {
        return Ok(id);
    }
    c.execute(
        "INSERT INTO sources(name, kind, created_at) VALUES ('My devices', 'manual', ?1)",
        [Moment::now()],
    )?;
    Ok(c.last_insert_rowid())
}

/// A device that is there already.
pub(crate) struct Holder {
    pub id: i64,
    pub hostname: String,
    pub source: String,
}

impl std::fmt::Display for Holder {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{} from {}", self.hostname, self.source)
    }
}

/// Who is reached where, as far as PRISM knows.
pub(crate) fn endpoints(c: &Connection) -> Result<HashMap<Endpoint, Holder>> {
    let mut q = c.prepare_cached(
        "SELECT LOWER(COALESCE(d.connect_host, d.address)), COALESCE(d.connect_port, 22), d.id, d.hostname, s.name
         FROM devices d JOIN sources s ON s.id = d.source_id",
    )?;
    let rows = q.query_map([], |r| {
        let holder = Holder { id: r.get(2)?, hostname: r.get(3)?, source: r.get(4)? };
        Ok((Endpoint { host: r.get(0)?, port: r.get(1)? }, holder))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Hostname and address of anything PRISM can manage. Access points and the like have no CLI.
fn usable(d: &ApiDevice) -> Option<(&str, &str)> {
    let family = d.family.as_deref().unwrap_or("");
    let switch = family.is_empty() || family.contains("Switch") || family.contains("Routers");
    let name = d.hostname.as_deref().map(str::trim).filter(|h| !h.is_empty())?;
    let address = d.management_ip_address.as_deref().map(str::trim).filter(|a| host(a).is_ok())?;
    // Catalyst Center reports fully qualified names on some releases.
    let short = if name.parse::<std::net::IpAddr>().is_ok() {
        name
    } else {
        name.split('.').next().unwrap_or(name)
    };
    switch.then_some((short, address))
}

impl From<csv::Error> for Error {
    fn from(e: csv::Error) -> Self {
        Self::new(Code::Invalid, "The file could not be read as CSV.").detail(e)
    }
}
