//! An SSH server per simulated switch, with the terminal behavior of a real one.

use prism_core::model::OsFamily;
use rand::SeedableRng;
use rand::rngs::StdRng;
use russh::client::GexParams;
use russh::kex::dh::groups::{DH_GROUP14, DhGroup};
use russh::keys::ssh_key::private::{Ed25519Keypair, RsaKeypair};
use russh::keys::{Algorithm, PrivateKey};
use russh::server::{Auth, ChannelOpenHandle, Handler, Msg, Response};
use russh::{
    Channel, ChannelId, ChannelOpenFailure, Disconnect, MethodKind, MethodSet, Preferred, Pty,
    cipher, kex, mac, server,
};
use std::borrow::Cow;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

use crate::device::{Ask, Device, Mode, Reply, Session};
use crate::estate::{DAY, Fault, PASSWORD, USERNAME};
use crate::grammar::{self, Place};

/// The same host key every time a given device starts, as on real hardware.
fn host_key(device: &Device) -> anyhow::Result<PrivateKey> {
    let mut seed = [0u8; 32];
    for (i, b) in device.spec.hostname.bytes().chain(*b"prism-lab-host-key").enumerate() {
        seed[i % 32] = seed[i % 32].wrapping_mul(31).wrapping_add(b).wrapping_add(i as u8);
    }
    if device.spec.fault == Fault::LegacySsh {
        return Ok(RsaKeypair::random(&mut StdRng::from_seed(seed), 2048)?.into());
    }
    Ok(Ed25519Keypair::from_seed(&seed).into())
}

/// What each generation of device is able to negotiate.
fn algorithms(device: &Device) -> Preferred {
    let s = &device.spec;
    let newest = s.model.starts_with("C9300X") || s.model.starts_with("C9500");
    match s.os {
        _ if s.fault == Fault::LegacySsh => Preferred {
            kex: Cow::Borrowed(&[kex::DH_G14_SHA1, kex::DH_G1_SHA1]),
            key: Cow::Owned(vec![Algorithm::Rsa { hash: None }]),
            cipher: Cow::Borrowed(&[cipher::AES_128_CBC, cipher::AES_256_CBC]),
            mac: Cow::Borrowed(&[mac::HMAC_SHA1]),
            ..Preferred::default()
        },
        OsFamily::IosXe if newest => Preferred::default(),
        // Up for so long, it still runs the release it came with.
        OsFamily::Ios if s.uptime > 1000 * DAY => Preferred {
            kex: Cow::Borrowed(&[kex::DH_GEX_SHA256]),
            cipher: Cow::Borrowed(&[cipher::AES_128_CTR]),
            mac: Cow::Borrowed(&[mac::HMAC_SHA256]),
            ..Preferred::default()
        },
        OsFamily::Ios => Preferred {
            kex: Cow::Borrowed(&[kex::DH_G14_SHA256, kex::DH_G14_SHA1]),
            cipher: Cow::Borrowed(&[cipher::AES_256_CTR, cipher::AES_128_CTR]),
            mac: Cow::Borrowed(&[mac::HMAC_SHA256, mac::HMAC_SHA1]),
            ..Preferred::default()
        },
        _ => Preferred {
            kex: Cow::Borrowed(&[kex::CURVE25519, kex::ECDH_SHA2_NISTP256, kex::DH_G16_SHA512]),
            cipher: Cow::Borrowed(&[cipher::AES_256_GCM, cipher::AES_256_CTR]),
            ..Preferred::default()
        },
    }
}

