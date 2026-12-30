//! Terminals: SSH and serial consoles, with optional encrypted recordings.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use prism_core::cli::danger;
use prism_core::time::Moment;
use rusqlite::{OptionalExtension, params};
use russh::ChannelMsg;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, VecDeque};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::sync::mpsc;
use ts_rs::TS;
use zeroize::Zeroizing;

use crate::error::{Code, Error, Result};
use crate::export::file_name;
use crate::ssh::{Algorithms, Connection as Ssh, Endpoint, Login, Security, Shell};
use crate::store::{pack, unpack};
use crate::{Engine, Event};

/// Output kept so a window that reloads can pick up where it was.
const HISTORY: usize = 512 * 1024;
const RECORDING: usize = 32 * 1024 * 1024;
const MAX_TERMINALS: usize = 64;

#[derive(Clone, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum TerminalTarget {
    Device {
        device_id: i64,
    },
    /// Somewhere PRISM does not manage.
    Host {
        host: String,
        port: u16,
        credential_id: Option<i64>,
        /// Used once and not stored.
        #[serde(default)]
        username: String,
        #[serde(default)]
        password: String,
        #[serde(default)]
        algorithms: Algorithms,
    },
    Serial {
        port: String,
        baud: u32,
    },
}

#[derive(Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TerminalInput {
    pub target: TerminalTarget,
    pub cols: u16,
    pub rows: u16,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TerminalInfo {
    pub id: u32,
    pub title: String,
    pub device_id: Option<i64>,
    pub endpoint: String,
    pub security: Option<Security>,
    pub started_at: Moment,
    pub recording: bool,
    /// The credential has an enable secret that can be sent without showing it.
    pub has_enable: bool,
    pub closed: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TerminalReplay {
    pub info: TerminalInfo,
    /// Base64 of everything still remembered.
    pub data: String,
    /// How many bytes the terminal has shown so far. Output events count the same way,
    /// so a window can continue exactly where this ends.
    pub at: u64,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SerialPort {
    pub name: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LineWarning {
    pub line: u32,
    pub text: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SessionLog {
    pub id: i64,
    pub title: String,
    pub device_id: Option<i64>,
    pub started_at: Moment,
    pub finished_at: Option<Moment>,
    pub bytes: u64,
}

enum Command {
    Write(Zeroizing<Vec<u8>>),
    Resize(u16, u16),
    Close,
}

struct Terminal {
    info: TerminalInfo,
    send: mpsc::UnboundedSender<Command>,
    enable: Option<Zeroizing<String>>,
    history: VecDeque<u8>,
    /// Every byte so far, also those that `history` has forgotten.
    shown: u64,
    recording: Option<Zeroizing<Vec<u8>>>,
    /// The key PRISM had when this was opened.
    epoch: u64,
}

#[derive(Default)]
pub struct Terminals {
    next: AtomicU32,
    open: Mutex<BTreeMap<u32, Terminal>>,
}

impl Terminals {
    fn with<T>(&self, id: u32, f: impl FnOnce(&mut Terminal) -> T) -> Result<T> {
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        open.get_mut(&id).map(f).ok_or_else(|| Error::missing("terminal"))
    }
}

/// Lines worth a second look before they are pasted.
pub fn inspect_paste(text: &str) -> Vec<LineWarning> {
    text.lines()
        .enumerate()
        .filter_map(|(i, l)| {
            danger(l).map(|why| LineWarning {
                line: i as u32 + 1,
                text: l.trim().into(),
                reason: why.into(),
            })
        })
        .collect()
}

/// What a person saw, without colors and cursor movements.
fn readable(raw: &[u8]) -> String {
    static CONTROL: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r"\x1b(?:\[[0-?]*[ -/]*[@-~]|\][^\x07\x1b]*(?:\x07|\x1b\\)|[@-_])|\x07|\x00",
        )
        .expect("static pattern is valid")
    });
    let text = String::from_utf8_lossy(raw);
    let mut out = String::with_capacity(text.len());
    for c in CONTROL.replace_all(&text, "").chars() {
        match c {
            '\r' => {}
            '\x08' => {
                if !out.ends_with('\n') {
                    out.pop();
                }
            }
            c => out.push(c),
        }
    }
    out
}

impl Engine {
    pub fn terminals(&self) -> Vec<TerminalInfo> {
        self.terminals
            .open
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .map(|t| t.info.clone())
            .collect()
    }

    pub async fn open_terminal(self: &Arc<Self>, input: TerminalInput) -> Result<TerminalInfo> {
        if self.terminals.open.lock().unwrap_or_else(PoisonError::into_inner).len() >= MAX_TERMINALS
        {
            return Err(Error::new(
                Code::Busy,
                format!("{MAX_TERMINALS} terminals are open. Close some first."),
            ));
        }
        let epoch = self.vault.epoch();
        let (cols, rows) = (input.cols.clamp(20, 1000), input.rows.clamp(5, 500));
        let id = self.terminals.next.fetch_add(1, Ordering::Relaxed) + 1;
        let (send, receive) = mpsc::unbounded_channel();
        let recording = self.settings().terminal.record;
        let mut info = TerminalInfo {
            id,
            title: String::new(),
            device_id: None,
            endpoint: String::new(),
            security: None,
            started_at: Moment::now(),
            recording,
            has_enable: false,
            closed: false,
        };
        let register = |info: &TerminalInfo, enable: Option<Zeroizing<String>>| {
            let terminal = Terminal {
                info: info.clone(),
                send: send.clone(),
                enable,
                history: VecDeque::new(),
                shown: 0,
                recording: recording.then(Zeroizing::default),
                epoch,
            };
            let mut open = self.terminals.open.lock().unwrap_or_else(PoisonError::into_inner);
            if self.vault.epoch() != epoch {
                return Err(Error::new(
                    Code::Cancelled,
                    "PRISM was started over before this session was open.",
                ));
            }
            open.insert(id, terminal);
            Ok(())
        };
        match input.target {
            TerminalTarget::Serial { port, baud } => {
                // Only ports the system lists, so this cannot open an arbitrary device file.
                if !self.serial_ports()?.iter().any(|p| p.name == port) {
                    return Err(Error::new(
                        Code::NotFound,
                        format!("There is no serial port {port}."),
                    ));
                }
                let serial = serialport::new(port.clone(), baud)
                    .timeout(Duration::from_millis(40))
                    .open()
                    .map_err(|e| {
                        Error::new(Code::Unreachable, format!("{port} could not be opened."))
                            .hint("Another program may be using it.")
                            .detail(e)
                    })?;
                info.title.clone_from(&port);
                info.endpoint = format!("{port}, {baud} baud");
                register(&info, None)?;
                self.serve_serial(id, serial, receive)?;
            }
            target => {
                let limit =
                    Duration::from_secs(self.settings().collection.connect_timeout_secs.into());
                let (endpoint, login, tier) = match target {
                    TerminalTarget::Device { device_id } => {
                        let record = self.estate().get(device_id)?;
                        info.title.clone_from(&record.device.hostname);
                        info.device_id = Some(device_id);
                        self.access(&record.device)?
                    }
                    TerminalTarget::Host {
                        host,
                        port,
                        credential_id,
                        username,
                        password,
                        algorithms,
                    } => {
                        let host = host.trim().to_string();
                        let login = match credential_id {
                            Some(c) => self.login(c)?,
                            None if username.trim().is_empty() => {
                                return Err(Error::invalid(
                                    "Enter a user name or choose a credential.",
                                ));
                            }
                            None => Login {
                                username: username.trim().into(),
                                password: Zeroizing::new(password),
                                enable: None,
                                private_key: None,
                            },
                        };
                        info.title.clone_from(&host);
                        (Endpoint { host, port }, login, algorithms)
                    }
                    TerminalTarget::Serial { .. } => return Err(Error::internal("handled above")),
                };
                let ssh = Ssh::open(&endpoint, &login, tier, self.host_keys.clone(), limit).await?;
                let shell = ssh.shell(cols.into(), rows.into()).await?;
                info.endpoint = endpoint.to_string();
                info.security = Some(shell.connection.security.clone());
                info.has_enable = login.enable.is_some();
                register(&info, login.enable.clone())?;
                self.serve_ssh(id, shell, receive);
            }
        }
        self.audit_event(
            "terminal.open",
            &info.title,
            json!({ "endpoint": info.endpoint, "recording": recording }),
        );
        self.changed("terminals");
        Ok(info)
    }

    fn serve_ssh(
        self: &Arc<Self>,
        id: u32,
        shell: Shell,
        mut receive: mpsc::UnboundedReceiver<Command>,
    ) {
        let engine = self.clone();
        let Shell { mut channel, connection } = shell;
        tokio::spawn(async move {
            let mut pending: Vec<u8> = Vec::new();
            // Output arrives in tiny pieces. Waiting a moment turns hundreds of
            // events into a few without anyone noticing.
            let mut flush = tokio::time::interval(Duration::from_millis(8));
            flush.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            let reason = loop {
                tokio::select! {
                    message = channel.wait() => match message {
                        Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. }) => {
                            pending.extend_from_slice(&data);
                            if pending.len() >= 64 * 1024 {
                                engine.terminal_output(id, &std::mem::take(&mut pending));
                            }
                        }
                        Some(ChannelMsg::Eof | ChannelMsg::Close) | None => break "The device closed the session.",
                        Some(_) => {}
                    },
                    command = receive.recv() => match command {
                        Some(Command::Write(data)) => {
                            if channel.data_bytes(data.to_vec()).await.is_err() {
                                break "The connection was lost.";
                            }
                        }
                        Some(Command::Resize(cols, rows)) => {
                            let _ = channel.window_change(cols.into(), rows.into(), 0, 0).await;
                        }
                        Some(Command::Close) | None => break "",
                    },
                    _ = flush.tick(), if !pending.is_empty() => {
                        engine.terminal_output(id, &std::mem::take(&mut pending));
                    }
                    () = engine.stop.cancelled() => break "",
                }
            };
            engine.terminal_output(id, &pending);
            connection.close().await;
            engine.terminal_ended(id, reason);
        });
    }

    fn serve_serial(
        self: &Arc<Self>,
        id: u32,
        serial: Box<dyn serialport::SerialPort>,
        mut receive: mpsc::UnboundedReceiver<Command>,
    ) -> Result<()> {
        let mut reader = serial.try_clone().map_err(|e| {
            Error::new(Code::Unreachable, "The serial port cannot be read.").detail(e)
        })?;
        let mut writer = serial;
        let done = self.stop.child_token();
        let (engine, stop) = (self.clone(), done.clone());
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            let reason = loop {
                if stop.is_cancelled() {
                    break "";
                }
                match reader.read(&mut buf) {
                    Ok(0) => {}
                    Ok(n) => engine.terminal_output(id, &buf[..n]),
                    Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {}
                    Err(_) => break "The serial port was disconnected.",
                }
            };
            stop.cancel();
            engine.terminal_ended(id, reason);
        });
        tokio::spawn(async move {
            loop {
                let command = tokio::select! {
                    c = receive.recv() => c,
                    () = done.cancelled() => return,
                };
                match command {
                    // Consoles run at typing speed, so this never blocks for long.
                    Some(Command::Write(data)) => {
                        if writer.write_all(&data).is_err() {
                            done.cancel();
                        }
                    }
                    Some(Command::Resize(..)) => {}
                    Some(Command::Close) | None => done.cancel(),
                }
            }
        });
        Ok(())
    }

    fn terminal_output(&self, id: u32, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        let at = self.terminals.with(id, |t| {
            let at = t.shown;
            t.shown += data.len() as u64;
            t.history.extend(data);
            let extra = t.history.len().saturating_sub(HISTORY);
            t.history.drain(..extra);
            if let Some(r) = &mut t.recording {
                let room = RECORDING.saturating_sub(r.len());
                r.extend_from_slice(&data[..data.len().min(room)]);
            }
            at
        });
        if let Ok(at) = at {
            self.emit(Event::Terminal { id, at, data: B64.encode(data) });
        }
    }

    fn terminal_ended(&self, id: u32, reason: &str) {
        let ended = self.terminals.with(id, |t| {
            t.info.closed = true;
            (t.info.clone(), t.recording.take(), t.epoch)
        });
        let Ok((info, recording, epoch)) = ended else { return };
        if let Some(raw) = recording.filter(|r| !r.is_empty())
            && let Err(e) = self.store_session(&info, &raw, epoch)
        {
            tracing::error!(error = %e, terminal = %info.title, "a recording could not be stored");
        }
        let reason = (!reason.is_empty()).then(|| reason.to_string());
        if reason.is_none() {
            // Closed on purpose, so there is nothing left to look at.
            self.terminals.open.lock().unwrap_or_else(PoisonError::into_inner).remove(&id);
        }
        self.emit(Event::TerminalClosed { id, reason });
        self.audit_event("terminal.close", &info.title, json!({ "endpoint": info.endpoint }));
        self.changed("terminals");
    }

    /// Hang up everywhere and keep nothing of what was on screen.
    pub(crate) fn forget_terminals(&self) {
        let open = std::mem::take(
            &mut *self.terminals.open.lock().unwrap_or_else(PoisonError::into_inner),
        );
        for (id, t) in open {
            let _ = t.send.send(Command::Close);
            self.emit(Event::TerminalClosed { id, reason: None });
            if !t.info.closed {
                let endpoint = json!({ "endpoint": t.info.endpoint });
                self.audit_event("terminal.close", &t.info.title, endpoint);
            }
        }
        self.changed("terminals");
    }

    pub fn write_terminal(&self, id: u32, data: &str) -> Result<()> {
        let data = Zeroizing::new(data.as_bytes().to_vec());
        self.terminals
            .with(id, |t| t.send.send(Command::Write(data)))?
            .map_err(|_| Error::new(Code::Unreachable, "This session has ended."))
    }

    pub fn resize_terminal(&self, id: u32, cols: u16, rows: u16) -> Result<()> {
        self.terminals.with(id, |t| {
            let _ = t.send.send(Command::Resize(cols.clamp(20, 1000), rows.clamp(5, 500)));
        })
    }

    /// Type the stored enable secret without it ever reaching the window.
    pub fn send_enable(&self, id: u32) -> Result<()> {
        let secret = self
            .terminals
            .with(id, |t| t.enable.clone())?
            .ok_or_else(|| Error::invalid("This credential has no enable secret."))?;
        self.write_terminal(id, &Zeroizing::new(format!("{}\r", *secret)))
    }

    pub fn close_terminal(&self, id: u32) -> Result<()> {
        let ended = self.terminals.with(id, |t| {
            let _ = t.send.send(Command::Close);
            t.info.closed
        })?;
        if ended {
            self.terminals.open.lock().unwrap_or_else(PoisonError::into_inner).remove(&id);
            self.changed("terminals");
        }
        Ok(())
    }

    /// Everything a window needs to show a terminal that is already open.
    pub fn attach_terminal(&self, id: u32) -> Result<TerminalReplay> {
        self.terminals.with(id, |t| TerminalReplay {
            info: t.info.clone(),
            data: B64.encode(t.history.make_contiguous()),
            at: t.shown,
        })
    }

    pub fn serial_ports(&self) -> Result<Vec<SerialPort>> {
        let ports = serialport::available_ports().map_err(Error::internal)?;
        Ok(ports
            .into_iter()
            .map(|p| SerialPort {
                detail: match p.port_type {
                    serialport::SerialPortType::UsbPort(u) => [u.manufacturer, u.product]
                        .into_iter()
                        .flatten()
                        .collect::<Vec<_>>()
                        .join(" "),
                    serialport::SerialPortType::BluetoothPort => "Bluetooth".into(),
                    _ => String::new(),
                },
                name: p.port_name,
            })
            .collect())
    }

    // ────────────────────────────── recordings ──────────────────────────────

    fn store_session(&self, info: &TerminalInfo, raw: &[u8], epoch: u64) -> Result<()> {
        let text = Zeroizing::new(readable(raw));
        self.store.tx(|t| {
            if self.vault.epoch() != epoch {
                return Ok(());
            }
            t.execute(
                "INSERT INTO session_logs(title, device_id, started_at, finished_at, bytes) VALUES (?1,?2,?3,?4,?5)",
                params![info.title, info.device_id, info.started_at, Moment::now(), text.len() as i64],
            )?;
            let id = t.last_insert_rowid();
            let sealed = self.vault.seal(&format!("session:{id}"), &pack(&*text)?)?;
            t.execute("UPDATE session_logs SET sealed = ?2 WHERE id = ?1", params![id, sealed])?;
            Ok(())
        })?;
        self.changed("sessions");
        Ok(())
    }

    pub fn session_logs(&self) -> Result<Vec<SessionLog>> {
        self.store.with(|c| {
            let mut q = c.prepare_cached("SELECT id, title, device_id, started_at, finished_at, bytes FROM session_logs ORDER BY id DESC")?;
            let rows = q.query_map([], |r| {
                Ok(SessionLog {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    device_id: r.get(2)?,
                    started_at: r.get(3)?,
                    finished_at: r.get(4)?,
                    bytes: r.get::<_, i64>(5)?.unsigned_abs(),
                })
            })?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
    }

    /// File name and text of a recording: `HQ-ASW01_2026-12-22_14-05-09.log`.
    pub fn session_log(&self, id: i64) -> Result<(String, String)> {
        let row: Option<(String, Moment, Vec<u8>)> = self.store.with(|c| {
            Ok(c.query_row(
                "SELECT title, started_at, sealed FROM session_logs WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?)
        })?;
        let (title, started, sealed) = row.ok_or_else(|| Error::missing("recording"))?;
        let text: String = unpack(&self.vault.open_sealed(&format!("session:{id}"), &sealed)?)?;
        Ok((format!("{}_{}.log", file_name(&title), started.local("%Y-%m-%d_%H-%M-%S")), text))
    }

    pub fn remove_session_log(&self, id: i64) -> Result<()> {
        self.store.tx(|t| {
            let title: Option<String> = t
                .query_row("SELECT title FROM session_logs WHERE id = ?1", [id], |r| r.get(0))
                .optional()?;
            t.execute("DELETE FROM session_logs WHERE id = ?1", [id])?;
            let title = title.ok_or_else(|| Error::missing("recording"))?;
            self.audit.append_in(
                t,
                &self.actor,
                "session.remove",
                &title,
                &json!({ "session": id }),
            )?;
            Ok(())
        })?;
        self.changed("sessions");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recordings_read_like_what_was_on_the_screen() {
        let raw = b"\x1b[32mHQ#\x1b[0m sho\x08\x08\x08show ver\r\n\x1b]0;title\x07Cisco\x07\r\n";
        assert_eq!(readable(raw), "HQ# show ver\nCisco\n");
        assert_eq!(readable(b"ab\r\n\x08\x08c"), "ab\nc", "backspace stops at the line start");
    }

    #[test]
    fn pasted_lines_are_checked_one_by_one() {
        let warnings = inspect_paste("conf t\ninterface Gi1/0/1\n shutdown\nend\nreload\n");
        assert_eq!(warnings.iter().map(|w| w.line).collect::<Vec<_>>(), [3, 5]);
        assert!(inspect_paste("show version").is_empty());
    }
}
