//! Secrets at rest.
//!
//! Everything sensitive is sealed with a random root key (AES-256-GCM). The root key
//! is itself wrapped by a device key kept in the operating system's credential store,
//! mixed with an Argon2id-derived key when a passphrase is set. Losing either the
//! device key or the passphrase makes the data unreadable, by design.

use aes_gcm::aead::{Aead, Generate, Key, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use argon2::{Algorithm, Argon2, Params, Version};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

use crate::error::{Code, Error, Result};
use crate::store::Store;

pub type Secret = Zeroizing<String>;
pub(crate) type RawKey = Zeroizing<[u8; 32]>;

const META: &str = "vault";
const FORMAT: u8 = 1;
/// Shortest passphrase accepted for the vault and for approver keys.
pub const MIN_PASSPHRASE: usize = 10;

/// Where device keys live. Every vault has an entry of its own, so opening another data
/// folder can never replace the key of the first.
#[derive(Clone)]
pub enum KeyStore {
    /// Windows Credential Manager, macOS Keychain or the Secret Service.
    Os,
    /// Gone when the process ends. For tests and throwaway sessions.
    Memory(Arc<Mutex<BTreeMap<String, Vec<u8>>>>),
}

impl KeyStore {
    pub fn memory() -> Self {
        Self::Memory(Arc::default())
    }

    fn entry(vault: &str) -> Result<keyring::Entry> {
        keyring::Entry::new("PRISM", &format!("vault-{vault}")).map_err(Self::unavailable)
    }

    fn unavailable(e: keyring::Error) -> Error {
        Error::new(Code::Internal, "The operating system's credential store is not available.")
            .hint("PRISM keeps its encryption key there. Sign in to a normal desktop session and try again.")
            .detail(e)
    }

    fn load(&self, vault: &str) -> Result<Option<RawKey>> {
        let raw = match self {
            Self::Os => match Self::entry(vault)?.get_secret() {
                Ok(v) => Some(Zeroizing::new(v)),
                Err(keyring::Error::NoEntry) => None,
                Err(e) => return Err(Self::unavailable(e)),
            },
            Self::Memory(keys) => keys
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(vault)
                .cloned()
                .map(Zeroizing::new),
        };
        raw.map(|v| key_from(&v)).transpose()
    }

    fn save(&self, vault: &str, key: &RawKey) -> Result<()> {
        match self {
            Self::Os => Self::entry(vault)?.set_secret(key.as_slice()).map_err(Self::unavailable),
            Self::Memory(keys) => {
                keys.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .insert(vault.into(), key.to_vec());
                Ok(())
            }
        }
    }

    fn forget(&self, vault: &str) -> Result<()> {
        match self {
            Self::Os => match Self::entry(vault)?.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(e) => Err(Self::unavailable(e)),
            },
            Self::Memory(keys) => {
                keys.lock().unwrap_or_else(PoisonError::into_inner).remove(vault);
                Ok(())
            }
        }
    }
}

/// How the root key is wrapped, as stored in the database.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Wrapped {
    /// Names the device key that belongs to this vault.
    id: String,
    /// Present when a passphrase is needed.
    kdf: Option<Kdf>,
    key: String,
}

/// Argon2id cost and salt, stored next to whatever they protect.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Kdf {
    m: u32,
    t: u32,
    p: u32,
    salt: String,
}

impl Kdf {
    pub fn fresh() -> Self {
        let mut salt = [0u8; 16];
        rand::fill(&mut salt);
        // RFC 9106, second recommended option.
        Self { m: 64 * 1024, t: 3, p: 1, salt: B64.encode(salt) }
    }

    pub fn derive(&self, passphrase: &str) -> Result<RawKey> {
        // These can come from a file that somebody sent.
        if self.m > 1024 * 1024 || self.t > 16 || self.p > 16 {
            return Err(Error::invalid("This file asks for an unreasonable amount of work."));
        }
        let salt = B64.decode(&self.salt).map_err(Error::internal)?;
        let params = Params::new(self.m, self.t, self.p, Some(32)).map_err(Error::internal)?;
        let mut out = Zeroizing::new([0u8; 32]);
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password_into(passphrase.as_bytes(), &salt, out.as_mut())
            .map_err(Error::internal)?;
        Ok(out)
    }
}

