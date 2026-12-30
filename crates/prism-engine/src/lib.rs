//! PRISM engine: storage, secrets, collection, change execution and automation.
#![forbid(unsafe_code)]

pub mod access;
pub mod audit;
pub mod backup;
mod brake;
pub mod catalyst;
pub mod change;
pub mod collect;
pub mod configs;
pub mod details;
pub mod error;
pub mod estate;
pub mod execute;
pub mod export;
pub mod import;
pub mod inventory;
pub mod jobs;
pub mod lab;
pub mod library;
pub mod policies;
pub mod rpc;
pub mod schedule;
pub mod settings;
pub mod ssh;
pub mod store;
pub mod terminal;
pub mod tls;
pub mod vault;
pub mod workspace;

use prism_core::policy;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::{Duration, Instant};
use tokio::sync::{OwnedMutexGuard, broadcast};
use tokio_util::sync::CancellationToken;
use ts_rs::TS;

use audit::Audit;
use error::{Code, Error, Result};
use estate::{Estate, Exception};
use jobs::{Job, Jobs};
use settings::Settings;
use ssh::HostKeys;
use store::Store;
use terminal::Terminals;
use vault::{KeyStore, Vault};

/// Something changed that an open window may want to show.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(tag = "type", rename_all = "kebab-case", rename_all_fields = "camelCase")]
#[ts(rename = "EngineEvent")]
pub enum Event {
    Estate {
        revision: u64,
        device_id: Option<i64>,
    },
    Job {
        job: Job,
    },
    Plan {
        id: i64,
    },
    Terminal {
        id: u32,
        /// How many bytes this terminal had shown before these.
        at: u64,
        data: String,
    },
    TerminalClosed {
        id: u32,
        reason: Option<String>,
    },
    Lock {
        locked: bool,
    },
    /// A list was edited: `sources`, `credentials`, `schedules` and so on.
    Changed {
        what: String,
    },
}

#[derive(Clone)]
pub struct Options {
    pub dir: PathBuf,
    pub keys: KeyStore,
    /// Whoever opened the folder deletes it at the end.
    pub throwaway: bool,
}

impl Options {
    pub fn at(dir: impl Into<PathBuf>, keys: KeyStore) -> Self {
        Self { dir: dir.into(), keys, throwaway: false }
    }

    /// The data of the person who is signed in to this computer.
    pub fn usual() -> Result<Self> {
        Ok(Self::at(data_dir()?, KeyStore::Os))
    }

    /// Keep nothing: a new folder among the temporary files, and a key in memory.
    pub fn throwaway() -> Self {
        let temp = std::env::temp_dir();
        forget_left_behind(&temp);
        let dir = temp.join(format!("prism-{}", uuid::Uuid::new_v4().simple()));
        Self { throwaway: true, ..Self::at(dir, KeyStore::memory()) }
    }
}

/// Sessions that crashed or were killed could not delete their folder. Their key is gone, so
/// nobody can use it any more.
fn forget_left_behind(temp: &Path) {
    let Ok(folders) = std::fs::read_dir(temp) else { return };
    for dir in folders.flatten().map(|f| f.path()) {
        let name = dir.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        let id = name.strip_prefix("prism-").unwrap_or_default();
        if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        let lock = dir.join("prism.lock");
        let age = lock.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
        // A session that is just starting has made its file but may not hold it yet.
        if age.is_none_or(|a| a < Duration::from_secs(60)) {
            continue;
        }
        // Whoever holds the file is still at work.
        if File::options().read(true).write(true).open(&lock).is_ok_and(|f| f.try_lock().is_ok()) {
            throw_away(&dir, Duration::ZERO);
        }
    }
}

