//! Backups: complete, private, tamper-proof, and never in the way of what is there.

use crate::common::{Bench, input, park};
use prism_engine::change::PortKey;
use prism_engine::error::Code;
use prism_engine::vault::KeyStore;
use prism_engine::{Engine, Options, backup};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

const PASSPHRASE: &str = "a long walk by the sea";

/// Another computer: a folder and a credential store of its own.
struct Elsewhere {
    dir: tempfile::TempDir,
    keys: KeyStore,
}

impl Elsewhere {
    fn new() -> Self {
        Self { dir: tempfile::tempdir().expect("temporary folder"), keys: KeyStore::memory() }
    }
    fn options(&self) -> Options {
        Options::at(self.dir.path(), self.keys.clone())
    }
    fn open(&self) -> Arc<Engine> {
        Engine::open(self.options()).expect("engine")
    }
    fn files(&self) -> Vec<String> {
        names_in(self.dir.path())
    }
}

fn names_in(dir: &Path) -> Vec<String> {
    let files = std::fs::read_dir(dir).expect("folder").flatten();
    let mut names: Vec<String> =
        files.map(|f| f.file_name().into_string().expect("readable name")).collect();
    names.sort();
    names
}

fn contains(bytes: &[u8], text: &str) -> bool {
    bytes.windows(text.len()).any(|w| w == text.as_bytes())
}