fn key_from(bytes: &[u8]) -> Result<RawKey> {
    let raw: [u8; 32] =
        bytes.try_into().map_err(|_| Error::internal("stored key has the wrong length"))?;
    Ok(Zeroizing::new(raw))
}

fn fresh_key() -> RawKey {
    let mut key = Zeroizing::new([0u8; 32]);
    rand::fill(key.as_mut_slice());
    key
}

/// `format ‖ nonce ‖ ciphertext`, bound to `context` so blobs cannot be swapped around.
pub fn seal_with(key: &[u8; 32], context: &str, plain: &[u8]) -> Result<Vec<u8>> {
    let cipher = Aes256Gcm::new(&Key::<Aes256Gcm>::from(*key));
    let nonce = Nonce::generate();
    let body = cipher
        .encrypt(&nonce, Payload { msg: plain, aad: context.as_bytes() })
        .map_err(|_| Error::internal("encryption failed"))?;
    Ok([&[FORMAT], nonce.as_slice(), &body].concat())
}

pub fn open_with(key: &[u8; 32], context: &str, sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    let unreadable =
        || Error::new(Code::Internal, "Stored data could not be decrypted.").detail(context);
    let (format, rest) = sealed.split_first().ok_or_else(unreadable)?;
    if *format != FORMAT || rest.len() < 12 {
        return Err(unreadable());
    }
    let (nonce, body) = rest.split_at(12);
    let nonce: [u8; 12] = nonce.try_into().map_err(|_| unreadable())?;
    Aes256Gcm::new(&Key::<Aes256Gcm>::from(*key))
        .decrypt(&Nonce::from(nonce), Payload { msg: body, aad: context.as_bytes() })
        .map(Zeroizing::new)
        .map_err(|_| unreadable())
}

#[derive(Default)]
struct State {
    root: Option<RawKey>,
    /// The person has to enter the passphrase before PRISM answers anything.
    locked: bool,
    failures: u32,
    retry_at: Option<Instant>,
}

pub struct Vault {
    store: Arc<Store>,
    keys: KeyStore,
    state: Mutex<State>,
    epoch: AtomicU64,
}

impl Wrapped {
    fn new(id: String, device: &RawKey, root: &RawKey, passphrase: Option<&str>) -> Result<Self> {
        let kdf = passphrase.map(|_| Kdf::fresh());
        let pass = match (&kdf, passphrase) {
            (Some(k), Some(p)) => Some(k.derive(p)?),
            _ => None,
        };
        let sealed = seal_with(&wrap_key(device, pass.as_ref()), "root", root.as_slice())?;
        Ok(Self { id, kdf, key: B64.encode(sealed) })
    }
}

fn wrap_key(device: &RawKey, passphrase: Option<&RawKey>) -> RawKey {
    let mut h = Sha256::new();
    h.update(b"prism/root-wrap/v1");
    h.update(device.as_slice());
    h.update(passphrase.map_or(&[][..], |p| p.as_slice()));
    Zeroizing::new(h.finalize().into())
}

