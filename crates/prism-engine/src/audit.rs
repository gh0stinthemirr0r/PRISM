//! A tamper-evident record of who did what.
//!
//! Every entry carries the hash of the one before it and an Ed25519 signature made
//! with a key derived from the vault. Changing, removing or reordering an entry
//! breaks the chain; cutting entries off the end is caught by a sealed marker of the
//! newest entry. Someone who controls the vault itself could still rewrite history.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use prism_core::time::Moment;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::sync::Arc;
use ts_rs::TS;

use crate::error::{Error, Result};
use crate::store::{Store, set_meta};
use crate::vault::Vault;

const HEAD: &str = "audit-head";
/// The action written when a new key replaces a lost one.
pub const RESET: &str = "vault.reset";

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub seq: i64,
    pub at: Moment,
    pub actor: String,
    pub action: String,
    pub subject: String,
    pub detail: Value,
    pub prev: String,
    pub hash: String,
    pub signature: Option<String>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Verification {
    pub entries: i64,
    pub intact: bool,
    /// The first entry that does not check out, and why.
    pub broken_at: Option<i64>,
    pub reason: Option<String>,
    /// Written while the vault was locked, or signed with a key that is gone. Still
    /// covered by the hash chain, and so by every signature after them.
    pub unsigned: i64,
    pub public_key: String,
}

pub struct Audit {
    store: Arc<Store>,
    vault: Arc<Vault>,
}

/// Length-prefixed, so fields cannot be shifted into each other.
fn digest(
    seq: i64,
    at: &str,
    actor: &str,
    action: &str,
    subject: &str,
    detail: &str,
    prev: &str,
) -> String {
    let mut h = Sha256::new();
    h.update(b"prism/audit/v1");
    h.update(seq.to_be_bytes());
    for part in [at, actor, action, subject, detail, prev] {
        h.update((part.len() as u64).to_be_bytes());
        h.update(part.as_bytes());
    }
    hex::encode(h.finalize())
}

/// Check one signature made with [`Audit::sign`].
pub fn verify_signature(public_key: &str, message: &[u8], signature: &str) -> bool {
    let decode = || {
        let key: [u8; 32] = B64.decode(public_key).ok()?.try_into().ok()?;
        let sig: [u8; 64] = B64.decode(signature).ok()?.try_into().ok()?;
        Some((VerifyingKey::from_bytes(&key).ok()?, Signature::from_bytes(&sig)))
    };
    decode().is_some_and(|(key, sig)| key.verify_strict(message, &sig).is_ok())
}

/// What is wrong with an entry taken out of its log, if anything.
pub fn check_entry(e: &Entry, public_key: &str) -> Option<&'static str> {
    let at = e.at.to_string();
    if digest(e.seq, &at, &e.actor, &e.action, &e.subject, &e.detail.to_string(), &e.prev) != e.hash
    {
        return Some("its contents do not match its hash");
    }
    match &e.signature {
        Some(s) if verify_signature(public_key, e.hash.as_bytes(), s) => None,
        Some(_) => Some("its signature is not valid"),
        None => Some("it was not signed"),
    }
}

impl Audit {
    pub fn new(store: Arc<Store>, vault: Arc<Vault>) -> Self {
        Self { store, vault }
    }

    fn key(&self) -> Result<SigningKey> {
        Ok(SigningKey::from_bytes(&*self.vault.derive("audit-signing")?))
    }

    pub fn public_key(&self) -> Result<String> {
        Ok(B64.encode(self.key()?.verifying_key().to_bytes()))
    }

    pub fn sign(&self, message: &[u8]) -> Result<String> {
        Ok(B64.encode(self.key()?.sign(message).to_bytes()))
    }

    pub fn append(&self, actor: &str, action: &str, subject: &str, detail: &Value) -> Result<i64> {
        self.store.tx(|t| self.append_in(t, actor, action, subject, detail))
    }

