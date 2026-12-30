//! Everything PRISM knows in one encrypted file, to keep elsewhere or to move to another
//! computer.
//!
//! The database cannot simply be copied: its key is wrapped by one that never leaves the
//! credential store of this computer. A backup carries the key wrapped by a passphrase, and
//! encrypts the rest too, because names, addresses and the audit log are private as well.
//!
//! The file is a line of JSON, then the database in pieces. Each piece is bound to that line,
//! to its place, and to whether it is the last one. So nothing can be swapped, left out or cut
//! off without being noticed.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use prism_core::time::Moment;
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use crate::audit::Audit;
use crate::error::{Code, Error, Result};
use crate::store::Store;
use crate::vault::{Kdf, MIN_PASSPHRASE, RawKey, Vault, open_with, seal_with};
use crate::{Engine, Options, claim};

const FORMAT: &str = "prism-backup/1";
const PIECE: usize = 1 << 20;
/// A real first line has a few hundred bytes.
const MAX_HEADER: u64 = 8 * 1024;
/// When the last backup was made.
const LAST: &str = "last-backup";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Header {
    format: String,
    made_at: Moment,
    made_with: String,
    /// PRISM asked for a passphrase where this was made, so it does where it is restored.
    protected: bool,
    kdf: Kdf,
    key: String,
}

#[derive(Debug, Clone)]
pub struct Made {
    pub at: Moment,
    pub bytes: u64,
}

#[derive(Debug, Clone)]
pub struct Restored {
    pub made_at: Moment,
    /// PRISM asks for the passphrase of the backup from now on.
    pub protected: bool,
    /// Where the data that was here before is now.
    pub before: Option<PathBuf>,
}

struct Keys {
    wrap: RawKey,
    pieces: RawKey,
}

impl Keys {
    fn new(kdf: &Kdf, passphrase: &str) -> Result<Self> {
        let main = kdf.derive(passphrase)?;
        let key_for = |purpose: &str| -> RawKey {
            let mut h = Sha256::new();
            h.update(b"prism/backup/v1");
            h.update(main.as_slice());
            h.update(purpose.as_bytes());
            RawKey::new(h.finalize().into())
        };
        Ok(Self { wrap: key_for("key"), pieces: key_for("pieces") })
    }
}

fn context(header: &str, index: u64, last: bool) -> String {
    let mark = prism_core::sha256_hex(header.as_bytes());
    format!("backup:{mark}:{index}:{}", if last { "last" } else { "more" })
}

/// As much as fits into a piece, or what is left.
fn piece(from: &mut impl Read) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(PIECE);
    from.take(PIECE as u64).read_to_end(&mut out)?;
    Ok(out)
}

fn encrypt(from: &mut impl Read, to: &mut impl Write, header: &Header, keys: &Keys) -> Result<()> {
    let line = serde_json::to_string(header)?;
    writeln!(to, "{line}")?;
    let mut this = piece(from)?;
    for index in 0.. {
        let next = piece(from)?;
        let sealed = seal_with(&keys.pieces, &context(&line, index, next.is_empty()), &this)?;
        to.write_all(&(sealed.len() as u32).to_be_bytes())?;
        to.write_all(&sealed)?;
        if next.is_empty() {
            break;
        }
        this = next;
    }
    Ok(())
}

fn damaged(what: impl ToString) -> Error {
    Error::invalid("This backup is damaged or not complete, so nothing was changed.").detail(what)
}

/// Returns the first line and the key inside, after every piece has been checked.
fn decrypt(
    from: &mut impl BufRead,
    to: &mut impl Write,
    passphrase: &str,
) -> Result<(Header, RawKey)> {
    let mut line = String::new();
    let not_one = || Error::invalid("This file is not a backup of PRISM.");
    from.take(MAX_HEADER).read_line(&mut line).map_err(|_| not_one())?;
    let line = line.strip_suffix('\n').ok_or_else(not_one)?;
    let header: Header = serde_json::from_str(line).map_err(|_| not_one())?;
    if header.format != FORMAT {
        return Err(Error::invalid("This backup was made by a newer version of PRISM.")
            .hint("Install the latest version and try again.")
            .detail(&header.format));
    }
    let keys = Keys::new(&header.kdf, passphrase)?;
    let sealed = B64.decode(&header.key).map_err(damaged)?;
    let root = open_with(&keys.wrap, "backup-key", &sealed)
        .map_err(|_| Error::new(Code::AuthFailed, "That is not the passphrase of this backup."))?;
    let root = RawKey::new(root.as_slice().try_into().map_err(damaged)?);
    for index in 0.. {
        let mut length = [0u8; 4];
        from.read_exact(&mut length).map_err(damaged)?;
        let length = u32::from_be_bytes(length) as usize;
        if length > PIECE + 64 {
            return Err(damaged("a piece is too long"));
        }
        let mut sealed = vec![0; length];
        from.read_exact(&mut sealed).map_err(damaged)?;
        let last = from.fill_buf()?.is_empty();
        let plain = open_with(&keys.pieces, &context(line, index, last), &sealed)
            .map_err(|_| damaged(format!("piece {index} does not belong here")))?;
        to.write_all(&plain)?;
        if last {
            break;
        }
    }
    Ok((header, root))
}