/// Accept connections until `stop` fires.
pub async fn serve(
    device: Arc<Device>,
    listener: TcpListener,
    latency: Duration,
    stop: CancellationToken,
) -> anyhow::Result<()> {
    let keyed = device.clone();
    let key = tokio::task::spawn_blocking(move || host_key(&keyed)).await??;
    let mut methods = MethodSet::empty();
    methods.push(MethodKind::KeyboardInteractive);
    if device.spec.fault != Fault::NeedsEnable {
        methods.push(MethodKind::Password);
    }
    let mut config = server::Config::default();
    config.methods = methods;
    config.keys = vec![key];
    config.preferred = algorithms(&device);
    config.auth_rejection_time = Duration::from_millis(250);
    config.auth_rejection_time_initial = Some(Duration::ZERO);
    config.max_auth_attempts = 3;
    config.inactivity_timeout = Some(Duration::from_secs(1800));
    config.nodelay = true;
    let config = Arc::new(config);
    let lines = Arc::new(AtomicUsize::new(0));
    tokio::spawn(async move {
        loop {
            let socket = tokio::select! {
                () = stop.cancelled() => return,
                accepted = listener.accept() => match accepted {
                    Ok((socket, _)) => socket,
                    Err(_) => continue,
                },
            };
            if lines.fetch_add(1, Ordering::Relaxed) >= device.vty_lines() {
                // No VTY line that takes SSH is free: IOS simply closes the connection.
                lines.fetch_sub(1, Ordering::Relaxed);
                continue;
            }
            let (lines, stop, config) = (lines.clone(), stop.clone(), config.clone());
            let conn = Conn { device: device.clone(), latency, shells: HashMap::new() };
            tokio::spawn(async move {
                if let Ok(session) = server::run_stream(config, socket, conn).await {
                    let handle = session.handle();
                    tokio::select! {
                        _ = session => {}
                        () = stop.cancelled() => {
                            let _ = handle
                                .disconnect(russh::Disconnect::ByApplication, "lab stopped".into(), "en".into())
                                .await;
                        }
                    }
                }
                lines.fetch_sub(1, Ordering::Relaxed);
            });
        }
    });
    Ok(())
}

struct Conn {
    device: Arc<Device>,
    latency: Duration,
    shells: HashMap<ChannelId, Shell>,
}

impl Conn {
    /// IOS has one terminal for each connection and hangs up after it. NX-OS runs OpenSSH.
    fn has_one_terminal(&self) -> bool {
        self.device.spec.os != OsFamily::NxOs
    }

    fn hang_up(&self, session: &mut server::Session) -> Result<(), russh::Error> {
        if self.has_one_terminal() {
            session.disconnect(Disconnect::ByApplication, "", "")?;
        }
        Ok(())
    }

    fn check(&self, user: &str, password: &str) -> Auth {
        if self.device.spec.fault != Fault::RejectsLogin && user == USERNAME && password == PASSWORD
        {
            Auth::Accept
        } else {
            self.device.rejected.fetch_add(1, Ordering::Relaxed);
            Auth::reject()
        }
    }
}

impl Handler for Conn {
    type Error = russh::Error;

    async fn authentication_banner(&mut self) -> Result<Option<String>, Self::Error> {
        Ok(Some("Simulated switch. Authorized use only.\r\n".into()))
    }

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        Ok(self.check(user, password))
    }

    async fn auth_keyboard_interactive<'a>(
        &'a mut self,
        user: &str,
        _: &str,
        response: Option<Response<'a>>,
    ) -> Result<Auth, Self::Error> {
        let Some(mut answers) = response else {
            return Ok(Auth::Partial {
                name: Cow::Borrowed(""),
                instructions: Cow::Borrowed(""),
                prompts: Cow::Owned(vec![(Cow::Borrowed("Password: "), false)]),
            });
        };
        let password =
            answers.next().map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        Ok(self.check(user, &password))
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _: &mut server::Session,
    ) -> Result<(), Self::Error> {
        if self.has_one_terminal() && !self.shells.is_empty() {
            reply.reject(ChannelOpenFailure::ResourceShortage).await;
            return Ok(());
        }
        self.shells.insert(channel.id(), Shell::new(self.device.login()));
        reply.accept().await;
        Ok(())
    }

    async fn channel_close(
        &mut self,
        _: ChannelId,
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        self.hang_up(session)
    }

    /// Like Cisco's, this server takes no request for more than 4096 bits.
    async fn lookup_dh_gex_group(
        &mut self,
        wanted: &GexParams,
    ) -> Result<Option<DhGroup>, Self::Error> {
        if wanted.preferred_group_size() > 4096 {
            return Err(russh::Error::Kex);
        }
        Ok(Some(DH_GROUP14))
    }

    async fn pty_request(
        &mut self,
        channel: ChannelId,
        _: &str,
        _: u32,
        rows: u32,
        _: u32,
        _: u32,
        _: &[(Pty, u32)],
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        if let Some(shell) = self.shells.get_mut(&channel) {
            shell.echo = true;
            shell.cli.page = rows.clamp(2, 512) as usize;
        }
        session.channel_success(channel)
    }

    async fn window_change_request(
        &mut self,
        channel: ChannelId,
        _: u32,
        rows: u32,
        _: u32,
        _: u32,
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        // `terminal length 0` wins over a later resize, as on IOS.
        if let Some(shell) = self.shells.get_mut(&channel).filter(|s| s.cli.page != 0) {
            shell.cli.page = rows.clamp(2, 512) as usize;
        }
        session.channel_success(channel)
    }

    async fn shell_request(
        &mut self,
        channel: ChannelId,
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)?;
        if let Some(shell) = self.shells.get(&channel) {
            session
                .data(channel, format!("\r\n{}", self.device.prompt(&shell.cli)).into_bytes())?;
        }
        Ok(())
    }

    async fn exec_request(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)?;
        tokio::time::sleep(self.latency).await;
        let mut cli = Session { page: 0, ..self.device.login() };
        let mut out = String::new();
        for line in String::from_utf8_lossy(data).lines() {
            out.push_str(&crlf(&self.device.run(&mut cli, line).text));
        }
        session.data(channel, out.into_bytes())?;
        session.exit_status_request(channel, 0)?;
        session.eof(channel)?;
        session.close(channel)?;
        self.hang_up(session)
    }

    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        let Some(shell) = self.shells.get_mut(&channel) else { return Ok(()) };
        let fed = shell.feed(&self.device, data);
        if fed.ran {
            tokio::time::sleep(self.latency).await;
        }
        if !fed.out.is_empty() {
            session.data(channel, fed.out.into_bytes())?;
        }
        if fed.close {
            session.eof(channel)?;
            session.close(channel)?;
            self.hang_up(session)?;
        }
        Ok(())
    }
}