    /// As [`Self::append`], inside a transaction the caller already has.
    pub fn append_in(
        &self,
        c: &Connection,
        actor: &str,
        action: &str,
        subject: &str,
        detail: &Value,
    ) -> Result<i64> {
        let last: Option<(i64, String)> = c
            .prepare_cached("SELECT seq, hash FROM audit ORDER BY seq DESC LIMIT 1")?
            .query_row([], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        let (seq, prev) = last.map_or((1, "0".repeat(64)), |(s, h)| (s + 1, h));
        let at = Moment::now().to_string();
        let detail = detail.to_string();
        let hash = digest(seq, &at, actor, action, subject, &detail, &prev);
        let signature =
            if self.vault.is_ready() { Some(self.sign(hash.as_bytes())?) } else { None };
        c.prepare_cached("INSERT INTO audit VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)")?
            .execute(params![seq, at, actor, action, subject, detail, prev, hash, signature])?;
        if self.vault.is_ready() {
            let head = B64.encode(self.vault.seal(HEAD, format!("{seq}:{hash}").as_bytes())?);
            set_meta(c, HEAD, &head)?;
        }
        Ok(seq)
    }

    /// Newest first. `before` pages backwards.
    pub fn list(&self, text: &str, before: Option<i64>, limit: u32) -> Result<Vec<Entry>> {
        let like = format!("%{}%", text.replace(['%', '_'], ""));
        self.store.with(|c| {
            let mut q = c.prepare_cached(
                "SELECT * FROM audit WHERE seq < ?1 AND (?2 = '%%' OR actor LIKE ?2 OR action LIKE ?2 OR subject LIKE ?2 OR detail LIKE ?2)
                 ORDER BY seq DESC LIMIT ?3",
            )?;
            let rows = q.query_map(params![before.unwrap_or(i64::MAX), like, limit.min(5000)], |r| {
                Ok(Entry {
                    seq: r.get(0)?,
                    at: r.get(1)?,
                    actor: r.get(2)?,
                    action: r.get(3)?,
                    subject: r.get(4)?,
                    detail: serde_json::from_str(&r.get::<_, String>(5)?).unwrap_or(Value::Null),
                    prev: r.get(6)?,
                    hash: r.get(7)?,
                    signature: r.get(8)?,
                })
            })?;
            rows.collect::<Result<_, _>>().map_err(Error::from)
        })
    }

    /// Every entry that matches, however many there are, newest first.
    pub fn all(&self, text: &str) -> Result<Vec<Entry>> {
        let mut out: Vec<Entry> = Vec::new();
        loop {
            let page = self.list(text, out.last().map(|e| e.seq), 5000)?;
            if page.is_empty() {
                return Ok(out);
            }
            out.extend(page);
        }
    }

    /// Recompute the whole chain.
    pub fn verify(&self) -> Result<Verification> {
        let public_key = self.public_key()?;
        let head = self.store.meta(HEAD)?;
        self.store.with(|c| {
            let mut out = Verification {
                entries: 0,
                intact: true,
                broken_at: None,
                reason: None,
                unsigned: 0,
                public_key: public_key.clone(),
            };
            // A new key cannot check what an older one signed.
            let reset: i64 = c.query_row(
                "SELECT COALESCE(MAX(seq), 0) FROM audit WHERE action = ?1",
                [RESET],
                |r| r.get(0),
            )?;
            let mut prev = "0".repeat(64);
            let mut expected = 1;
            let mut q = c.prepare("SELECT * FROM audit ORDER BY seq")?;
            let mut rows = q.query([])?;
            while let Some(r) = rows.next()? {
                let (seq, at, actor, action, subject, detail): (
                    i64,
                    String,
                    String,
                    String,
                    String,
                    String,
                ) = (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?);
                let (stored_prev, hash, signature): (String, String, Option<String>) =
                    (r.get(6)?, r.get(7)?, r.get(8)?);
                out.entries += 1;
                let problem = if seq != expected {
                    Some("An entry before this one is missing.")
                } else if stored_prev != prev {
                    Some("It does not follow from the entry before it.")
                } else if digest(seq, &at, &actor, &action, &subject, &detail, &prev) != hash {
                    Some("Its contents were changed after it was written.")
                } else if seq == reset && signature.is_none() {
                    Some("A new key was put in place without a signature.")
                } else if seq >= reset
                    && signature
                        .as_ref()
                        .is_some_and(|s| !verify_signature(&public_key, hash.as_bytes(), s))
                {
                    Some("Its signature is not valid.")
                } else {
                    None
                };
                if let Some(problem) = problem {
                    return Ok(Verification {
                        intact: false,
                        broken_at: Some(seq),
                        reason: Some(problem.into()),
                        ..out
                    });
                }
                out.unsigned += i64::from(signature.is_none() || seq < reset);
                prev = hash;
                expected = seq + 1;
            }
            // Entries written while locked can follow the sealed marker, never precede it.
            if let Some(head) = &head {
                let sealed = B64.decode(head).map_err(Error::internal)?;
                let plain = self.vault.open_sealed(HEAD, &sealed)?;
                let newest: i64 = String::from_utf8_lossy(&plain)
                    .split(':')
                    .next()
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0);
                if newest >= expected {
                    out.intact = false;
                    out.broken_at = Some(expected);
                    out.reason = Some(format!("The newest entries, up to {newest}, were removed."));
                }
            }
            Ok(out)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::KeyStore;
    use serde_json::json;

    fn audit() -> Audit {
        let store = Arc::new(Store::memory().unwrap());
        let vault = Arc::new(Vault::open(store.clone(), KeyStore::memory()).unwrap());
        let audit = Audit::new(store, vault);
        for i in 0..5 {
            audit.append("ana", "device.collect", &format!("SW{i}"), &json!({ "n": i })).unwrap();
        }
        audit
    }
    fn sabotage(a: &Audit, sql: &str) {
        a.store
            .with(|c| {
                c.execute_batch("DROP TRIGGER audit_no_update; DROP TRIGGER audit_no_delete;")?;
                Ok(c.execute_batch(sql)?)
            })
            .unwrap();
    }

    #[test]
    fn an_honest_log_verifies_and_cannot_be_edited_by_accident() {
        let a = audit();
        let v = a.verify().unwrap();
        assert!(v.intact && v.entries == 5 && v.unsigned == 0);
        assert!(a.store.with(|c| Ok(c.execute("DELETE FROM audit", [])?)).is_err());
        assert_eq!(a.list("SW3", None, 10).unwrap().len(), 1);
        assert_eq!(
            a.list("", Some(3), 10).unwrap().iter().map(|e| e.seq).collect::<Vec<_>>(),
            [2, 1]
        );
    }

    #[test]
    fn every_kind_of_tampering_is_noticed() {
        let changed = "Its contents were changed after it was written.";
        let broken = "It does not follow from the entry before it.";
        for (sql, at, why) in [
            ("UPDATE audit SET actor = 'bob' WHERE seq = 3", 3, changed),
            ("UPDATE audit SET detail = '{}' WHERE seq = 2", 2, changed),
            ("UPDATE audit SET prev = hash WHERE seq = 4", 4, broken),
            ("DELETE FROM audit WHERE seq = 2", 3, "An entry before this one is missing."),
            // Closing the gap does not help.
            (
                "DELETE FROM audit WHERE seq = 2; UPDATE audit SET seq = seq - 1 WHERE seq > 2",
                2,
                broken,
            ),
            ("DELETE FROM audit WHERE seq > 3", 4, "The newest entries, up to 5, were removed."),
        ] {
            let a = audit();
            sabotage(&a, sql);
            let v = a.verify().unwrap();
            assert!(!v.intact, "{sql}");
            assert_eq!((v.broken_at, v.reason.as_deref()), (Some(at), Some(why)), "{sql}");
        }
    }

    #[test]
    fn a_forged_entry_with_a_correct_hash_still_fails_its_signature() {
        let a = audit();
        let prev = a.list("", Some(5), 1).unwrap()[0].hash.clone();
        let e = a.list("", None, 1).unwrap().remove(0);
        let at = e.at.to_string();
        let hash = digest(5, &at, "mallory", &e.action, &e.subject, &e.detail.to_string(), &prev);
        sabotage(&a, &format!("UPDATE audit SET actor = 'mallory', hash = '{hash}' WHERE seq = 5"));
        assert_eq!(a.verify().unwrap().reason.as_deref(), Some("Its signature is not valid."));
    }
}