impl Vault {
    pub fn open(store: Arc<Store>, keys: KeyStore) -> Result<Self> {
        let vault =
            Self { store, keys, state: Mutex::new(State::default()), epoch: AtomicU64::new(0) };
        let Some(wrapped) = vault.wrapped()? else {
            vault.create()?;
            return Ok(vault);
        };
        if wrapped.kdf.is_some() {
            vault.state().locked = true;
        } else if let Some(device) = vault.keys.load(&wrapped.id)? {
            let root = vault.unwrap(&wrapped, &device, None)?;
            vault.state().root = Some(root);
        }
        // Otherwise the device key is gone; `is_broken` reports it and `reset` repairs it.
        Ok(vault)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wrapped(&self) -> Result<Option<Wrapped>> {
        self.store.meta(META)?.map(|v| serde_json::from_str(&v).map_err(Error::from)).transpose()
    }

    fn unwrap(&self, w: &Wrapped, device: &RawKey, pass: Option<&RawKey>) -> Result<RawKey> {
        let sealed = B64.decode(&w.key).map_err(Error::internal)?;
        key_from(&open_with(&wrap_key(device, pass), "root", &sealed)?)
    }

    /// Wrap a data key for this computer, with a device key of its own.
    pub(crate) fn adopt(
        store: &Store,
        keys: &KeyStore,
        root: &RawKey,
        passphrase: Option<&str>,
    ) -> Result<()> {
        let id = uuid::Uuid::new_v4().to_string();
        let device = fresh_key();
        let wrapped = Wrapped::new(id, &device, root, passphrase)?;
        keys.save(&wrapped.id, &device)?;
        store.set_meta(META, &serde_json::to_string(&wrapped)?)
    }

    fn create(&self) -> Result<()> {
        let root = fresh_key();
        Self::adopt(&self.store, &self.keys, &root, None)?;
        *self.state() = State { root: Some(root), ..State::default() };
        self.epoch.fetch_add(1, Ordering::AcqRel);
        Ok(())
    }

    /// Counts the keys. What began under one key has no place under the next: whoever
    /// starts over may be somebody else.
    pub fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::Acquire)
    }

    /// The device key is missing, so existing secrets can never be read again.
    pub fn is_broken(&self) -> bool {
        let s = self.state();
        s.root.is_none() && !s.locked
    }

    pub fn is_locked(&self) -> bool {
        self.state().locked
    }

    pub fn has_passphrase(&self) -> Result<bool> {
        Ok(self.wrapped()?.is_some_and(|w| w.kdf.is_some()))
    }

    /// Close the gate. The key stays in memory so scheduled work can finish.
    pub fn lock(&self) -> Result<()> {
        if !self.has_passphrase()? {
            return Err(Error::invalid("Set a passphrase first, so PRISM can be unlocked again."));
        }
        self.state().locked = true;
        Ok(())
    }

    pub fn unlock(&self, passphrase: &str) -> Result<()> {
        if let Some(wait) =
            self.state().retry_at.and_then(|t| t.checked_duration_since(Instant::now()))
        {
            return Err(Error::new(
                Code::Busy,
                format!("Too many wrong attempts. Try again in {} seconds.", wait.as_secs() + 1),
            ));
        }
        let wrapped = self.wrapped()?.ok_or_else(|| Error::internal("vault record is missing"))?;
        let kdf = wrapped.kdf.clone().ok_or_else(|| Error::invalid("No passphrase is set."))?;
        let Some(device) = self.keys.load(&wrapped.id)? else {
            self.state().locked = false;
            return Err(Error::new(Code::Internal, "The encryption key for this data is missing."));
        };
        let root = self.unwrap(&wrapped, &device, Some(&kdf.derive(passphrase)?));
        let mut s = self.state();
        match root {
            Ok(root) => {
                *s = State { root: Some(root), ..State::default() };
                Ok(())
            }
            Err(_) => {
                s.failures += 1;
                if s.failures >= 3 {
                    let wait = Duration::from_secs(1 << (s.failures - 3).min(6));
                    s.retry_at = Some(Instant::now() + wait);
                }
                Err(Error::new(Code::AuthFailed, "That passphrase is not right."))
            }
        }
    }

    /// Set, change or remove (`None`) the passphrase.
    pub fn set_passphrase(&self, current: Option<&str>, new: Option<&str>) -> Result<()> {
        let Wrapped { id, kdf, .. } =
            self.wrapped()?.ok_or_else(|| Error::internal("vault record is missing"))?;
        if kdf.is_some() {
            self.unlock(current.unwrap_or(""))?;
        }
        if new.is_some_and(|p| p.chars().count() < MIN_PASSPHRASE) {
            return Err(Error::invalid(format!("Use at least {MIN_PASSPHRASE} characters.")));
        }
        let device =
            self.keys.load(&id)?.ok_or_else(|| Error::internal("device key is missing"))?;
        let wrapped = Wrapped::new(id, &device, &self.root()?, new)?;
        self.store.set_meta(META, &serde_json::to_string(&wrapped)?)
    }

    /// The data key, to wrap it once more. With it everything can be read elsewhere, so
    /// whoever asks has to know the passphrase if there is one.
    pub(crate) fn key_for_backup(&self, passphrase: Option<&str>) -> Result<RawKey> {
        if self.has_passphrase()? {
            self.unlock(passphrase.unwrap_or(""))?;
        }
        self.root()
    }

    /// Start over with a new key. Everything sealed with the old one is deleted by the caller.
    pub fn reset(&self) -> Result<()> {
        let old = self.wrapped()?;
        self.create()?;
        old.map_or(Ok(()), |w| self.keys.forget(&w.id))
    }

    fn root(&self) -> Result<RawKey> {
        self.state().root.clone().ok_or_else(|| {
            Error::new(Code::Locked, "PRISM is locked.")
                .hint("Unlock it with your passphrase to continue.")
        })
    }

    pub fn is_ready(&self) -> bool {
        self.state().root.is_some()
    }

    pub fn seal(&self, context: &str, plain: &[u8]) -> Result<Vec<u8>> {
        seal_with(&*self.root()?, context, plain)
    }

    pub fn open_sealed(&self, context: &str, sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        open_with(&*self.root()?, context, sealed)
    }

    /// A key for one purpose, derived from the root key.
    pub fn derive(&self, purpose: &str) -> Result<RawKey> {
        let mut h = Sha256::new();
        h.update(b"prism/derive/v1");
        h.update(self.root()?.as_slice());
        h.update(purpose.as_bytes());
        Ok(Zeroizing::new(h.finalize().into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault() -> Vault {
        Vault::open(Arc::new(Store::memory().unwrap()), KeyStore::memory()).unwrap()
    }

    #[test]
    fn sealed_data_is_bound_to_its_context_and_detects_tampering() {
        let v = vault();
        let mut sealed = v.seal("credential:1", b"hunter2").unwrap();
        assert!(!sealed.windows(7).any(|w| w == b"hunter2"));
        assert_eq!(v.open_sealed("credential:1", &sealed).unwrap().as_slice(), b"hunter2");
        assert!(v.open_sealed("credential:2", &sealed).is_err(), "moved to another row");
        *sealed.last_mut().unwrap() ^= 1;
        assert!(v.open_sealed("credential:1", &sealed).is_err(), "modified");
        assert_ne!(v.seal("x", b"same").unwrap(), v.seal("x", b"same").unwrap());
    }

    #[test]
    fn passphrase_lifecycle() {
        let v = vault();
        let sealed = v.seal("c", b"secret").unwrap();
        assert!(v.lock().is_err(), "locking without a passphrase would be a trap");
        assert!(v.set_passphrase(None, Some("short")).is_err());
        v.set_passphrase(None, Some("correct horse battery")).unwrap();

        // A restart needs the passphrase, and the device key.
        let again = Vault::open(v.store.clone(), v.keys.clone()).unwrap();
        assert!(again.is_locked() && !again.is_ready());
        assert_eq!(again.open_sealed("c", &sealed).unwrap_err().code, Code::Locked);
        assert_eq!(again.unlock("wrong passphrase").unwrap_err().code, Code::AuthFailed);
        again.unlock("correct horse battery").unwrap();
        assert_eq!(again.open_sealed("c", &sealed).unwrap().as_slice(), b"secret");

        assert!(again.set_passphrase(Some("nope nope nope"), None).is_err());
        again.set_passphrase(Some("correct horse battery"), None).unwrap();
        assert!(!again.has_passphrase().unwrap());

        let stolen = Vault::open(v.store.clone(), KeyStore::memory()).unwrap();
        assert!(stolen.is_broken(), "the database alone is useless");
    }

    #[test]
    fn two_vaults_on_one_computer_never_share_or_replace_a_key() {
        let keys = KeyStore::memory();
        let (a, b) = (Arc::new(Store::memory().unwrap()), Arc::new(Store::memory().unwrap()));
        let first = Vault::open(a.clone(), keys.clone()).unwrap();
        let sealed = first.seal("c", b"first").unwrap();
        let second = Vault::open(b, keys.clone()).unwrap();
        assert!(second.open_sealed("c", &sealed).is_err());
        second.reset().unwrap();
        let again = Vault::open(a, keys).unwrap();
        assert_eq!(
            again.open_sealed("c", &sealed).unwrap().as_slice(),
            b"first",
            "the first is still readable"
        );
    }

    #[test]
    fn guessing_is_slowed_down() {
        let v = vault();
        v.set_passphrase(None, Some("correct horse battery")).unwrap();
        for _ in 0..3 {
            assert_eq!(v.unlock("guess guess guess").unwrap_err().code, Code::AuthFailed);
        }
        assert_eq!(v.unlock("correct horse battery").unwrap_err().code, Code::Busy);
    }
}