/// A file that is gone when nobody needs it any more, however things end.
struct Temporary(PathBuf);

impl Temporary {
    /// Beside the data, because it holds the same.
    fn new(dir: &Path) -> Self {
        Self(dir.join(format!("copy-{}.tmp", uuid::Uuid::new_v4().simple())))
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        for ending in ["", "-wal", "-shm", "-journal"] {
            let mut path = self.0.clone().into_os_string();
            path.push(ending);
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Copies from a PRISM that ended in the middle of a backup.
pub(crate) fn forget_left_behind(dir: &Path) {
    let day = Duration::from_secs(24 * 3600);
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let ours = name.to_str().is_some_and(|n| n.starts_with("copy-") && n.contains(".tmp"));
        let age = entry
            .metadata()
            .and_then(|m| m.modified())
            .map(|t| SystemTime::now().duration_since(t));
        if ours && matches!(age, Ok(Ok(age)) if age > day) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// What a backup is made of. An engine has it open already; the command line opens it beside
/// a PRISM that may be running.
struct Source<'a> {
    dir: &'a Path,
    store: &'a Store,
    vault: &'a Vault,
    audit: &'a Audit,
    actor: &'a str,
}

impl Source<'_> {
    fn write(&self, to: &Path, passphrase: &str, current: Option<&str>) -> Result<Made> {
        if passphrase.chars().count() < MIN_PASSPHRASE {
            return Err(Error::invalid(format!("Use at least {MIN_PASSPHRASE} characters.")));
        }
        let protected = self.vault.has_passphrase()?;
        let root = self.vault.key_for_backup(current)?;

        // A copy of one moment, while PRISM goes on.
        let copy = Temporary::new(self.dir);
        let live = Connection::open_with_flags(
            self.dir.join("prism.db"),
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        live.busy_timeout(Duration::from_secs(30))?;
        live.execute("VACUUM INTO ?1", [copy.0.to_string_lossy()])?;
        drop(live);
        let c = Connection::open(&copy.0)?;
        // The permission to change real switches was given here, not wherever this goes.
        c.execute_batch("PRAGMA journal_mode = DELETE; PRAGMA secure_delete = ON;")?;
        c.execute("DELETE FROM meta WHERE key IN ('vault', ?1)", [crate::change::LIVE])?;
        sound(&c)?;
        drop(c);

        let kdf = Kdf::fresh();
        let keys = Keys::new(&kdf, passphrase)?;
        let header = Header {
            format: FORMAT.into(),
            made_at: Moment::now(),
            made_with: env!("CARGO_PKG_VERSION").into(),
            protected,
            kdf,
            key: B64.encode(seal_with(&keys.wrap, "backup-key", root.as_slice())?),
        };
        // Whatever goes wrong, an older backup with this name stays as it is.
        let mut part = to.as_os_str().to_owned();
        part.push(".part");
        let part = Temporary(part.into());
        let mut out = BufWriter::new(File::create(&part.0)?);
        encrypt(&mut BufReader::new(File::open(&copy.0)?), &mut out, &header, &keys)?;
        out.into_inner().map_err(|e| Error::from(e.into_error()))?.sync_all()?;
        // A backup is only one if it can be read.
        decrypt(&mut BufReader::new(File::open(&part.0)?), &mut std::io::sink(), passphrase)?;
        let bytes = std::fs::metadata(&part.0)?.len();
        std::fs::rename(&part.0, to)?;

        let name = to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.audit.append(self.actor, "backup.create", &name, &json!({ "bytes": bytes }))?;
        self.store.set_meta(LAST, &header.made_at.to_string())?;
        Ok(Made { at: header.made_at, bytes })
    }
}

fn sound(c: &Connection) -> Result<()> {
    let found: String = c.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
    if found == "ok" {
        return Ok(());
    }
    Err(Error::new(Code::Internal, "The data itself is damaged, so there is no backup of it.")
        .hint("Restore an earlier backup.")
        .detail(found))
}

impl Engine {
    /// Write everything to one file that only `passphrase` opens. Whoever asks shows with
    /// `current` that PRISM's own passphrase, if there is one, is known to them.
    pub fn back_up(&self, to: &Path, passphrase: &str, current: Option<&str>) -> Result<Made> {
        if self.vault.is_locked() {
            return Err(Error::new(Code::Locked, "PRISM is locked."));
        }
        let source = Source {
            dir: &self.dir,
            store: &self.store,
            vault: &self.vault,
            audit: &self.audit,
            actor: &self.actor,
        };
        let made =
            source.write(to, passphrase, current).inspect_err(|e| self.wrong_passphrase(e))?;
        self.changed("vault");
        Ok(made)
    }

    pub(crate) fn last_backup(&self) -> Result<Option<Moment>> {
        let text = self.store.meta(LAST)?;
        Ok(text.and_then(|t| t.parse().ok()))
    }
}

/// Back up a data folder without opening it. It does not matter whether PRISM runs there.
pub fn back_up(
    options: &Options,
    to: &Path,
    passphrase: &str,
    current: Option<&str>,
) -> Result<Made> {
    let path = options.dir.join("prism.db");
    if !path.exists() {
        return Err(Error::invalid("There is no data of PRISM in this folder.")
            .detail(options.dir.display()));
    }
    let store = Arc::new(Store::beside(&path)?);
    let vault = Arc::new(Vault::open(store.clone(), options.keys.clone())?);
    let audit = Audit::new(store.clone(), vault.clone());
    let actor = crate::actor();
    Source { dir: &options.dir, store: &store, vault: &vault, audit: &audit, actor: &actor }
        .write(to, passphrase, current)
}

/// Whether a backup is complete and this is its passphrase. Changes nothing.
pub fn check(from: &Path, passphrase: &str) -> Result<()> {
    decrypt(&mut BufReader::new(open(from)?), &mut std::io::sink(), passphrase).map(|_| ())
}

fn open(from: &Path) -> Result<File> {
    File::open(from).map_err(|e| {
        Error::invalid("The file could not be opened.").detail(format!("{}: {e}", from.display()))
    })
}

/// Put a backup where PRISM keeps its data. What is there now is moved aside, not deleted.
/// PRISM must not be running on this folder.
pub fn restore(options: &Options, from: &Path, passphrase: &str) -> Result<Restored> {
    let file = open(from)?;
    std::fs::create_dir_all(&options.dir)?;
    let _folder = claim(&options.dir)?;
    let copy = Temporary::new(&options.dir);
    let mut out = BufWriter::new(File::create(&copy.0)?);
    let (header, root) = decrypt(&mut BufReader::new(file), &mut out, passphrase)?;
    out.into_inner().map_err(|e| Error::from(e.into_error()))?.sync_all()?;
    {
        let store = Arc::new(Store::copied(&copy.0)?);
        store.with(sound)?;
        Vault::adopt(&store, &options.keys, &root, header.protected.then_some(passphrase))?;
        let vault = Arc::new(Vault::open(store.clone(), options.keys.clone())?);
        if header.protected {
            vault.unlock(passphrase)?;
        }
        let made = json!({ "madeAt": header.made_at, "madeWith": header.made_with });
        Audit::new(store, vault).append(&crate::actor(), "backup.restore", "PRISM", &made)?;
    }
    let data = options.dir.join("prism.db");
    let before = set_aside(&data)?;
    if let Err(e) = std::fs::rename(&copy.0, &data) {
        if let Some(before) = &before {
            let _ = std::fs::rename(before, &data);
        }
        return Err(e.into());
    }
    Ok(Restored { made_at: header.made_at, protected: header.protected, before })
}

/// Move the present data out of the way. It may be damaged, which can be why there is a restore.
fn set_aside(data: &Path) -> Result<Option<PathBuf>> {
    if !data.exists() {
        return Ok(None);
    }
    // A PRISM that crashed left its last changes in a second file. Opening it brings them in.
    if let Ok(c) = Connection::open(data) {
        let _ = c.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
    }
    let kept =
        data.with_file_name(format!("prism-before-{}.db", Moment::now().local("%Y%m%d-%H%M%S")));
    for ending in ["-wal", "-shm", ""] {
        let with = |path: &Path| {
            let mut path = path.as_os_str().to_owned();
            path.push(ending);
            PathBuf::from(path)
        };
        if with(data).exists() {
            std::fs::rename(with(data), with(&kept))?;
        }
    }
    Ok(Some(kept))
}