fn crlf(text: &str) -> String {
    text.replace('\n', "\r\n")
}

#[derive(Default)]
struct Fed {
    out: String,
    ran: bool,
    close: bool,
}

/// Line editing, history, help and paging for one terminal.
struct Shell {
    cli: Session,
    echo: bool,
    line: Vec<char>,
    cursor: usize,
    history: Vec<String>,
    recall: usize,
    /// Output waiting behind `--More--`.
    paged: VecDeque<String>,
    password: bool,
    /// The command that waits for an answer.
    asked: Option<(Ask, String)>,
    escape: Option<Vec<u8>>,
    after_cr: bool,
}

impl Shell {
    fn new(cli: Session) -> Self {
        Self {
            cli,
            echo: false,
            line: Vec::new(),
            cursor: 0,
            history: Vec::new(),
            recall: 0,
            paged: VecDeque::new(),
            password: false,
            asked: None,
            escape: None,
            after_cr: false,
        }
    }

    fn feed(&mut self, device: &Device, bytes: &[u8]) -> Fed {
        let mut fed = Fed::default();
        for &b in bytes {
            if fed.close {
                break;
            }
            self.key(device, b, &mut fed);
        }
        fed
    }

    fn key(&mut self, device: &Device, b: u8, fed: &mut Fed) {
        let after_cr = std::mem::replace(&mut self.after_cr, b == b'\r');
        if let Some(seq) = &mut self.escape {
            seq.push(b);
            if seq.len() > 1 && b.is_ascii_alphabetic() || seq.len() > 6 {
                let last = b;
                self.escape = None;
                self.arrow(last, &mut fed.out);
            }
            return;
        }
        if !self.paged.is_empty() {
            self.more(device, b, &mut fed.out);
            return;
        }
        if let Some((Ask::Key, line)) = &self.asked {
            if after_cr && b == b'\n' {
                return;
            }
            let line = matches!(b, b'\r' | b'\n' | b'y' | b'Y').then(|| line.clone());
            fed.out.push_str("\r\n");
            return self.go_on(device, line, fed);
        }
        match b {
            0x1b => self.escape = Some(Vec::new()),
            b'\r' => self.enter(device, fed),
            // IOS takes CR, LF or both as one Enter.
            b'\n' if !after_cr => self.enter(device, fed),
            b'\n' => {}
            0x03 | 0x1a => {
                fed.out.push_str(if b == 3 { "^C\r\n" } else { "^Z\r\n" });
                if matches!(self.cli.mode, Mode::Config(_)) {
                    device.run(&mut self.cli, "end");
                }
                self.password = false;
                self.asked = None;
                self.reset_line();
                fed.out.push_str(&device.prompt(&self.cli));
            }
            0x08 | 0x7f if self.cursor > 0 => {
                self.cursor -= 1;
                self.line.remove(self.cursor);
                if !self.password {
                    fed.out.push('\x08');
                    self.redraw_tail(" ", &mut fed.out);
                }
            }
            0x01 => self.move_to(0, &mut fed.out),
            0x05 => self.move_to(self.line.len(), &mut fed.out),
            0x15 => self.replace("", &mut fed.out),
            b'\t' if !self.password => self.complete(device, &mut fed.out),
            b'?' if !self.password => self.help(device, &mut fed.out),
            0x20..=0x7e => {
                self.line.insert(self.cursor, char::from(b));
                self.cursor += 1;
                if self.echo && !self.password {
                    fed.out.push(char::from(b));
                    self.redraw_tail("", &mut fed.out);
                }
            }
            _ => {}
        }
    }

