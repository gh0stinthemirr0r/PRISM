//! Interactive terminals and access checks against the simulated network.

use crate::common::Bench;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use prism_engine::Event;
use prism_engine::access::{Reach, Verdict};
use prism_engine::error::Code;
use prism_engine::jobs::JobState;
use prism_engine::ssh::Algorithms;
use prism_engine::terminal::{TerminalInput, TerminalTarget};
use std::time::Duration;
use tokio::sync::broadcast::Receiver;
use tokio::time::timeout;

fn device(id: i64) -> TerminalInput {
    TerminalInput { target: TerminalTarget::Device { device_id: id }, cols: 120, rows: 40 }
}

/// What a window would show.
struct Screen {
    id: u32,
    /// Every byte so far.
    all: Vec<u8>,
    /// How far the test has looked.
    read: usize,
}

impl Screen {
    fn new(id: u32) -> Self {
        Self { id, all: Vec::new(), read: 0 }
    }

    /// Follow the output until some text appears, and return everything up to it.
    async fn until(&mut self, events: &mut Receiver<Event>, text: &str) -> String {
        let wait = async {
            loop {
                let new = &self.all[self.read..];
                if let Some(at) = new.windows(text.len()).position(|w| w == text.as_bytes()) {
                    let end = at + text.len();
                    let shown = String::from_utf8_lossy(&new[..end]).into_owned();
                    self.read += end;
                    return shown;
                }
                if let Event::Terminal { id, at, data } = events.recv().await.expect("event")
                    && id == self.id
                {
                    assert_eq!(at, self.all.len() as u64, "output is numbered without gaps");
                    self.all.extend(B64.decode(data).expect("base64"));
                }
            }
        };
        match timeout(Duration::from_secs(10), wait).await {
            Ok(shown) => shown,
            Err(_) => panic!("{text:?} never appeared in {:?}", String::from_utf8_lossy(&self.all)),
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_terminal_talks_to_the_device_and_is_recorded_when_asked() {
    let bench = Bench::with(&[]).await;
    let e = &bench.engine;
    let mut settings = (*e.settings()).clone();
    settings.terminal.record = true;
    e.save_settings(settings).unwrap();
    let mut events = e.subscribe();

    let t = e.open_terminal(device(bench.id("HQ-ASW01"))).await.unwrap();
    assert_eq!((t.title.as_str(), t.recording), ("HQ-ASW01", true));
    assert!(t.security.is_some(), "a person can see how the session is protected");
    let mut screen = Screen::new(t.id);
    screen.until(&mut events, "HQ-ASW01#").await;
    e.write_terminal(t.id, "show version\r").unwrap();
    let shown = screen.until(&mut events, "Cisco IOS").await;
    assert!(shown.contains("show version"), "the device echoes what is typed");
    screen.until(&mut events, "HQ-ASW01#").await;

    // A window that reloads gets back what was on the screen, and knows where to go on.
    let replay = e.attach_terminal(t.id).unwrap();
    assert_eq!(B64.decode(replay.data).unwrap(), screen.all);
    assert_eq!(replay.at, screen.all.len() as u64);
    assert_eq!(e.terminals().len(), 1);

    e.close_terminal(t.id).unwrap();
    let closed = async {
        while !matches!(events.recv().await.expect("event"), Event::TerminalClosed { id, .. } if id == t.id)
        {
        }
    };
    timeout(Duration::from_secs(5), closed).await.expect("closed");
    assert!(e.terminals().is_empty());

    let logs = e.session_logs().unwrap();
    assert_eq!(logs.len(), 1);
    let (name, text) = e.session_log(logs[0].id).unwrap();
    assert!(name.starts_with("HQ-ASW01_") && name.ends_with(".log"), "{name}");
    assert!(text.contains("show version") && text.contains("Cisco IOS") && !text.contains('\r'));
    // Recordings are encrypted on disk.
    let raw: Vec<u8> = ["prism.db", "prism.db-wal"]
        .iter()
        .flat_map(|f| std::fs::read(bench.dir.path().join(f)).unwrap_or_default())
        .collect();
    assert!(!raw.windows(9).any(|w| w == b"Cisco IOS"), "a recording must not be readable on disk");
    e.remove_session_log(logs[0].id).unwrap();
    assert!(e.session_logs().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_enable_secret_is_typed_for_the_person_and_never_shown() {
    let bench = Bench::with(&[]).await;
    let e = &bench.engine;
    let mut events = e.subscribe();
    let t = e.open_terminal(device(bench.id("HQ-ASW08"))).await.unwrap();
    assert!(t.has_enable);
    let mut screen = Screen::new(t.id);
    screen.until(&mut events, "HQ-ASW08>").await;
    e.write_terminal(t.id, "enable\r").unwrap();
    screen.until(&mut events, "assword:").await;
    e.send_enable(t.id).unwrap();
    let shown = screen.until(&mut events, "HQ-ASW08#").await;
    assert!(!shown.contains(prism_lab::estate::ENABLE), "{shown:?}");
    e.close_terminal(t.id).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn anywhere_else_can_be_reached_with_a_login_typed_once() {
    let bench = Bench::with(&[]).await;
    let e = &bench.engine;
    let (host, port) = {
        let estate = e.estate();
        let d = &estate.get(bench.id("HQ-ASW01")).unwrap().device;
        (d.connect_host.clone().unwrap(), d.connect_port.unwrap())
    };
    let target = |password: &str| TerminalInput {
        target: TerminalTarget::Host {
            host: host.clone(),
            port,
            credential_id: None,
            username: prism_lab::estate::USERNAME.into(),
            password: password.into(),
            algorithms: Algorithms::Compatible,
        },
        cols: 80,
        rows: 24,
    };
    assert_eq!(e.open_terminal(target("wrong")).await.unwrap_err().code, Code::AuthFailed);
    let mut events = e.subscribe();
    let t = e.open_terminal(target(prism_lab::estate::PASSWORD)).await.unwrap();
    let mut screen = Screen::new(t.id);
    screen.until(&mut events, "HQ-ASW01#").await;
    let log = serde_json::to_string(&e.audit.list("terminal", None, 50).unwrap()).unwrap();
    assert!(log.contains("terminal.open") && !log.contains(prism_lab::estate::PASSWORD));

    // The device ending the session leaves the text on screen until it is dismissed.
    e.write_terminal(t.id, "exit\r").unwrap();
    let closed = async {
        loop {
            if let Event::TerminalClosed { id, reason } = events.recv().await.expect("event")
                && id == t.id
            {
                break reason;
            }
        }
    };
    let reason = timeout(Duration::from_secs(5), closed).await.expect("closed");
    assert!(reason.is_some(), "the person learns why it ended");
    assert!(e.terminals()[0].closed);
    e.close_terminal(t.id).unwrap();
    assert!(e.terminals().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn only_serial_ports_the_system_knows_can_be_opened() {
    let bench = Bench::new();
    let target = TerminalTarget::Serial { port: "C:\\Windows\\win.ini".into(), baud: 9600 };
    let e =
        bench.engine.open_terminal(TerminalInput { target, cols: 80, rows: 24 }).await.unwrap_err();
    assert_eq!(e.code, Code::NotFound);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_access_check_tells_good_from_weak() {
    let bench = Bench::with(&[]).await;
    let e = &bench.engine;
    let ssh = async |host: &str| {
        let paths = e.check_access(bench.id(host)).await.unwrap();
        paths.into_iter().find(|p| p.service == "SSH").expect("ssh")
    };
    let modern = ssh("HQ-ASW01").await;
    assert_eq!((modern.reach, modern.verdict), (Reach::Open, Verdict::Good), "{}", modern.detail);
    let legacy = ssh("DC-NSW04").await;
    assert_eq!((legacy.reach, legacy.verdict), (Reach::Open, Verdict::Weak), "{}", legacy.detail);
    let dead = ssh("AUS-ASW02").await;
    assert_ne!(dead.reach, Reach::Open, "{dead:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn starting_over_leaves_nothing_of_the_person_before_within_reach() {
    let bench = Bench::with(&["HQ-ASW01"]).await;
    let e = &bench.engine;
    let mut settings = (*e.settings()).clone();
    settings.terminal.record = true;
    e.save_settings(settings).unwrap();
    e.change_passphrase(None, Some("correct horse battery")).unwrap();
    e.allow_live("Moving the core switches", 4).unwrap();
    let mut events = e.subscribe();
    let t = e.open_terminal(device(bench.id("HQ-ASW01"))).await.unwrap();
    let mut screen = Screen::new(t.id);
    screen.until(&mut events, "HQ-ASW01#").await;
    e.lock().unwrap();
    assert_eq!(e.terminals().len(), 1, "a lock leaves sessions alone");

    // Somebody else sits down and does not know the passphrase.
    e.start_over("start over").await.unwrap();
    assert!(e.terminals().is_empty());
    assert_eq!(e.attach_terminal(t.id).unwrap_err().code, Code::NotFound, "not even the screen");
    assert_eq!(e.send_enable(t.id).unwrap_err().code, Code::NotFound);
    assert_eq!(e.live().unwrap().map(|l| l.reason), None, "nor the way to real switches");
    let closed = async {
        while !matches!(events.recv().await, Ok(Event::TerminalClosed { id, .. }) if id == t.id) {}
    };
    timeout(Duration::from_secs(5), closed).await.expect("the window is told");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(e.session_logs().unwrap().is_empty(), "the recording is not kept under the new key");
    assert!(e.audit.verify().unwrap().intact);

    // The simulated network has a login again, so it can be read as before.
    let id = bench.id("HQ-ASW01");
    let job = bench.finish(e.collect_some(Some(vec![id]), None).unwrap()).await;
    assert_eq!(job.state, JobState::Succeeded, "{:?}", job.failures);
    assert_eq!(e.config_versions(id).unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn work_that_is_stopped_really_stops() {
    let bench = Bench::with(&[]).await;
    let e = &bench.engine;
    // Everything but a change is ended first, so nothing goes on with the old credentials.
    let ids: Vec<i64> = e.estate().devices.keys().copied().collect();
    let reading = e.collect_some(Some(ids), None).unwrap();
    let source = e.sources().unwrap().into_iter().find(|s| s.url.starts_with("https")).unwrap();
    let sync = e.sync_source(source.id).unwrap();
    e.start_over("start over").await.unwrap();
    for job in [reading, sync] {
        let job = e.job(job.id).unwrap();
        assert_ne!(job.state, JobState::Running, "{job:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_crash_in_one_job_can_be_found_and_harms_nothing_else() {
    let bench = Bench::with(&[]).await;
    let e = &bench.engine;
    let job =
        e.start_job("report", "Crash", None, |_| async { panic!("a mistake in PRISM") }).unwrap();
    let job = bench.finish(job).await;
    assert_eq!(job.state, JobState::Failed);
    let message = job.message.unwrap();
    assert!(message.contains("Reference ") && !message.contains("a mistake in PRISM"), "{message}");
    assert!(e.running_jobs().is_empty());
    assert!(!e.estate().devices.is_empty(), "the engine still answers");
}