/// Delete the folder of a throwaway session. Says whether nothing is left of it.
///
/// The browser inside a window lets go of its files only some time after the window has closed.
/// So the lock goes last: by it, a later session recognizes what it may delete.
pub fn throw_away(dir: &Path, patience: Duration) -> bool {
    let start = Instant::now();
    loop {
        let mut empty = true;
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if entry.file_name() == "prism.lock" {
                continue;
            }
            let gone = if entry.file_type().is_ok_and(|t| t.is_dir()) {
                std::fs::remove_dir_all(entry.path())
            } else {
                std::fs::remove_file(entry.path())
            };
            empty &= gone.is_ok();
        }
        // Somebody else may have done it meanwhile.
        if empty && (std::fs::remove_dir_all(dir).is_ok() || !dir.exists()) {
            return true;
        }
        if start.elapsed() >= patience {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Work through many items on several processors, keeping their order.
pub(crate) fn in_parallel<T: Sync, R: Send>(
    items: &[T],
    work: impl Fn(&T) -> Result<R> + Sync,
) -> Result<Vec<R>> {
    let workers = std::thread::available_parallelism().map_or(4, usize::from).clamp(1, 8);
    let work = &work;
    std::thread::scope(|scope| {
        let parts: Vec<_> = items
            .chunks(items.len().div_ceil(workers).max(1))
            .map(|part| scope.spawn(move || part.iter().map(work).collect::<Result<Vec<R>>>()))
            .collect();
        let mut out = Vec::with_capacity(items.len());
        for part in parts {
            out.extend(part.join().map_err(|_| Error::internal("a worker thread crashed"))??);
        }
        Ok(out)
    })
}

/// Where PRISM keeps its data: `PRISM_DATA_DIR`, or the usual place for local data.
pub fn data_dir() -> Result<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(dir) = var("PRISM_DATA_DIR") {
        return Ok(dir);
    }
    let base = if cfg!(windows) {
        var("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|h| h.join("Library/Application Support"))
    } else {
        var("XDG_DATA_HOME").or_else(|| var("HOME").map(|h| h.join(".local/share")))
    };
    // The first PRISM used `com.prism.app`. This one never opens or changes its files.
    base.map(|b| b.join("com.prism.desktop").join("data"))
        .ok_or_else(|| Error::internal("no folder for application data"))
}

pub struct Engine {
    pub dir: PathBuf,
    pub store: Arc<Store>,
    pub vault: Arc<Vault>,
    pub audit: Audit,
    pub host_keys: Arc<HostKeys>,
    /// The person using PRISM.
    pub actor: String,
    pub(crate) stop: CancellationToken,
    pub(crate) jobs: Jobs,
    pub(crate) terminals: Terminals,
    pub(crate) lab: tokio::sync::Mutex<Option<prism_lab::Lab>>,
    /// Where the simulated switches listen while they run. Nothing else counts as simulated.
    pub(crate) lab_hosts: RwLock<HashSet<String>>,
    events: broadcast::Sender<Event>,
    settings: RwLock<Arc<Settings>>,
    policy: RwLock<Arc<policy::Engine>>,
    exceptions: RwLock<Arc<Vec<Exception>>>,
    estate: RwLock<Estate>,
    busy: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Credentials that switches rejected too often.
    stopped: brake::Stopped,
    /// Held as long as this PRISM uses its folder.
    folder: Mutex<Option<File>>,
}

/// Two programs on the same data would run schedules twice, and each would take the changes
/// of the other for interrupted ones.
fn claim(dir: &Path) -> Result<File> {
    // Windows only locks files that were opened for reading or writing, not for appending.
    let file = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join("prism.lock"))?;
    match file.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            return Err(Error::new(Code::Busy, "PRISM is already running with this data.")
                .hint("Close it there first. That can also be \"prism serve\" in a terminal."));
        }
        // Some network drives know no locks. That is no reason to stay closed.
        Err(TryLockError::Error(e)) => {
            tracing::warn!(error = %e, "the data folder cannot be locked")
        }
    }
    Ok(file)
}

/// The person using PRISM, from the operating system.
fn actor() -> String {
    whoami::username().unwrap_or_else(|_| "unknown".into())
}

fn read<T>(l: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    l.read().unwrap_or_else(PoisonError::into_inner)
}

impl Engine {
    pub fn open(options: Options) -> Result<Arc<Self>> {
        std::fs::create_dir_all(&options.dir)?;
        let folder = claim(&options.dir)?;
        backup::forget_left_behind(&options.dir);
        let store = Arc::new(Store::open(&options.dir.join("prism.db"))?);
        let vault = Arc::new(Vault::open(store.clone(), options.keys)?);
        let settings = Settings::load(&store)?;
        let engine = Arc::new(Self {
            dir: options.dir,
            audit: Audit::new(store.clone(), vault.clone()),
            host_keys: Arc::new(HostKeys::new(store.clone())),
            actor: actor(),
            stop: CancellationToken::new(),
            jobs: Jobs::default(),
            terminals: Terminals::default(),
            lab: tokio::sync::Mutex::new(None),
            lab_hosts: RwLock::new(HashSet::new()),
            events: broadcast::channel(4096).0,
            settings: RwLock::new(Arc::new(settings)),
            policy: RwLock::new(Arc::new(
                policy::Engine::compile(Vec::new()).map_err(|e| Error::internal(e.join("; ")))?,
            )),
            exceptions: RwLock::new(Arc::new(Vec::new())),
            estate: RwLock::new(Estate::default()),
            busy: Mutex::new(HashMap::new()),
            stopped: brake::Stopped::default(),
            folder: Mutex::new(Some(folder)),
            store,
            vault,
        });
        engine.seed_snippets()?;
        engine.load_policy()?;
        engine.close_stale_jobs()?;
        engine.close_stale_plans()?;
        if engine.vault.is_ready() {
            engine.reanalyze()?;
        } else {
            // Nothing can be decrypted yet. Unlocking does the rest.
            engine.reload_devices()?;
        }
        Ok(engine)
    }