    fn reset_line(&mut self) {
        self.line.clear();
        self.cursor = 0;
    }

    /// Print everything right of the cursor again, then come back.
    fn redraw_tail(&self, pad: &str, out: &mut String) {
        if !self.echo {
            return;
        }
        let tail: String = self.line[self.cursor..].iter().collect();
        out.push_str(&tail);
        out.push_str(pad);
        out.push_str(&"\x08".repeat(tail.chars().count() + pad.len()));
    }

    fn move_to(&mut self, to: usize, out: &mut String) {
        if self.echo && to < self.cursor {
            out.push_str(&"\x08".repeat(self.cursor - to));
        } else if self.echo {
            out.extend(&self.line[self.cursor..to]);
        }
        self.cursor = to;
    }

    fn replace(&mut self, text: &str, out: &mut String) {
        self.move_to(0, out);
        let old = self.line.len();
        self.line = text.chars().collect();
        if self.echo {
            let pad = " ".repeat(old.saturating_sub(self.line.len()));
            self.redraw_tail(&pad, out);
        }
        self.move_to(self.line.len(), out);
    }

    fn arrow(&mut self, key: u8, out: &mut String) {
        match key {
            b'A' if self.recall > 0 => {
                self.recall -= 1;
                let line = self.history[self.recall].clone();
                self.replace(&line, out);
            }
            b'B' if self.recall < self.history.len() => {
                self.recall += 1;
                let line = self.history.get(self.recall).cloned().unwrap_or_default();
                self.replace(&line, out);
            }
            b'C' if self.cursor < self.line.len() => self.move_to(self.cursor + 1, out),
            b'D' if self.cursor > 0 => self.move_to(self.cursor - 1, out),
            _ => {}
        }
    }

    fn enter(&mut self, device: &Device, fed: &mut Fed) {
        let line: String = self.line.iter().collect();
        self.reset_line();
        if self.echo {
            fed.out.push_str("\r\n");
        }
        if let Some((_, asked)) = &self.asked {
            let yes = match line.trim().to_ascii_lowercase().as_str() {
                "y" | "ye" | "yes" => Some(asked.clone()),
                "n" | "no" => None,
                _ => {
                    fed.out.push_str("% Please answer 'yes' or 'no'.\r\n");
                    fed.out.push_str("Are you sure you want to do this? [yes/no]: ");
                    return;
                }
            };
            return self.go_on(device, yes, fed);
        }
        let reply = if std::mem::take(&mut self.password) {
            device.enable(&mut self.cli, &line)
        } else {
            if !line.trim().is_empty() && self.history.last() != Some(&line) {
                self.history.push(line.clone());
            }
            self.recall = self.history.len();
            fed.ran |= !line.trim().is_empty();
            device.run(&mut self.cli, &line)
        };
        self.asked = reply.ask.map(|ask| (ask, line));
        self.answer(device, reply, fed);
    }

    /// Carry out a command after its question, or drop it.
    fn go_on(&mut self, device: &Device, line: Option<String>, fed: &mut Fed) {
        self.asked = None;
        let reply = line.map_or_else(Reply::default, |line| {
            self.cli.sure = true;
            device.run(&mut self.cli, &line)
        });
        self.answer(device, reply, fed);
    }

    fn answer(&mut self, device: &Device, reply: Reply, fed: &mut Fed) {
        if reply.close {
            fed.close = true;
            return;
        }
        if reply.password {
            self.password = true;
            fed.out.push_str("Password: ");
            return;
        }
        if reply.ask.is_some() {
            fed.out.push_str(&crlf(&reply.text));
            return;
        }
        if self.cli.page == 0 || !self.echo {
            fed.out.push_str(&crlf(&reply.text));
        } else {
            self.paged = reply.text.lines().map(String::from).collect();
            self.turn(self.cli.page.saturating_sub(1), &mut fed.out);
        }
        if self.paged.is_empty() {
            fed.out.push_str(&device.prompt(&self.cli));
        }
    }

