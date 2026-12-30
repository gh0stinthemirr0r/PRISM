//! Configuration history: what changed, when, and where a line occurs.

use prism_core::config::{Config, ConfigDiff};
use prism_core::redact;
use prism_core::time::Moment;
use regex::RegexBuilder;
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use zeroize::Zeroizing;

use crate::Engine;
use crate::error::{Error, Result};

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ConfigVersion {
    pub id: i64,
    pub device_id: i64,
    pub first_seen: Moment,
    pub last_seen: Moment,
    pub lines: u32,
    pub added: u32,
    pub removed: u32,
    /// The plan that led to this version. Without one, PRISM found it like this.
    pub plan: Option<i64>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ConfigChange {
    #[serde(flatten)]
    pub version: ConfigVersion,
    pub hostname: String,
    pub site: String,
    /// The version before it, to compare with.
    pub previous: Option<i64>,
}

#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ConfigSearch {
    pub text: String,
    #[serde(default)]
    pub regex: bool,
    /// Only inside sections that start with this, such as `interface` or `router`.
    #[serde(default)]
    pub section: String,
    /// Devices whose configuration does *not* contain the text.
    #[serde(default)]
    pub missing: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ConfigHit {
    pub device_id: i64,
    pub hostname: String,
    pub version: i64,
    pub section: Option<String>,
    pub line: String,
}

#[derive(Debug, Clone, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ConfigHits {
    /// Devices searched, and devices with at least one hit.
    pub searched: u32,
    pub devices: u32,
    pub total: u32,
    pub hits: Vec<ConfigHit>,
}

const SHOWN: usize = 1000;
const PER_DEVICE: usize = 100;

fn row(r: &rusqlite::Row) -> rusqlite::Result<ConfigVersion> {
    Ok(ConfigVersion {
        id: r.get("id")?,
        device_id: r.get("device_id")?,
        first_seen: r.get("first_seen")?,
        last_seen: r.get("last_seen")?,
        lines: r.get("lines")?,
        added: r.get("added")?,
        removed: r.get("removed")?,
        plan: r.get("plan")?,
    })
}

pub(crate) fn hide_diff(mut diff: ConfigDiff) -> ConfigDiff {
    for l in diff.sections.iter_mut().flat_map(|s| &mut s.lines) {
        l.text = redact::line(&l.text).into_owned();
    }
    diff
}

impl Engine {
    pub fn config_versions(&self, device: i64) -> Result<Vec<ConfigVersion>> {
        self.store.with(|c| {
            let mut q =
                c.prepare_cached("SELECT * FROM configs WHERE device_id = ?1 ORDER BY id DESC")?;
            Ok(q.query_map([device], row)?.collect::<Result<_, _>>()?)
        })
    }

    /// The latest configuration changes anywhere, leaving out first collections.
    pub fn config_changes(&self, limit: u32) -> Result<Vec<ConfigChange>> {
        let estate = self.estate();
        self.store.with(|c| {
            let mut q = c.prepare_cached(
                "SELECT * FROM (SELECT *, LAG(id) OVER (PARTITION BY device_id ORDER BY id) AS previous FROM configs)
                 WHERE previous IS NOT NULL ORDER BY id DESC LIMIT ?1",
            )?;
            let rows = q.query_map([limit.min(1000)], |r| Ok((row(r)?, r.get("previous")?)))?;
            let mut out = Vec::new();
            for r in rows {
                let (version, previous) = r?;
                let Ok(record) = estate.get(version.device_id) else { continue };
                let (hostname, site) = (record.device.hostname.clone(), record.device.site.clone());
                out.push(ConfigChange { version, hostname, site, previous });
            }
            Ok(out)
        })
    }

    /// A stored configuration for people: secrets are hidden.
    pub fn config_text(&self, version: i64) -> Result<String> {
        Ok(redact::config(&self.config_version(version)?.1))
    }

    fn parsed(&self, version: i64) -> Result<Config> {
        let (device, text) = self.config_version(version)?;
        let record = self.estate().get(device)?;
        Ok(Config::parse(&text, record.view.as_ref().map_or(record.device.os, |v| v.facts.os)))
    }

    /// What it takes to get from one version to another, also across devices.
    pub fn config_diff(&self, from: i64, to: i64) -> Result<ConfigDiff> {
        Ok(hide_diff(self.parsed(from)?.normalized().diff(&self.parsed(to)?.normalized())))
    }

    /// Search the newest configuration of every device.
    pub fn search_configs(&self, s: &ConfigSearch) -> Result<ConfigHits> {
        let text = s.text.trim();
        let within = s.section.trim().to_lowercase();
        if text.chars().count() < 2 && !(text.is_empty() && within.chars().count() >= 2) {
            return Err(Error::invalid("Enter at least two characters."));
        }
        let pattern = if s.regex { text.to_string() } else { regex::escape(text) };
        let find =
            RegexBuilder::new(&pattern)
                .case_insensitive(true)
                .size_limit(1 << 20)
                .build()
                .map_err(|e| Error::invalid("This is not a valid regular expression.").detail(e))?;
        let devices: Vec<(i64, String, i64)> = self
            .estate()
            .devices
            .values()
            .filter_map(|r| {
                Some((r.device.id, r.device.hostname.clone(), r.view.as_ref()?.config_id?))
            })
            .collect();

        let whole = text.is_empty();
        let found = crate::in_parallel(&devices, |(id, hostname, version)| {
            let (mut count, mut out) = (0u32, Vec::new());
            let text: Zeroizing<String> = self.config_version(*version)?.1;
            let mut section: Option<&str> = None;
            let mut lines = text.lines().peekable();
            while let Some(line) = lines.next() {
                let nested = line.starts_with(' ');
                if !nested {
                    section = (!line.trim().is_empty() && line.trim() != "!").then_some(line);
                }
                if !within.is_empty()
                    && !section.is_some_and(|s| s.to_lowercase().starts_with(within.as_str()))
                {
                    continue;
                }
                // A section on its own is shown whole. Its heading comes with the lines below it.
                if whole && !nested && lines.peek().is_some_and(|l| l.starts_with(' ')) {
                    continue;
                }
                // Match what is shown, so a search cannot be used to guess a secret.
                let shown = redact::line(line);
                if !find.is_match(&shown) {
                    continue;
                }
                count += 1;
                // Everything is counted, but no single device fills the page.
                if out.len() < PER_DEVICE {
                    out.push(ConfigHit {
                        device_id: *id,
                        hostname: hostname.clone(),
                        version: *version,
                        section: section.filter(|_| nested).map(|s| redact::line(s).into_owned()),
                        line: shown.trim().to_string(),
                    });
                }
            }
            Ok((count, out))
        })?;
        let mut out = ConfigHits { searched: devices.len() as u32, ..ConfigHits::default() };
        for ((id, hostname, version), (count, hits)) in devices.iter().zip(found) {
            if s.missing && count == 0 {
                let (device_id, hostname, version) = (*id, hostname.clone(), *version);
                out.hits.push(ConfigHit {
                    device_id,
                    hostname,
                    version,
                    section: None,
                    line: String::new(),
                });
                out.total += 1;
                out.devices += 1;
            } else if !s.missing && count > 0 {
                out.hits.extend(hits);
                out.total += count;
                out.devices += 1;
            }
        }
        out.hits.sort_by(|a, b| a.hostname.cmp(&b.hostname));
        out.hits.truncate(SHOWN);
        Ok(out)
    }
}
