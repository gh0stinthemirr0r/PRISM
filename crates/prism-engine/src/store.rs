//! SQLite: one file, write-ahead logging, forward-only migrations.

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use crate::error::{Error, Result};

/// Each entry upgrades the schema by one version. Never edit one that has shipped.
const MIGRATIONS: &[&str] = &[include_str!("schema/001.sql")];

pub struct Store {
    conn: Mutex<Connection>,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let (conn, version) = Self::readable(path)?;
        if version > 0 && version < MIGRATIONS.len() {
            // Keep a copy to go back to before changing anyone's data.
            let copy = path.with_extension(format!("v{version}.backup.db"));
            if !copy.exists() {
                conn.execute("VACUUM INTO ?1", [copy.to_string_lossy()])?;
            }
        }
        Self::prepare(conn)
    }

    /// Data that is a copy already, so there is something to go back to.
    pub(crate) fn copied(path: &Path) -> Result<Self> {
        Self::prepare(Self::readable(path)?.0)
    }

    /// Data that another PRISM may be using right now, so its form must not change.
    pub(crate) fn beside(path: &Path) -> Result<Self> {
        let (conn, version) = Self::readable(path)?;
        if version != MIGRATIONS.len() {
            return Err(Error::invalid("This data was written by an older version of PRISM.")
                .hint("Start this version once, so that it can bring the data up to date."));
        }
        Self::prepare(conn)
    }

    fn readable(path: &Path) -> Result<(Connection, usize)> {
        let conn = Connection::open(path)?;
        conn.busy_timeout(Duration::from_secs(5))?;
        let version = schema_version(&conn)?;
        if version > MIGRATIONS.len() {
            return Err(Error::invalid("This data was written by a newer version of PRISM.")
                .hint("Install the latest version, or choose another data folder."));
        }
        Ok((conn, version))
    }

    pub fn memory() -> Result<Self> {
        Self::prepare(Connection::open_in_memory()?)
    }

    fn prepare(mut conn: Connection) -> Result<Self> {
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA synchronous = FULL; PRAGMA foreign_keys = ON;
             PRAGMA temp_store = MEMORY; PRAGMA cache_size = -32000;",
        )?;
        conn.set_prepared_statement_cache_capacity(128);
        let version = schema_version(&conn)?;
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(version) {
            let tx = conn.transaction()?;
            tx.execute_batch(sql)?;
            tx.pragma_update(None, "user_version", i as i64 + 1)?;
            tx.commit()?;
        }
        Ok(Self { conn: Mutex::new(conn) })
    }

    pub fn with<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        f(&self.conn.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Run `f` atomically: everything it did is undone if it returns an error.
    pub fn tx<T>(&self, f: impl FnOnce(&Transaction) -> Result<T>) -> Result<T> {
        let mut conn = self.conn.lock().unwrap_or_else(PoisonError::into_inner);
        let tx = conn.transaction()?;
        let out = f(&tx)?;
        tx.commit()?;
        Ok(out)
    }

    pub fn meta(&self, key: &str) -> Result<Option<String>> {
        self.with(|c| {
            Ok(c.prepare_cached("SELECT value FROM meta WHERE key = ?1")?
                .query_row([key], |r| r.get(0))
                .optional()?)
        })
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.with(|c| set_meta(c, key, value))
    }
}

fn schema_version(c: &Connection) -> Result<usize> {
    let v: i64 = c.pragma_query_value(None, "user_version", |r| r.get(0))?;
    usize::try_from(v).map_err(Error::internal)
}

pub fn set_meta(c: &Connection, key: &str, value: &str) -> Result<()> {
    c.prepare_cached(
        "INSERT INTO meta(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = ?2",
    )?
    .execute(params![key, value])?;
    Ok(())
}

/// Compressed JSON, for snapshots and plans.
pub fn pack<T: serde::Serialize>(value: &T) -> Result<Vec<u8>> {
    let mut out = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    serde_json::to_writer(&mut out, value)?;
    Ok(out.finish()?)
}

pub fn unpack<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    Ok(serde_json::from_reader(std::io::BufReader::new(flate2::read::ZlibDecoder::new(bytes)))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrations_apply_once_and_newer_data_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("p.db");
        Store::open(&path).unwrap().set_meta("k", "v").unwrap();
        assert_eq!(Store::open(&path).unwrap().meta("k").unwrap().as_deref(), Some("v"));
        Connection::open(&path).unwrap().pragma_update(None, "user_version", 999).unwrap();
        assert!(Store::open(&path).is_err());
    }

    #[test]
    fn a_failed_transaction_leaves_nothing_behind() {
        let s = Store::memory().unwrap();
        let r: Result<()> = s.tx(|t| {
            set_meta(t, "a", "1")?;
            Err(Error::invalid("stop"))
        });
        assert!(r.is_err() && s.meta("a").unwrap().is_none());
    }
}
