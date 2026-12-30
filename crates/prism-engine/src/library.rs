//! Things people keep: command snippets and saved views.

use prism_core::cli::danger;
use prism_core::sha256_hex;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use ts_rs::TS;

use crate::Engine;
use crate::error::{Error, Result};

const SHIPPED: &str = include_str!("data/snippets.json");
/// What most people type most often. These start out as favorites.
const EVERYDAY: [&str; 10] = [
    "show interfaces status",
    "show ip interface brief",
    "show running-config",
    "show version",
    "show logging",
    "show mac address-table",
    "show cdp neighbors",
    "show vlan brief",
    "show interfaces counters errors",
    "show power inline",
];

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Snippet {
    pub id: i64,
    pub name: String,
    pub category: String,
    pub command: String,
    pub description: String,
    pub favorite: bool,
    pub builtin: bool,
    /// Why it deserves a second look, if it does.
    pub warning: Option<String>,
}

#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(optional_fields = nullable)]
pub struct SnippetInput {
    pub id: Option<i64>,
    pub name: String,
    pub category: String,
    pub command: String,
    #[serde(default)]
    pub description: String,
}

/// A search with its sorting and columns, kept under a name.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SavedView {
    #[serde(default)]
    pub id: i64,
    pub name: String,
    pub page: String,
    #[ts(type = "Record<string, unknown>")]
    pub body: serde_json::Value,
}

#[derive(Deserialize)]
struct Shipped {
    name: String,
    category: String,
    command: String,
    description: String,
}

impl Engine {
    /// Bring the built-in snippets up to date, keeping favorites.
    pub(crate) fn seed_snippets(&self) -> Result<()> {
        let version = sha256_hex(SHIPPED.as_bytes());
        let known = self.store.meta("snippets")?;
        if known.as_deref() == Some(&version) {
            return Ok(());
        }
        let shipped: Vec<Shipped> = serde_json::from_str(SHIPPED)?;
        self.store.tx(|t| {
            let mut favorites: BTreeSet<String> = t
                .prepare("SELECT command FROM snippets WHERE builtin = 1 AND favorite = 1")?
                .query_map([], |r| r.get(0))?
                .collect::<Result<_, _>>()?;
            if known.is_none() {
                favorites.extend(EVERYDAY.map(String::from));
            }
            t.execute("DELETE FROM snippets WHERE builtin = 1", [])?;
            let mut put = t.prepare(
                "INSERT INTO snippets(name, category, command, description, favorite, builtin) VALUES (?1,?2,?3,?4,?5,1)",
            )?;
            let mut seen = BTreeSet::new();
            for s in shipped.iter().filter(|s| seen.insert(&s.command)) {
                put.execute(params![s.name, s.category, s.command, s.description, favorites.contains(&s.command)])?;
            }
            crate::store::set_meta(t, "snippets", &version)
        })
    }

    pub fn snippets(&self) -> Result<Vec<Snippet>> {
        self.store.with(|c| {
            let mut q = c.prepare_cached(
                "SELECT id, name, category, command, description, favorite, builtin FROM snippets ORDER BY favorite DESC, category, name",
            )?;
            let rows = q.query_map([], |r| {
                let command: String = r.get(3)?;
                Ok(Snippet {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    category: r.get(2)?,
                    warning: command.lines().find_map(danger).map(String::from),
                    command,
                    description: r.get(4)?,
                    favorite: r.get(5)?,
                    builtin: r.get(6)?,
                })
            })?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
    }

    pub fn save_snippet(&self, s: &SnippetInput) -> Result<i64> {
        let (name, category, command) = (s.name.trim(), s.category.trim(), s.command.trim_end());
        if name.is_empty() || category.is_empty() || command.trim().is_empty() {
            return Err(Error::invalid("A snippet needs a name, a category and a command."));
        }
        if command.len() > 8000 {
            return Err(Error::invalid("This snippet is too long."));
        }
        let id = self.store.with(|c| match s.id {
            Some(id) => {
                let n = c.execute(
                    "UPDATE snippets SET name = ?2, category = ?3, command = ?4, description = ?5 WHERE id = ?1 AND builtin = 0",
                    params![id, name, category, command, s.description.trim()],
                )?;
                if n == 0 { Err(Error::invalid("Snippets that ship with PRISM cannot be changed. Make a copy.")) } else { Ok(id) }
            }
            None => {
                c.execute(
                    "INSERT INTO snippets(name, category, command, description) VALUES (?1,?2,?3,?4)",
                    params![name, category, command, s.description.trim()],
                )?;
                Ok(c.last_insert_rowid())
            }
        })?;
        self.changed("snippets");
        Ok(id)
    }

    pub fn favor_snippet(&self, id: i64, favorite: bool) -> Result<()> {
        self.store.with(|c| {
            c.execute("UPDATE snippets SET favorite = ?2 WHERE id = ?1", params![id, favorite])?;
            Ok(())
        })?;
        self.changed("snippets");
        Ok(())
    }

    pub fn remove_snippet(&self, id: i64) -> Result<()> {
        self.store.with(|c| {
            if c.execute("DELETE FROM snippets WHERE id = ?1 AND builtin = 0", [id])? == 0 {
                return Err(Error::invalid("Only your own snippets can be removed."));
            }
            Ok(())
        })?;
        self.changed("snippets");
        Ok(())
    }

    pub fn views(&self) -> Result<Vec<SavedView>> {
        self.store.with(|c| {
            let mut q =
                c.prepare_cached("SELECT id, name, page, body FROM views ORDER BY page, name")?;
            let rows = q.query_map([], |r| {
                let body: String = r.get(3)?;
                Ok(SavedView {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    page: r.get(2)?,
                    body: serde_json::from_str(&body).unwrap_or_default(),
                })
            })?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
    }

    /// Save a view. The same name on the same page is replaced.
    pub fn save_view(&self, v: &SavedView) -> Result<i64> {
        let name = v.name.trim();
        if name.is_empty() || name.chars().count() > 60 {
            return Err(Error::invalid("Give the view a name of up to 60 characters."));
        }
        let id = self.store.with(|c| {
            c.execute(
                "INSERT INTO views(name, page, body) VALUES (?1,?2,?3) ON CONFLICT(page, name) DO UPDATE SET body = ?3",
                params![name, v.page, v.body.to_string()],
            )?;
            Ok(c.query_row("SELECT id FROM views WHERE page = ?1 AND name = ?2", params![v.page, name], |r| r.get(0)).optional()?)
        })?;
        self.changed("views");
        id.ok_or_else(|| Error::missing("view"))
    }

    pub fn remove_view(&self, id: i64) -> Result<()> {
        self.store.with(|c| {
            c.execute("DELETE FROM views WHERE id = ?1", [id])?;
            Ok(())
        })?;
        self.changed("views");
        Ok(())
    }
}