    /// Stop everything and let it end tidily. A switch that a change has started is always
    /// finished, however long that takes. Everything else gets as long as `patience`.
    pub async fn close(&self, patience: Duration) {
        self.stop.cancel();
        let until = Instant::now() + patience;
        while self.running_change().is_some() || (self.is_active() && Instant::now() < until) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        // The next PRISM may use the folder now, even if something here still holds on.
        self.folder.lock().unwrap_or_else(PoisonError::into_inner).take();
    }

    /// Whether anything runs that would be cut off.
    fn is_active(&self) -> bool {
        self.has_jobs() || self.terminals().iter().any(|t| !t.closed)
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    pub(crate) fn emit(&self, event: Event) {
        // Nobody listening is fine: the command line has no window.
        let _ = self.events.send(event);
    }

    pub(crate) fn changed(&self, what: &str) {
        self.emit(Event::Changed { what: what.into() });
    }

    pub fn settings(&self) -> Arc<Settings> {
        read(&self.settings).clone()
    }

    pub fn policy(&self) -> Arc<policy::Engine> {
        read(&self.policy).clone()
    }

    pub fn exceptions(&self) -> Arc<Vec<Exception>> {
        read(&self.exceptions).clone()
    }

    pub(crate) fn set_policy(&self, policy: policy::Engine) {
        *self.policy.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(policy);
    }

    pub(crate) fn set_exceptions(&self, list: Vec<Exception>) {
        *self.exceptions.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(list);
    }

    /// Check and store settings, and analyze again if they affect the analysis.
    pub fn save_settings(&self, settings: Settings) -> Result<()> {
        settings.save(&self.store)?;
        let old = self.settings();
        *self.settings.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(settings.clone());
        if *old != settings {
            self.audit.append(&self.actor, "settings.save", "Settings", &serde_json::json!({
                "before": serde_json::to_value(&*old)?, "after": serde_json::to_value(&settings)?,
            }))?;
            self.changed("settings");
        }
        if old.guard != settings.guard || old.parameters != settings.parameters {
            self.reanalyze()?;
        }
        Ok(())
    }

    pub fn estate(&self) -> RwLockReadGuard<'_, Estate> {
        read(&self.estate)
    }

    pub(crate) fn estate_mut(&self) -> RwLockWriteGuard<'_, Estate> {
        self.estate.write().unwrap_or_else(PoisonError::into_inner)
    }

    /// Only one thing talks to a switch at a time, so a change is never read half-done.
    /// Goes by where the switch is, because two records can lead to the same one.
    pub(crate) async fn lock_switch(&self, device: &estate::Device) -> OwnedMutexGuard<()> {
        let at = device.endpoint().to_string();
        let lock =
            self.busy.lock().unwrap_or_else(PoisonError::into_inner).entry(at).or_default().clone();
        lock.lock_owned().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_abandoned_throwaway_folders_are_deleted() {
        let temp = tempfile::tempdir().unwrap();
        let long_ago = std::time::SystemTime::now() - Duration::from_secs(3600);
        let make = |name: &str, old: bool| {
            let dir = temp.path().join(name);
            std::fs::create_dir(&dir).unwrap();
            let file = claim(&dir).unwrap();
            if old {
                file.set_modified(long_ago).unwrap();
            }
            (dir, file)
        };
        let id = |c: &str| format!("prism-{}", c.repeat(32));
        let (abandoned, file) = make(&id("a"), true);
        drop(file);
        let (in_use, _held) = make(&id("b"), true);
        let (just_made, file) = make(&id("c"), false);
        drop(file);
        let (other, file) = make("prism-notes", true);
        drop(file);
        let without = temp.path().join(id("d"));
        std::fs::create_dir(&without).unwrap();

        forget_left_behind(temp.path());
        assert!(!abandoned.exists());
        for kept in [in_use, just_made, other, without] {
            assert!(kept.exists(), "{}", kept.display());
        }
    }

    /// Other systems delete files that are open.
    #[cfg(windows)]
    #[test]
    fn what_could_not_be_thrown_away_is_deleted_later() {
        use std::os::windows::fs::OpenOptionsExt;
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join(format!("prism-{}", "e".repeat(32)));
        std::fs::create_dir_all(dir.join("web")).unwrap();
        std::fs::write(dir.join("prism.db"), "data").unwrap();
        let lock = claim(&dir).unwrap();
        let page = dir.join("web").join("page");
        let browser =
            File::options().write(true).create(true).truncate(true).share_mode(0).open(&page);
        let browser = browser.unwrap();
        lock.set_modified(std::time::SystemTime::now() - Duration::from_secs(3600)).unwrap();
        drop(lock);

        assert!(!throw_away(&dir, Duration::from_millis(150)));
        assert!(!dir.join("prism.db").exists(), "what can go is gone");
        assert!(dir.join("prism.lock").exists(), "a later session has to recognize the rest");
        drop(browser);
        forget_left_behind(temp.path());
        assert!(!dir.exists());
        assert!(throw_away(&dir, Duration::ZERO), "nothing is left of what is not there");
    }
}