fn no_copies(dir: &Path) {
    let left = names_in(dir).into_iter().find(|n| n.starts_with("copy-") || n.contains(".part"));
    assert_eq!(left, None, "was left behind");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_backup_moves_everything_to_another_computer() {
    let bench = Bench::with(&["HQ-ASW01"]).await;
    let e = &bench.engine;
    let id = bench.id("HQ-ASW01");
    let mut wanted = input("Take back a port", park());
    wanted.ports = vec![PortKey { device_id: id, port: "Gi1/0/3".into() }];
    let plan = e.create_plan(&wanted).unwrap();
    e.allow_live("Only here", 1).unwrap();

    let safe = tempfile::tempdir().unwrap();
    let file = safe.path().join("all.prism-backup");
    let made = e.back_up(&file, PASSPHRASE, None).unwrap();
    assert_eq!(made.bytes, std::fs::metadata(&file).unwrap().len());
    let status = e.app_status().await.unwrap();
    assert_eq!(status.last_backup, Some(made.at));
    no_copies(bench.dir.path());
    no_copies(safe.path());
    let bytes = std::fs::read(&file).unwrap();
    for private in ["HQ-ASW01", "SQLite format", "HQ-", "lab-only", "vault.", "device.collect"] {
        assert!(!contains(&bytes, private), "{private} can be read in the backup");
    }

    let there = Elsewhere::new();
    let done = backup::restore(&there.options(), &file, PASSPHRASE).unwrap();
    assert!(!done.protected && done.before.is_none());
    let new = there.open();
    let (old_view, new_view) = (
        e.estate().get(id).unwrap().view.clone().unwrap(),
        new.estate().get(id).unwrap().view.clone().unwrap(),
    );
    assert_eq!(old_view.ports.len(), new_view.ports.len());
    assert_eq!(old_view.score, new_view.score);
    // What was encrypted here can be read there.
    let version = new.config_versions(id).unwrap()[0].id;
    assert_eq!(new.config_text(version).unwrap(), e.config_text(version).unwrap());
    assert_eq!(new.plan(plan.id).unwrap().body.hash, plan.body.hash);
    assert_eq!(new.credentials().unwrap().len(), e.credentials().unwrap().len());
    let audit = new.audit.verify().unwrap();
    assert!(audit.intact, "{audit:?}");
    assert_eq!(audit.unsigned, 0);
    assert!(new.live().unwrap().is_none(), "the permission for real switches stays behind");
    assert!(e.live().unwrap().is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_backup_that_is_not_as_it_was_made_changes_nothing() {
    let bench = Bench::with(&["HQ-ASW01"]).await;
    let safe = tempfile::tempdir().unwrap();
    let file = safe.path().join("all.prism-backup");
    // Enough for several pieces, as in a network of a real size.
    bench.engine.store.set_meta("filler", &"x".repeat(3 << 20)).unwrap();
    bench.engine.back_up(&file, PASSPHRASE, None).unwrap();
    let good = std::fs::read(&file).unwrap();
    let header = good.iter().position(|b| *b == b'\n').unwrap() + 1;
    let first = 4 + u32::from_be_bytes(good[header..header + 4].try_into().unwrap()) as usize;
    assert!(good.len() > header + 2 * first, "the test needs more than two pieces");

    let there = Elsewhere::new();
    there.open().close(Duration::from_secs(1)).await;
    let present = there.files();
    let refused = |bytes: &[u8], passphrase: &str| {
        let bad = safe.path().join("bad.prism-backup");
        std::fs::write(&bad, bytes).unwrap();
        assert!(backup::check(&bad, passphrase).is_err());
        let e = backup::restore(&there.options(), &bad, passphrase).unwrap_err();
        assert_eq!(there.files(), present, "{e:?}");
        e
    };
    assert_eq!(refused(&good, "a long walk by the see").code, Code::AuthFailed);
    assert_eq!(
        refused(b"hostname HQ-ASW01\n", PASSPHRASE).message,
        "This file is not a backup of PRISM."
    );
    assert_eq!(refused(&[0u8; 100_000], PASSPHRASE).message, "This file is not a backup of PRISM.");

    let damaged = "This backup is damaged or not complete, so nothing was changed.";
    // Cut off between two pieces, in the middle of one, and with something after the end.
    assert_eq!(refused(&good[..header + first], PASSPHRASE).message, damaged);
    assert_eq!(refused(&good[..good.len() - 7], PASSPHRASE).message, damaged);
    assert_eq!(refused(&good[..header], PASSPHRASE).message, damaged);
    assert_eq!(refused(&[&good[..], &[0, 0, 0, 1, 0]].concat(), PASSPHRASE).message, damaged);
    // One bit, and two pieces that changed places.
    let mut flipped = good.clone();
    flipped[header + first + 1000] ^= 1;
    assert_eq!(refused(&flipped, PASSPHRASE).message, damaged);
    let (a, b) = (header + first, header + 2 * first);
    let swapped = [&good[..header], &good[a..b], &good[header..a], &good[b..]].concat();
    assert_eq!(refused(&swapped, PASSPHRASE).message, damaged);
    // The first line belongs to it too.
    let line = String::from_utf8(good[..header].to_vec()).unwrap();
    let edited = line.replace("\"protected\":false", "\"protected\":true");
    assert_ne!(line, edited);
    assert_eq!(
        refused(&[edited.as_bytes(), &good[header..]].concat(), PASSPHRASE).message,
        damaged
    );
    let newer = line.replace("prism-backup/1", "prism-backup/2");
    let e = refused(&[newer.as_bytes(), &good[header..]].concat(), PASSPHRASE);
    assert!(e.message.contains("newer version"), "{e:?}");
    // It cannot make PRISM use up the memory of the computer.
    let greedy = line.replace("\"m\":65536", "\"m\":4000000000");
    assert_ne!(line, greedy);
    refused(&[greedy.as_bytes(), &good[header..]].concat(), PASSPHRASE);

    backup::check(&file, PASSPHRASE).unwrap();
    backup::restore(&there.options(), &file, PASSPHRASE).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn whoever_makes_a_backup_knows_the_passphrase_and_it_asks_for_one_again() {
    let bench = Bench::with(&[]).await;
    let e = &bench.engine;
    let safe = tempfile::tempdir().unwrap();
    let file = safe.path().join("all.prism-backup");
    assert_eq!(e.back_up(&file, "too short", None).unwrap_err().code, Code::Invalid);

    e.change_passphrase(None, Some("the passphrase of PRISM")).unwrap();
    for wrong in [None, Some("not the passphrase")] {
        assert_eq!(e.back_up(&file, PASSPHRASE, wrong).unwrap_err().code, Code::AuthFailed);
    }
    assert!(!file.exists());
    let tried = e.audit.list("vault.unlock-failed", None, 10).unwrap();
    assert_eq!(tried.len(), 2, "guessing leaves a trace");
    e.back_up(&file, PASSPHRASE, Some("the passphrase of PRISM")).unwrap();
    e.lock().unwrap();
    let locked = e.back_up(&file, PASSPHRASE, Some("the passphrase of PRISM"));
    assert_eq!(locked.unwrap_err().code, Code::Locked);

    let there = Elsewhere::new();
    assert!(backup::restore(&there.options(), &file, PASSPHRASE).unwrap().protected);
    let new = there.open();
    assert!(new.vault.is_locked());
    assert!(
        new.unlock("the passphrase of PRISM").is_err(),
        "that one belongs to the first computer"
    );
    new.unlock(PASSPHRASE).unwrap();
    assert!(!new.credentials().unwrap().is_empty());
    assert!(new.audit.verify().unwrap().intact);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restore_moves_aside_what_is_there() {
    let bench = Bench::with(&["HQ-ASW01"]).await;
    let safe = tempfile::tempdir().unwrap();
    let file = safe.path().join("all.prism-backup");
    // From outside, while PRISM is running.
    let here = Options::at(bench.dir.path(), bench.keys.clone());
    backup::back_up(&here, &file, PASSPHRASE, None).unwrap();
    assert!(bench.engine.audit.verify().unwrap().intact);
    assert!(bench.engine.app_status().await.unwrap().last_backup.is_some());
    let e = backup::restore(&here, &file, PASSPHRASE).unwrap_err();
    assert_eq!(e.code, Code::Busy, "not under a PRISM that is running");
    no_copies(bench.dir.path());

    let snippets = bench.engine.snippets().unwrap().len();
    let id = bench.id("HQ-ASW01");
    bench.engine.change_passphrase(None, Some("set after the backup")).unwrap();
    let Bench { engine, dir: _dir, keys } = bench;
    engine.close(Duration::from_secs(5)).await;
    while Arc::strong_count(&engine) > 1 {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    drop(engine);
    let before = backup::restore(&here, &file, PASSPHRASE).unwrap().before.expect("the old data");
    let engine = Engine::open(here).unwrap();
    assert!(!engine.vault.is_locked(), "as it was when the backup was made");
    assert_eq!(engine.snippets().unwrap().len(), snippets);
    assert!(engine.estate().get(id).unwrap().view.is_some());

    // The old data still works, with the key that is still in this account.
    let old = Elsewhere { dir: tempfile::tempdir().unwrap(), keys };
    std::fs::copy(before, old.dir.path().join("prism.db")).unwrap();
    let old = old.open();
    assert!(old.vault.is_locked());
    old.unlock("set after the backup").unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn damaged_data_can_be_replaced() {
    let bench = Bench::with(&[]).await;
    let safe = tempfile::tempdir().unwrap();
    let file = safe.path().join("all.prism-backup");
    bench.engine.back_up(&file, PASSPHRASE, None).unwrap();

    let there = Elsewhere::new();
    std::fs::write(there.dir.path().join("prism.db"), "this is not a database at all").unwrap();
    assert!(Engine::open(there.options()).is_err());
    let e =
        backup::back_up(&there.options(), &safe.path().join("x"), PASSPHRASE, None).unwrap_err();
    assert_ne!(e.code, Code::Busy, "{e:?}");
    let done = backup::restore(&there.options(), &file, PASSPHRASE).unwrap();
    assert_eq!(std::fs::read(done.before.unwrap()).unwrap(), b"this is not a database at all");
    assert!(!there.open().credentials().unwrap().is_empty());

    let nothing = Elsewhere::new();
    let e =
        backup::back_up(&nothing.options(), &safe.path().join("x"), PASSPHRASE, None).unwrap_err();
    assert_eq!(e.message, "There is no data of PRISM in this folder.");
    assert!(nothing.files().is_empty(), "asking leaves nothing behind");
}