    fn turn(&mut self, lines: usize, out: &mut String) {
        for line in self.paged.drain(..lines.min(self.paged.len())) {
            out.push_str(&line);
            out.push_str("\r\n");
        }
        if !self.paged.is_empty() {
            out.push_str(" --More-- ");
        }
    }

    fn more(&mut self, device: &Device, b: u8, out: &mut String) {
        out.push_str("\r          \r");
        match b {
            b' ' => self.turn(self.cli.page.saturating_sub(1), out),
            b'\r' | b'\n' => self.turn(1, out),
            b'q' | b'Q' | 0x03 => self.paged.clear(),
            _ => self.turn(0, out),
        }
        if self.paged.is_empty() {
            out.push_str(&device.prompt(&self.cli));
        }
    }

    fn place(&self) -> Option<Place> {
        let Mode::Config(path) = &self.cli.mode else { return None };
        Some(Place::of(path.last().map(String::as_str)))
    }

    fn help(&mut self, device: &Device, out: &mut String) {
        let line: String = self.line.iter().collect();
        let options = grammar::complete(&line, self.place());
        out.push_str("?\r\n");
        if options.is_empty() {
            out.push_str("% Unrecognized command\r\n");
        }
        for o in options {
            out.push_str(&format!("  {o}\r\n"));
        }
        out.push_str(&format!("\r\n{}{line}", device.prompt(&self.cli)));
        self.cursor = self.line.len();
    }

    fn complete(&mut self, device: &Device, out: &mut String) {
        let line: String = self.line.iter().collect();
        let options = grammar::complete(&line, self.place());
        let word = line.rsplit(' ').next().unwrap_or("").len();
        if let [only] = options.as_slice()
            && !only.starts_with('<')
            && word > 0
        {
            let full = format!("{}{only} ", &line[..line.len() - word]);
            self.replace(&full, out);
        } else if options.len() > 1 {
            self.help(device, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::estate;

    fn shell(host: &str) -> (Device, Shell) {
        let device =
            Device::new(estate::build(42, 0).into_iter().find(|d| d.hostname == host).unwrap());
        let mut shell = Shell::new(device.login());
        shell.echo = true;
        (device, shell)
    }

    #[test]
    fn long_output_is_paged_until_paging_is_turned_off() {
        let (d, mut s) = shell("HQ-ASW02");
        let first = s.feed(&d, b"show run\r").out;
        assert!(first.ends_with(" --More-- "));
        assert_eq!(first.matches("\r\n").count(), 24, "the echoed line and one page");
        assert!(s.feed(&d, b" ").out.contains(" --More-- "));
        assert!(s.feed(&d, b"q").out.ends_with("HQ-ASW02#"));
        s.feed(&d, b"terminal length 0\r");
        let all = s.feed(&d, b"show run\r").out;
        assert!(all.contains("\r\nend\r\n") && all.ends_with("HQ-ASW02#") && !all.contains("More"));
    }

    #[test]
    fn editing_history_completion_and_help_work() {
        let (d, mut s) = shell("HQ-ASW02");
        // Type a mistake, go back and fix it, then run it.
        s.feed(&d, b"shw clock");
        s.feed(&d, b"\x01\x1b[C\x1b[Co");
        assert_eq!(s.line.iter().collect::<String>(), "show clock");
        assert!(s.feed(&d, b"\r").out.contains("UTC"));
        s.feed(&d, b"\x1b[A");
        assert_eq!(s.line.iter().collect::<String>(), "show clock");
        s.feed(&d, b"\x15sho\t");
        assert_eq!(s.line.iter().collect::<String>(), "show ");
        assert!(s.feed(&d, b"?").out.contains("  interfaces\r\n"));
        assert!(s.feed(&d, b"\x15conf t\rint gi1/0/1\r").out.ends_with("(config-if)#"));
        assert!(s.feed(&d, b"\x1a").out.ends_with("HQ-ASW02#"));
        assert!(s.feed(&d, b"exit\r").close);
    }

    #[test]
    fn passwords_are_never_echoed() {
        let (d, mut s) = shell("HQ-ASW08");
        assert!(s.feed(&d, b"enable\r").out.ends_with("Password: "));
        let out = s.feed(&d, estate::ENABLE.as_bytes()).out + &s.feed(&d, b"\r").out;
        assert!(!out.contains(estate::ENABLE) && out.ends_with("HQ-ASW08#"));
    }
}
