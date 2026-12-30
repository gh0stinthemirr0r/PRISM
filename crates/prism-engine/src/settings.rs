//! Preferences, checked before they are stored.

use prism_core::analysis::GuardPolicy;
use prism_core::policy::Params;
use regex::Regex;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::error::{Error, Result};
use crate::ssh::Algorithms;
use crate::store::Store;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub guard: GuardPolicy,
    /// Values that fixes need, such as `ntp_server`.
    pub parameters: Params,
    pub collection: Collection,
    pub changes: ChangeRules,
    pub algorithms: Algorithms,
    /// Finds the site in a hostname when the source does not know it.
    pub site_pattern: SitePattern,
    pub terminal: Terminal,
    /// Lock after this many idle minutes. 0 means never.
    pub lock_after_minutes: u32,
    pub theme: Theme,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(transparent)]
pub struct SitePattern(pub String);

impl Default for SitePattern {
    fn default() -> Self {
        Self(r"^([A-Za-z0-9]+)-".into())
    }
}

impl SitePattern {
    pub fn site(&self, hostname: &str) -> String {
        let found = Regex::new(&self.0).ok().and_then(|r| {
            let c = r.captures(hostname)?;
            Some(c.name("site").or_else(|| c.get(1))?.as_str().to_uppercase())
        });
        found.unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum Theme {
    #[default]
    Dark,
    Light,
    System,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
pub struct Collection {
    pub concurrency: u32,
    pub connect_timeout_secs: u32,
    pub command_timeout_secs: u32,
    /// Configuration versions kept per device.
    pub keep_versions: u32,
    /// Days of daily snapshots and trends kept.
    pub keep_days: u32,
}

impl Default for Collection {
    fn default() -> Self {
        Self {
            concurrency: 24,
            connect_timeout_secs: 10,
            command_timeout_secs: 60,
            keep_versions: 100,
            keep_days: 400,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
pub struct ChangeRules {
    /// Write the startup configuration once a change has been verified.
    pub save_after_verify: bool,
    /// Devices changed at the same time within a wave.
    pub concurrency: u32,
    /// The most devices one plan may touch.
    pub max_devices: u32,
    /// Time to notice trouble and cancel before the next wave starts. The lab skips it.
    pub pause_between_waves_secs: u32,
    /// How long an approval stays valid.
    pub approval_hours: u32,
    pub require_ticket: bool,
}

impl Default for ChangeRules {
    fn default() -> Self {
        Self {
            save_after_verify: true,
            concurrency: 5,
            max_devices: 200,
            pause_between_waves_secs: 30,
            approval_hours: 24,
            require_ticket: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(rename = "TerminalSettings")]
pub struct Terminal {
    pub font_size: u32,
    pub scrollback: u32,
    pub copy_on_select: bool,
    pub right_click_paste: bool,
    /// Keep an encrypted recording of every session.
    pub record: bool,
}

impl Default for Terminal {
    fn default() -> Self {
        Self {
            font_size: 14,
            scrollback: 10_000,
            copy_on_select: false,
            right_click_paste: true,
            record: false,
        }
    }
}

impl Settings {
    pub fn load(store: &Store) -> Result<Self> {
        // A setting that no longer parses should not stop PRISM from starting.
        Ok(store.meta("settings")?.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default())
    }

    pub fn save(&self, store: &Store) -> Result<()> {
        self.validate()?;
        store.set_meta("settings", &serde_json::to_string(self)?)
    }

    pub fn validate(&self) -> Result<()> {
        let range = |name: &str, v: u32, min: u32, max: u32| {
            if (min..=max).contains(&v) {
                Ok(())
            } else {
                Err(Error::invalid(format!("{name} must be between {min} and {max}.")))
            }
        };
        range("Switches read at once", self.collection.concurrency, 1, 128)?;
        range("The connection timeout", self.collection.connect_timeout_secs, 2, 120)?;
        range("The command timeout", self.collection.command_timeout_secs, 5, 600)?;
        range("Configuration versions kept", self.collection.keep_versions, 2, 10_000)?;
        range("Days of history", self.collection.keep_days, 30, 3650)?;
        range("Devices changed at once", self.changes.concurrency, 1, 50)?;
        range("Devices in one plan", self.changes.max_devices, 1, 5000)?;
        range("The pause between waves", self.changes.pause_between_waves_secs, 0, 3600)?;
        range("The approval lifetime", self.changes.approval_hours, 1, 168)?;
        range("The idle lock", self.lock_after_minutes, 0, 1440)?;
        range("The minimum idle time", self.guard.min_idle_days, 1, 3650)?;
        range("The window for recent endpoints", self.guard.mac_recency_days, 1, 365)?;
        // Without an upper limit, facts of any age could justify a change.
        range("The age of facts", self.guard.stale_after_hours, 1, 168)?;
        if let Some(v) = self.guard.protected_vlans.iter().find(|v| !(1..=4094).contains(*v)) {
            return Err(Error::invalid(format!("{v} is not a VLAN number.")));
        }
        let word = |w: &String| !w.trim().is_empty() && w.chars().count() <= 40;
        if self.guard.protected_keywords.len() > 500
            || !self.guard.protected_keywords.iter().all(word)
        {
            return Err(Error::invalid("Protected words must be 1 to 40 characters long."));
        }
        range("The terminal font size", self.terminal.font_size, 8, 32)?;
        range("Terminal scrollback", self.terminal.scrollback, 100, 200_000)?;
        Regex::new(&self.site_pattern.0).map_err(|e| {
            Error::invalid("The site pattern is not a valid regular expression.").detail(e)
        })?;
        for (name, value) in &self.parameters {
            if value.contains(['\n', '\r']) || value.chars().count() > 200 {
                return Err(Error::invalid(format!(
                    "The value for {name} must be a single short line."
                )));
            }
        }
        Ok(())
    }
}
