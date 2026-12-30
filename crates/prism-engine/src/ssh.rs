//! SSH to network devices: connecting, proving who they are, and driving their CLI.

use prism_core::change::clean_text;
use prism_core::time::Moment;
use regex::Regex;
use rusqlite::{OptionalExtension, params};
use russh::client::{self, GexParams, KeyboardInteractiveAuthResponse, Msg};
use russh::keys::key::PrivateKeyWithHashAlg;
use russh::keys::{Algorithm, EcdsaCurve, HashAlg, PublicKeyOrCertificate, decode_secret_key};
use russh::{Channel, ChannelMsg, MethodKind, Names, Preferred, cipher, kex, mac};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::time::{Instant, timeout};
use ts_rs::TS;

use crate::error::{Code, Error, Result};
use crate::store::Store;
use crate::vault::Secret;

/// How old an algorithm may be before PRISM refuses to use it.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize, TS,
)]
#[serde(rename_all = "kebab-case")]
pub enum Algorithms {
    /// Post-quantum hybrids, curve25519, NIST curves and SHA-2 only.
    Modern,
    /// Also SHA-1 key exchange and MACs, which most IOS 15 switches still need.
    #[default]
    Compatible,
    /// Also group 1 and CBC. Only for hardware with nothing better.
    Legacy,
}

impl Algorithms {
    /// What the interface calls it.
    pub fn label(self) -> &'static str {
        match self {
            Self::Modern => "Modern only",
            Self::Compatible => "Modern, then older ones",
            Self::Legacy => "Allow outdated ones",
        }
    }

    /// Everything PRISM offers, best first. The library's own lists differ between releases.
    pub(crate) fn preferred(self) -> Preferred {
        let mut kex = vec![
            kex::MLKEM768X25519_SHA256,
            kex::MLKEM768NISTP256_SHA256,
            kex::MLKEM1024NISTP384_SHA384,
            kex::CURVE25519,
            kex::CURVE25519_PRE_RFC_8731,
            kex::ECDH_SHA2_NISTP256,
            kex::ECDH_SHA2_NISTP384,
            kex::ECDH_SHA2_NISTP521,
            kex::DH_G16_SHA512,
            kex::DH_G14_SHA256,
            // Asking for a group takes longer and ends with one like those above.
            kex::DH_GEX_SHA256,
        ];
        let mut key = vec![
            Algorithm::Ed25519,
            Algorithm::Ecdsa { curve: EcdsaCurve::NistP256 },
            Algorithm::Ecdsa { curve: EcdsaCurve::NistP384 },
            Algorithm::Ecdsa { curve: EcdsaCurve::NistP521 },
            Algorithm::Rsa { hash: Some(HashAlg::Sha512) },
            Algorithm::Rsa { hash: Some(HashAlg::Sha256) },
        ];
        let mut cipher = vec![
            cipher::AES_256_GCM,
            cipher::CHACHA20_POLY1305,
            cipher::AES_128_GCM,
            cipher::AES_256_CTR,
            cipher::AES_192_CTR,
            cipher::AES_128_CTR,
        ];
        let mut mac =
            vec![mac::HMAC_SHA512_ETM, mac::HMAC_SHA256_ETM, mac::HMAC_SHA512, mac::HMAC_SHA256];
        if self >= Self::Compatible {
            kex.extend([kex::DH_G14_SHA1, kex::DH_GEX_SHA1]);
            key.push(Algorithm::Rsa { hash: None });
            mac.push(mac::HMAC_SHA1);
        }
        if self == Self::Legacy {
            kex.push(kex::DH_G1_SHA1);
            cipher.extend([cipher::AES_256_CBC, cipher::AES_128_CBC]);
        }
        // Not algorithms, but how a client says which extensions it knows.
        kex.extend([kex::EXTENSION_SUPPORT_AS_CLIENT, kex::EXTENSION_OPENSSH_STRICT_KEX_AS_CLIENT]);
        Preferred {
            kex: kex.into(),
            key: key.into(),
            cipher: cipher.into(),
            mac: mac.into(),
            ..Preferred::default()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum Posture {
    /// Recorded traffic stays private even against a future quantum computer.
    QuantumSafe,
    Modern,
    /// SHA-1, CBC or a small group was used.
    Weak,
}

/// What was actually negotiated.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Security {
    pub posture: Posture,
    pub kex: String,
    pub host_key: String,
    pub cipher: String,
    pub mac: String,
    pub fingerprint: String,
}

impl Security {
    fn new(names: &Names, fingerprint: String) -> Self {
        let kex = names.kex.as_ref().to_string();
        let cipher = names.client_cipher.as_ref().to_string();
        let aead = cipher.contains("gcm") || cipher.contains("poly1305");
        let mac = if aead {
            "built into the cipher".to_string()
        } else {
            names.client_mac.as_ref().to_string()
        };
        let host_key = names.key.to_string();
        let weak = kex.ends_with("sha1")
            || cipher.contains("cbc")
            || mac.contains("sha1")
            || host_key == "ssh-rsa";
        let quantum = kex.starts_with("mlkem") || kex.starts_with("sntrup");
        let posture = match (weak, quantum) {
            (true, _) => Posture::Weak,
            (_, true) => Posture::QuantumSafe,
            _ => Posture::Modern,
        };
        Self { posture, kex, host_key, cipher, mac, fingerprint }
    }
}

/// Host keys seen before. The first one is remembered; a different one is refused.
pub struct HostKeys {
    store: Arc<Store>,
}

impl HostKeys {
    pub fn new(store: Arc<Store>) -> Self {
        Self { store }
    }

    fn check(&self, endpoint: &str, algorithm: &str, fingerprint: &str) -> Result<()> {
        let known: Option<String> = self.store.with(|c| {
            Ok(c.prepare_cached("SELECT fingerprint FROM host_keys WHERE endpoint = ?1")?
                .query_row([endpoint], |r| r.get(0))
                .optional()?)
        })?;
        match known {
            Some(known) if known == fingerprint => Ok(()),
            Some(known) => Err(Error::new(
                Code::HostKeyChanged,
                "This device's identity has changed since PRISM last connected.",
            )
            .hint("That is expected after a replacement or a new key pair. If neither happened, something may be intercepting the connection. Check the fingerprint on the console before you accept it.")
            .detail(format!("known {known}, now {fingerprint}"))),
            None => {
                self.remember(endpoint, algorithm, fingerprint, None)
            }
        }
    }

    fn remember(
        &self,
        endpoint: &str,
        algorithm: &str,
        fingerprint: &str,
        by: Option<&str>,
    ) -> Result<()> {
        self.store.with(|c| {
            c.execute(
                "INSERT OR REPLACE INTO host_keys(endpoint, algorithm, fingerprint, first_seen, approved_by) VALUES (?1,?2,?3,?4,?5)",
                params![endpoint, algorithm, fingerprint, Moment::now(), by],
            )?;
            Ok(())
        })
    }

    /// Forget a key, so the next connection remembers the new one.
    pub fn forget(&self, endpoint: &str) -> Result<()> {
        self.store.with(|c| {
            c.execute("DELETE FROM host_keys WHERE endpoint = ?1", [endpoint])?;
            Ok(())
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Endpoint {
    pub host: String,
    pub port: u16,
}

impl std::fmt::Display for Endpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        if self.host.contains(':') {
            write!(f, "[{}]:{}", self.host, self.port)
        } else {
            write!(f, "{}:{}", self.host, self.port)
        }
    }
}

/// Who to log in as. Dropped secrets are wiped from memory.
#[derive(Clone)]
pub struct Login {
    pub username: String,
    pub password: Secret,
    pub enable: Option<Secret>,
    pub private_key: Option<Secret>,
}

impl std::fmt::Debug for Login {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_struct("Login").field("username", &self.username).finish_non_exhaustive()
    }
}

#[derive(Default)]
struct Handshake {
    names: Option<Security>,
    fingerprint: String,
    refused: Option<Error>,
}

struct Handler {
    keys: Arc<HostKeys>,
    endpoint: String,
    seen: Arc<Mutex<Handshake>>,
}

impl client::Handler for Handler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let key = key.public_key();
        let fingerprint = key.fingerprint(HashAlg::Sha256).to_string();
        let verdict = self.keys.check(&self.endpoint, key.algorithm().as_ref(), &fingerprint);
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        seen.fingerprint = fingerprint;
        seen.refused = verdict.err();
        Ok(seen.refused.is_none())
    }

    async fn kex_done(
        &mut self,
        _: Option<&[u8]>,
        names: &Names,
        _: &mut client::Session,
    ) -> Result<(), Self::Error> {
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        seen.names = Some(Security::new(names, seen.fingerprint.clone()));
        Ok(())
    }
}

/// An authenticated connection. IOS serves a single channel on each and hangs up when that
/// one closes, so whoever opens the terminal takes the whole connection.
pub struct Connection {
    handle: client::Handle<Handler>,
    pub security: Security,
    pub endpoint: Endpoint,
    pub user: String,
}

/// The one terminal of a connection.
pub struct Shell {
    pub channel: Channel<Msg>,
    pub connection: Connection,
}

fn explain(e: russh::Error, endpoint: &Endpoint, tier: Algorithms) -> Error {
    match e {
        russh::Error::NoCommonAlgo { kind, theirs, .. } => {
            let needed = [Algorithms::Compatible, Algorithms::Legacy].into_iter().find(|t| {
                let p = t.preferred();
                let offers: Vec<String> = p
                    .kex
                    .iter()
                    .map(|k| k.as_ref().to_string())
                    .chain(p.cipher.iter().map(|c| c.as_ref().to_string()))
                    .chain(p.mac.iter().map(|m| m.as_ref().to_string()))
                    .chain(p.key.iter().map(ToString::to_string))
                    .collect();
                *t > tier && theirs.iter().any(|a| offers.contains(a))
            });
            let mut e = Error::new(
                Code::Algorithms,
                "This device only offers SSH algorithms that PRISM is set to refuse.",
            )
            .detail(format!("{kind:?}: the device offers {}", theirs.join(", ")));
            if let Some(t) = needed {
                e = e.hint(format!(
                    "Set the SSH algorithms of this device to \"{}\", and plan a software upgrade.",
                    t.label()
                ));
            }
            e
        }
        russh::Error::Disconnect | russh::Error::HUP => Error::new(
            Code::Unreachable,
            format!("{endpoint} closed the connection."),
        )
        .hint(
            "All of its VTY lines may be in use, or an access list may be blocking this computer.",
        ),
        russh::Error::ConnectionTimeout
        | russh::Error::InactivityTimeout
        | russh::Error::KeepaliveTimeout => {
            Error::new(Code::Timeout, format!("{endpoint} stopped answering."))
        }
        e => Error::new(Code::Unreachable, format!("The SSH session with {endpoint} failed."))
            .detail(e),
    }
}

async fn dial(endpoint: &Endpoint, limit: Duration) -> Result<TcpStream> {
    let attempt = timeout(limit, TcpStream::connect((endpoint.host.as_str(), endpoint.port))).await;
    let stream = attempt
        .map_err(|_| {
            Error::new(Code::Timeout, format!("{endpoint} did not answer within {} seconds.", limit.as_secs()))
                .hint("Check that the address is right and that this computer can reach the management network. A VPN may be needed.")
        })?
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::ConnectionRefused => {
                Error::new(Code::Unreachable, format!("{endpoint} refused the connection."))
                    .hint("The device is up but SSH is not listening on this port.")
            }
            _ if e.to_string().contains("lookup") || e.raw_os_error() == Some(11001) => {
                Error::new(Code::Unreachable, format!("The name {} could not be resolved.", endpoint.host))
            }
            _ => Error::new(Code::Unreachable, format!("{endpoint} could not be reached.")).detail(e),
        })?;
    let _ = stream.set_nodelay(true);
    Ok(stream)
}

impl Connection {
    pub async fn open(
        endpoint: &Endpoint,
        login: &Login,
        tier: Algorithms,
        keys: Arc<HostKeys>,
        limit: Duration,
    ) -> Result<Self> {
        let stream = dial(endpoint, limit).await?;
        let mut config = client::Config::default();
        config.client_id = russh::SshId::Standard(Cow::Borrowed("SSH-2.0-PRISM"));
        config.preferred = tier.preferred();
        config.inactivity_timeout = None;
        config.keepalive_interval = Some(Duration::from_secs(20));
        config.keepalive_max = 3;
        config.nodelay = true;
        // Cisco refuses a request for more than 4096 bits, and an old switch takes long
        // even for that.
        config.gex = GexParams::new(2048, 2048, 4096).map_err(Error::internal)?;
        let config = Arc::new(config);
        let seen = Arc::new(Mutex::new(Handshake::default()));
        let handler = Handler { keys, endpoint: endpoint.to_string(), seen: seen.clone() };
        let handshake = timeout(limit, client::connect_stream(config, stream, handler))
            .await
            .map_err(|_| {
                Error::new(
                    Code::Timeout,
                    format!("{endpoint} accepted the connection but did not start SSH."),
                )
            })?;
        let refused = seen.lock().unwrap_or_else(PoisonError::into_inner).refused.take();
        if let Some(e) = refused {
            return Err(e);
        }
        let mut handle = handshake.map_err(|e| explain(e, endpoint, tier))?;
        timeout(limit * 3, authenticate(&mut handle, login, endpoint, tier)).await.map_err(
            |_| Error::new(Code::Timeout, format!("{endpoint} did not finish the login.")),
        )??;
        let security = seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .names
            .take()
            .ok_or_else(|| Error::internal("key exchange finished without a result"))?;
        let (endpoint, user) = (endpoint.clone(), login.username.clone());
        Ok(Self { handle, security, endpoint, user })
    }

    /// Open the terminal.
    pub async fn shell(self, cols: u32, rows: u32) -> Result<Shell> {
        let fail = |e: russh::Error| explain(e, &self.endpoint, Algorithms::Legacy);
        let channel = self.handle.channel_open_session().await.map_err(fail)?;
        channel.request_pty(false, "xterm-256color", cols, rows, 0, 0, &[]).await.map_err(fail)?;
        channel.request_shell(true).await.map_err(fail)?;
        Ok(Shell { channel, connection: self })
    }

    /// Open the terminal and get it ready to run commands.
    pub async fn cli(self, login: &Login, limit: Duration) -> Result<Cli> {
        Cli::start(self.shell(511, 200).await?, login, limit).await
    }

    pub async fn close(&self) {
        let _ = self.handle.disconnect(russh::Disconnect::ByApplication, "", "en").await;
    }
}

async fn authenticate(
    handle: &mut client::Handle<Handler>,
    login: &Login,
    endpoint: &Endpoint,
    tier: Algorithms,
) -> Result<()> {
    let fail = |e: russh::Error| match e {
        russh::Error::Disconnect | russh::Error::SendError | russh::Error::RecvError => {
            rejected(login)
        }
        e => explain(e, endpoint, tier),
    };
    if let Some(pem) = &login.private_key {
        let pass = (!login.password.is_empty()).then(|| login.password.as_str());
        let key = decode_secret_key(pem, pass)
            .map_err(|e| Error::invalid("The private key could not be read.").detail(e))?;
        let hash = handle.best_supported_rsa_hash().await.map_err(fail)?.flatten();
        let key = PrivateKeyWithHashAlg::new(Arc::new(key), hash);
        if handle.authenticate_publickey(&login.username, key).await.map_err(fail)?.success() {
            return Ok(());
        }
        return Err(rejected(login));
    }
    // Ask what the device takes. Entering a wrong password one way and then the other would
    // count as two failures, and accounts get locked for those.
    let methods = match handle.authenticate_none(&login.username).await.map_err(fail)? {
        client::AuthResult::Success => return Ok(()),
        client::AuthResult::Failure { remaining_methods, .. } => remaining_methods,
    };
    if methods.contains(&MethodKind::Password) {
        let attempt = handle.authenticate_password(&login.username, login.password.as_str());
        let accepted = attempt.await.map_err(fail)?.success();
        return if accepted { Ok(()) } else { Err(rejected(login)) };
    }
    if !methods.contains(&MethodKind::KeyboardInteractive) {
        return Err(Error::new(Code::AuthFailed, "The device does not take passwords.")
            .hint("Use a credential with a private key."));
    }
    let mut answer = handle
        .authenticate_keyboard_interactive_start(&login.username, None::<String>)
        .await
        .map_err(fail)?;
    let mut typed = None;
    for _ in 0..4 {
        match answer {
            KeyboardInteractiveAuthResponse::Success => return Ok(()),
            KeyboardInteractiveAuthResponse::Failure { .. } => return Err(rejected(login)),
            KeyboardInteractiveAuthResponse::InfoRequest { prompts, .. } => {
                let replies = answers(&prompts, login, &mut typed)?;
                answer = handle
                    .authenticate_keyboard_interactive_respond(replies)
                    .await
                    .map_err(fail)?;
            }
        }
    }
    Err(rejected(login))
}

/// What to type at these prompts. The password is typed only once: again, it would count as
/// another failure, and as a one-time code it would be wrong.
fn answers(
    prompts: &[client::Prompt],
    login: &Login,
    typed: &mut Option<String>,
) -> Result<Vec<String>> {
    let answer = |p: &client::Prompt| {
        let question = clean_text(&p.prompt, 80);
        match typed {
            None if p.echo => Ok(login.username.clone()),
            None => {
                *typed = Some(question);
                Ok(login.password.to_string())
            }
            Some(first) if *first == question => Err(rejected(login)),
            Some(_) => Err(Error::new(
                Code::AuthFailed,
                format!("The device asks for more than a password: \"{question}\"."),
            )
            .hint("PRISM cannot answer that. Use an account that only needs a password or a key.")),
        }
    };
    prompts.iter().map(answer).collect()
}

fn rejected(login: &Login) -> Error {
    Error::new(Code::AuthFailed, format!("The device rejected the login for \"{}\".", login.username))
        .hint("Check the credential. If it uses TACACS+ or RADIUS, the server may be down and only a local account will work.")
}

static PROMPT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?<host>[A-Za-z0-9][\w.\-:/@+]{0,80}?)(?<mode>\([^)]{1,60}\))?(?<level>[>#]) ?$")
        .expect("static pattern is valid")
});
static ANSI: LazyLock<regex::bytes::Regex> = LazyLock::new(|| {
    regex::bytes::Regex::new(r"\x1b(\[[0-9;?]*[A-Za-z]|[=>]|\][^\x07]*\x07)")
        .expect("static pattern is valid")
});
/// What a device asks before it goes on: `[confirm]`, `[yes/no]:`, `(y/n)?  [n]` or
/// `Destination filename [startup-config]?`.
static QUESTION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(\[(confirm|yes|no|yes/no|y/n|y|n)\]\s*:?|\]\s*[:?]|\?|\((yes/no|y/n)\)\s*:?|password:)\s*$")
        .expect("static pattern is valid")
});
/// How long something must stand there before it is taken for a question. It could also be
/// half a line.
const PAUSE: Duration = Duration::from_secs(2);

/// The questions PRISM says yes to, and the commands that ask them. Nobody can plan to remove a
/// user, but the way back from adding one does it, and that was approved along with the plan.
const SURE: [(&str, &str); 1] = [("no username ", "Do you want to continue? [confirm]")];
const MORE: [&str; 2] = ["--More--", "<--- More --->"];

fn find(all: &[u8], part: &[u8]) -> Option<usize> {
    all.windows(part.len()).position(|w| w == part)
}

/// Whether a prompt that says `seen` is of the device called `known`. IOS shortens a long name
/// in its prompt, and more so in configuration mode.
fn same_name(seen: &str, known: &str) -> bool {
    const KEPT: usize = 10;
    seen == known
        || seen.len().min(known.len()) >= KEPT
            && (known.starts_with(seen) || seen.starts_with(known))
}

/// A line the way it looks once the terminal is done with it: `\r` goes back to its start and
/// a backspace one place to the left, and what follows is written over what was there.
fn settled(line: &str) -> Cow<'_, str> {
    let line = line.trim_end_matches('\r');
    if !line.contains(['\r', '\x08']) {
        return Cow::Borrowed(line);
    }
    let (mut out, mut at) = (Vec::new(), 0usize);
    for c in line.chars() {
        match c {
            '\r' => at = 0,
            '\x08' => at = at.saturating_sub(1),
            c => {
                if at < out.len() {
                    out[at] = c;
                } else {
                    out.push(c);
                }
                at += 1;
            }
        }
    }
    Cow::Owned(out.into_iter().collect::<String>().trim_end().to_string())
}

/// A command line that is ready for scripts: no paging, privileged, prompt known.
pub struct Cli {
    shell: Shell,
    /// Output since the last command. As bytes, because a character can arrive in two pieces.
    buf: Vec<u8>,
    host: String,
    /// `(config-if)` and friends; empty in exec mode.
    pub mode: String,
    pub privileged: bool,
    limit: Duration,
    marks: u32,
    /// The end of a question that the command now running may ask.
    sure: Option<&'static str>,
}

/// The device did not do what a configuration line asked.
#[derive(Debug, Clone)]
pub struct Refused {
    pub index: usize,
    pub command: String,
    pub answer: String,
}

impl Cli {
    async fn start(shell: Shell, login: &Login, limit: Duration) -> Result<Self> {
        let mut cli = Self {
            shell,
            buf: Vec::new(),
            host: String::new(),
            mode: String::new(),
            privileged: false,
            limit,
            marks: 0,
            sure: None,
        };
        cli.until_prompt().await?;
        if !cli.privileged
            && let Some(secret) = &login.enable
        {
            let asks = |line: &str| line.trim_end().ends_with(':');
            cli.buf.clear();
            cli.send("enable").await?;
            cli.until(|_, line| asks(line) || PROMPT.is_match(line)).await?;
            if asks(&cli.last_line()) {
                cli.buf.clear();
                cli.send(secret).await?;
                // A wrong secret is asked for again, or leads back to `>`.
                cli.until(|_, line| asks(line) || PROMPT.is_match(line)).await?;
            }
            if !cli.read_prompt() || !cli.privileged {
                return Err(Error::new(
                    Code::AuthFailed,
                    "The device did not accept the enable secret.",
                ));
            }
        }
        cli.run("terminal length 0").await?;
        cli.run("terminal width 511").await?;
        Ok(cli)
    }

    pub fn security(&self) -> &Security {
        &self.shell.connection.security
    }

    pub fn user(&self) -> &str {
        &self.shell.connection.user
    }

    pub async fn close(&self) {
        self.shell.connection.close().await;
    }

    async fn write(&mut self, bytes: Vec<u8>) -> Result<()> {
        self.shell
            .channel
            .data_bytes(bytes)
            .await
            .map_err(|e| Error::new(Code::Unreachable, "The connection was lost.").detail(e))
    }

    async fn send(&mut self, line: &str) -> Result<()> {
        self.write(format!("{line}\n").into_bytes()).await
    }

    /// Where the unfinished last line starts.
    fn last_start(&self) -> usize {
        self.buf.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1)
    }

    fn last_line(&self) -> String {
        let line = String::from_utf8_lossy(&self.buf[self.last_start()..]);
        // With only the line feed missing, it is finished.
        if line.ends_with('\r') { String::new() } else { settled(&line).into_owned() }
    }

    /// Read until `done` accepts what is there, given all of it and the unfinished last line.
    async fn until(&mut self, done: impl Fn(&[u8], &str) -> bool) -> Result<()> {
        let mut deadline = Instant::now() + self.limit;
        loop {
            let (start, last) = (self.last_start(), self.last_line());
            let mut asked = false;
            if let Some(at) = MORE.iter().find_map(|m| find(&self.buf[start..], m.as_bytes())) {
                self.buf.truncate(start + at);
                self.write(b" ".to_vec()).await?;
            } else if self.sure.take_if(|q| last.trim_end().ends_with(*q)).is_some() {
                self.write(b"\n".to_vec()).await?;
            } else if done(&self.buf, &last) {
                return Ok(());
            } else {
                asked = QUESTION.is_match(&last);
            }
            let patience = if asked { deadline.min(Instant::now() + PAUSE) } else { deadline };
            let next = tokio::time::timeout_at(patience, self.shell.channel.wait()).await;
            let message = match next {
                Ok(message) => message,
                Err(_) if asked => {
                    let question = last.trim();
                    return Err(Error::new(
                        Code::Refused,
                        format!("The device asks \"{question}\", and PRISM does not answer that."),
                    )
                    .hint("Enter the command in a terminal instead."));
                }
                Err(_) => {
                    return Err(Error::new(
                        Code::Timeout,
                        format!(
                            "The device did not finish answering within {} seconds.",
                            self.limit.as_secs()
                        ),
                    )
                    .detail(last.chars().take(120).collect::<String>()));
                }
            };
            match message {
                Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. }) => {
                    take(&mut self.buf, &data);
                    // The limit is on silence, so a long configuration can take its time.
                    deadline = Instant::now() + self.limit;
                }
                Some(ChannelMsg::Eof | ChannelMsg::Close) | None => {
                    return Err(Error::new(Code::Unreachable, "The device closed the session."));
                }
                Some(_) => {}
            }
        }
    }

    async fn until_prompt(&mut self) -> Result<()> {
        let host = self.host.clone();
        let of_device = |c: regex::Captures| host.is_empty() || same_name(&c["host"], &host);
        self.until(|_, line| PROMPT.captures(line).is_some_and(of_device)).await?;
        self.read_prompt();
        Ok(())
    }

    /// Note what the prompt says. `false` when there is none.
    fn read_prompt(&mut self) -> bool {
        let line = self.last_line();
        let Some(c) = PROMPT.captures(&line) else { return false };
        // In configuration mode a long name is cut shorter than it needs to be.
        if self.host.len() < c["host"].len() || !same_name(&c["host"], &self.host) {
            self.host = c["host"].to_string();
        }
        self.mode = c.name("mode").map_or(String::new(), |m| m.as_str().to_string());
        self.privileged = &c["level"] == "#";
        true
    }

    /// Run one line and return its output, without the echo and the prompt.
    pub async fn run(&mut self, command: &str) -> Result<String> {
        if command.contains(['\n', '\r', '\x03', '\x1a']) {
            return Err(Error::invalid("A command must be a single line."));
        }
        self.buf.clear();
        // The prompt follows a new name at once, and `no hostname` leaves it to the device.
        let mut words = command.split_whitespace().skip_while(|w| ["no", "default"].contains(w));
        if words.next().is_some_and(|w| ["hostname", "switchname"].contains(&w)) {
            self.host.clear();
        }
        self.send(command).await?;
        self.until_prompt().await?;
        let text = String::from_utf8_lossy(&self.buf[..self.last_start()]);
        let mut lines: Vec<Cow<str>> = text.split_terminator('\n').map(settled).collect();
        // Some releases redraw the line while echoing, so match the end of it.
        if lines.first().is_some_and(|l| l.trim_end().ends_with(command.trim_end())) {
            lines.remove(0);
        }
        let mut out = lines.join("\n");
        if !out.is_empty() {
            out.push('\n');
        }
        Ok(out)
    }

    /// Get back to a plain prompt, whatever the device is busy with. Output that is still on
    /// its way must not be taken for the next answer, so this waits for a line of its own.
    pub async fn regain(&mut self) -> Result<()> {
        self.marks += 1;
        let mark = format!("!prism-{}", self.marks);
        self.buf.clear();
        // Ctrl-C says no to a question, ends paging and leaves configuration mode.
        self.write(vec![0x03]).await?;
        self.send(&mark).await?;
        self.until(|all, line| PROMPT.is_match(line) && find(all, mark.as_bytes()).is_some())
            .await?;
        self.read_prompt();
        self.leave_config().await
    }

    pub async fn enter_config(&mut self) -> Result<()> {
        let answer = self.run("configure terminal").await?;
        if self.mode.starts_with("(config") {
            return Ok(());
        }
        Err(Error::new(Code::Denied, "The device did not allow configuration mode.")
            .hint("This account may be read-only. Use a credential that can configure.")
            .detail(answer.trim()))
    }

    /// Enter configuration lines one at a time, checking the answer to each and where it
    /// went. Lines of a section are indented, and `exit` ends one.
    pub async fn configure(&mut self, commands: &[String]) -> Result<Result<(), Refused>> {
        for (index, command) in commands.iter().enumerate() {
            let refused =
                |answer: &str| Refused { index, command: command.clone(), answer: answer.into() };
            // Some sections have prompts of their own, such as `(dhcp-config)`.
            if self.mode.is_empty() {
                return Ok(Err(refused("The device left configuration mode unexpectedly.")));
            }
            let inside = command.starts_with(' ');
            let leaves = command.trim() == "exit";
            if self.is_global() && leaves {
                // There is nothing to leave but configuration mode itself.
                continue;
            }
            if self.is_global() && inside {
                return Ok(Err(refused("The device did not open the section this line is for.")));
            }
            self.sure = SURE.iter().find(|(c, _)| command.starts_with(c)).map(|(_, q)| *q);
            let answer = self.run(command).await;
            self.sure = None;
            let answer = match answer {
                Ok(answer) => answer,
                // It wants an answer first, so nothing has happened yet.
                Err(e) if e.code == Code::Refused => {
                    self.regain().await?;
                    return Ok(Err(refused(&e.message)));
                }
                Err(e) => return Err(e),
            };
            if let Some(refusal) = prism_core::cli::refusal(&answer) {
                return Ok(Err(refused(refusal.message())));
            }
            if self.is_global() && inside && !leaves {
                return Ok(Err(refused(
                    "The device took this line for itself, not for the section it is in.",
                )));
            }
        }
        Ok(Ok(()))
    }

    fn is_global(&self) -> bool {
        self.mode == "(config)"
    }

    pub async fn leave_config(&mut self) -> Result<()> {
        if !self.mode.is_empty() {
            self.run("end").await?;
        }
        Ok(())
    }
}

/// Add what arrived, without the sequences that move a cursor or set a color.
fn take(buf: &mut Vec<u8>, data: &[u8]) {
    // One can arrive in two pieces.
    let from = buf.len().saturating_sub(256);
    buf.extend_from_slice(data);
    if let Some(at) = buf[from..].iter().position(|b| *b == 0x1b) {
        let plain = ANSI.replace_all(&buf[from + at..], &b""[..]).into_owned();
        buf.truncate(from + at);
        buf.extend(plain);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use prism_lab::{Lab, Options, estate};
    use zeroize::Zeroizing;

    fn login(password: &str, enable: Option<&str>) -> Login {
        Login {
            username: estate::USERNAME.into(),
            password: Zeroizing::new(password.into()),
            enable: enable.map(|e| Zeroizing::new(e.into())),
            private_key: None,
        }
    }

    async fn open(
        lab: &Lab,
        keys: &Arc<HostKeys>,
        host: &str,
        tier: Algorithms,
        password: &str,
    ) -> Result<Connection> {
        let at = lab.host(host).unwrap().endpoint;
        let ep = Endpoint { host: at.ip().to_string(), port: at.port() };
        Connection::open(&ep, &login(password, None), tier, keys.clone(), Duration::from_secs(10))
            .await
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn talks_to_every_kind_of_device_and_explains_every_failure() {
        let lab = Lab::start(Options::default()).await.unwrap();
        let keys = Arc::new(HostKeys::new(Arc::new(Store::memory().unwrap())));
        let good = estate::PASSWORD;

        let c = open(&lab, &keys, "HQ-DSW01", Algorithms::Modern, good).await.unwrap();
        assert_eq!(c.security.posture, Posture::QuantumSafe, "{:?}", c.security);
        let mut cli = c.cli(&login(good, None), Duration::from_secs(10)).await.unwrap();
        let version = cli.run("show version").await.unwrap();
        assert!(
            version.starts_with("Cisco IOS XE Software"),
            "echo and prompt are stripped: {version:.80}"
        );
        assert!(version.trim_end().ends_with("0x102"));
        assert!(cli.run("show running-config").await.unwrap().trim_end().ends_with("end"));

        cli.enter_config().await.unwrap();
        let refused = cli
            .configure(&["interface Loopback9".into(), "bogus command".into()])
            .await
            .unwrap()
            .unwrap_err();
        assert_eq!((refused.index, refused.answer.contains("Invalid input")), (1, true));

        // The device leaves the section for a line it takes for itself. Whatever follows would
        // land in the wrong place, so that is the end of it.
        let astray = ["interface Loopback9", " description X", " ntp server 10.9.9.9", " shutdown"];
        let refused = cli.configure(&astray.map(String::from)).await.unwrap().unwrap_err();
        assert_eq!((refused.index, refused.answer.contains("for itself")), (2, true));
        let lost = [" description Y".to_string()];
        assert!(cli.configure(&lost).await.unwrap().is_err(), "no section is open");
        // One `exit` too many must not end configuration mode.
        let fine = ["exit", "hostname NEW", "no hostname", "hostname HQ-DSW01", "exit"];
        cli.configure(&fine.map(String::from)).await.unwrap().unwrap();
        assert_eq!(cli.mode, "(config)");
        cli.leave_config().await.unwrap();
        assert!(cli.mode.is_empty());
        assert!(cli.run("show clock\nreload").await.is_err(), "no smuggling of extra lines");

        let code = |r: Result<Connection>| r.err().map(|e| e.code);
        assert_eq!(
            code(open(&lab, &keys, "HQ-ASW01", Algorithms::Modern, "wrong").await),
            Some(Code::AuthFailed)
        );
        assert_eq!(
            code(open(&lab, &keys, "AUS-ASW02", Algorithms::Modern, good).await),
            Some(Code::Unreachable)
        );

        let old = open(&lab, &keys, "DC-NSW04", Algorithms::Compatible, good).await.err().unwrap();
        assert_eq!(old.code, Code::Algorithms);
        assert!(old.hint.unwrap().contains("\"Allow outdated ones\""));
        let c = open(&lab, &keys, "DC-NSW04", Algorithms::Legacy, good).await.unwrap();
        assert_eq!(c.security.posture, Posture::Weak);

        // Keyboard-interactive only, and an enable secret on top.
        let enable = async |secret: Option<&str>| {
            let c = open(&lab, &keys, "HQ-ASW08", Algorithms::Modern, good).await.unwrap();
            c.cli(&login(good, secret), Duration::from_secs(10)).await.map(|c| c.privileged)
        };
        assert!(!enable(None).await.unwrap());
        assert_eq!(enable(Some("nope")).await.unwrap_err().code, Code::AuthFailed);
        assert!(enable(Some(estate::ENABLE)).await.unwrap());
    }

    async fn cli(lab: &Lab, host: &str) -> Cli {
        let keys = Arc::new(HostKeys::new(Arc::new(Store::memory().unwrap())));
        let c = open(lab, &keys, host, Algorithms::Modern, estate::PASSWORD).await.unwrap();
        c.cli(&login(estate::PASSWORD, None), Duration::from_secs(10)).await.unwrap()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn one_connection_has_one_terminal_and_ends_with_it() {
        let lab = Lab::start(Options::default()).await.unwrap();
        let first = cli(&lab, "HQ-DSW01").await.shell;
        let handle = &first.connection.handle;
        // This is what a real switch does. PRISM must never depend on anything else.
        assert!(handle.channel_open_session().await.is_err(), "IOS has no second terminal");
        first.channel.close().await.unwrap();
        for _ in 0..100 {
            if handle.is_closed() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("the device hangs up after its terminal");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_old_switch_that_only_negotiates_groups_can_be_reached() {
        let lab = Lab::start(Options::default()).await.unwrap();
        let old = cli(&lab, "PLT-ASW03").await;
        assert_eq!(old.security().kex, "diffie-hellman-group-exchange-sha256");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_wrong_password_counts_once() {
        let lab = Lab::start(Options::default()).await.unwrap();
        let keys = Arc::new(HostKeys::new(Arc::new(Store::memory().unwrap())));
        let wrong = open(&lab, &keys, "HQ-ASW01", Algorithms::Modern, "wrong").await;
        assert_eq!(wrong.err().map(|e| e.code), Some(Code::AuthFailed));
        let failures = &lab.host("HQ-ASW01").unwrap().device.rejected;
        assert_eq!(failures.load(std::sync::atomic::Ordering::Relaxed), 1);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn questions_are_not_answered_and_do_not_block_the_session() {
        let lab = Lab::start(Options::default()).await.unwrap();
        let mut cli = cli(&lab, "HQ-ASW01").await;
        let before = lab.host("HQ-ASW01").unwrap().device.running();
        cli.enter_config().await.unwrap();
        let commands = ["no crypto pki trustpoint TP-self-signed-1", "hostname NEVER"];
        let refused = cli.configure(&commands.map(String::from)).await.unwrap().unwrap_err();
        assert_eq!(refused.index, 0);
        assert!(refused.answer.contains("Are you sure you want to do this?"), "{}", refused.answer);
        assert_eq!(cli.mode, "", "back at a plain prompt");
        assert!(cli.run("show clock").await.unwrap().contains("UTC"));
        assert_eq!(lab.host("HQ-ASW01").unwrap().device.running(), before);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn only_the_way_back_of_a_new_user_is_confirmed() {
        let lab = Lab::start(Options::default()).await.unwrap();
        let mut cli = cli(&lab, "HQ-ASW01").await;
        let before = lab.host("HQ-ASW01").unwrap().device.running();
        cli.enter_config().await.unwrap();
        let there = ["username ann privilege 15 secret 9 $9$x"].map(String::from);
        cli.configure(&there).await.unwrap().unwrap();
        // Entered as anything but a step of a plan, it stays a question.
        let e = cli.run("no username ann").await.unwrap_err();
        assert_eq!(e.code, Code::Refused);
        cli.regain().await.unwrap();
        cli.enter_config().await.unwrap();
        let start = Instant::now();
        let back = ["no username ann", "ntp server 10.9.9.9"].map(String::from);
        cli.configure(&back).await.unwrap().unwrap();
        assert!(start.elapsed() < PAUSE, "an expected question needs no pause");
        let now = lab.host("HQ-ASW01").unwrap().device.running();
        assert!(!now.has_global("username ann") && now.has_global("ntp server 10.9.9.9"));
        assert_eq!(before.diff(&now).added, 1);

        // Where nobody asks, no answer is left for the next question.
        let mut nexus = self::cli(&lab, "DC-NSW01").await;
        nexus.enter_config().await.unwrap();
        nexus.configure(&back[..1]).await.unwrap().unwrap();
        assert_eq!(nexus.sure, None);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn late_output_is_not_taken_for_the_next_answer() {
        let slow = Options { latency: Duration::from_millis(400), ..Options::default() };
        let lab = Lab::start(slow).await.unwrap();
        let mut cli = cli(&lab, "HQ-ASW01").await;
        cli.limit = Duration::from_millis(50);
        cli.enter_config().await.unwrap_err();
        cli.limit = Duration::from_secs(10);
        cli.regain().await.unwrap();
        assert_eq!((cli.mode.as_str(), cli.privileged), ("", true));
        let clock = cli.run("show clock").await.unwrap();
        assert!(clock.contains("UTC") && clock.lines().count() == 1, "{clock:?}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_long_name_is_recognized_when_the_prompt_shortens_it() {
        let lab = Lab::start(Options::default()).await.unwrap();
        let mut cli = cli(&lab, "HQ-ASW01").await;
        cli.enter_config().await.unwrap();
        let name = "NYC-HQ-FLOOR03-IDF2-ACCESS01";
        cli.configure(&[format!("hostname {name}")]).await.unwrap().unwrap();
        assert!(name.starts_with(&cli.host) && cli.host.len() < name.len(), "{}", cli.host);
        let section = ["interface Loopback9", " description X", "exit", "ntp server 10.9.9.9"];
        cli.configure(&section.map(String::from)).await.unwrap().unwrap();
        cli.leave_config().await.unwrap();
        assert_eq!(cli.host, name);
        cli.enter_config().await.unwrap();
        assert_eq!((cli.mode.as_str(), cli.host.as_str()), ("(config)", name));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_device_that_insists_on_pages_is_read_all_the_same() {
        let lab = Lab::start(Options::default()).await.unwrap();
        let mut cli = cli(&lab, "HQ-ASW01").await;
        let whole = cli.run("show running-config").await.unwrap();
        cli.run("terminal length 24").await.unwrap();
        assert_eq!(cli.run("show running-config").await.unwrap(), whole);
    }

    #[test]
    fn a_password_is_typed_once_and_never_as_a_code() {
        let login = Login {
            username: "ops".into(),
            password: Zeroizing::new("s3cret".into()),
            enable: None,
            private_key: None,
        };
        let ask = |text: &str, echo: bool| client::Prompt { prompt: text.into(), echo };
        let mut typed = None;
        let mut say = |prompts: &[client::Prompt]| answers(prompts, &login, &mut typed);
        let both = [ask("Username: ", true), ask("Password: ", false)];
        assert_eq!(say(&both).unwrap(), ["ops", "s3cret"]);
        assert_eq!(say(&[]).unwrap(), [""; 0], "some have nothing more to ask");
        for (prompt, echo, said) in [
            ("Password: ", false, "rejected the login"),
            ("Enter PASSCODE: ", false, "more than a password: \"Enter PASSCODE:\""),
            ("Challenge 4711: ", true, "more than a password"),
        ] {
            let e = say(&[ask(prompt, echo)]).unwrap_err();
            assert!(e.code == Code::AuthFailed && e.message.contains(said), "{e:?}");
        }
    }

    #[test]
    fn text_is_the_same_however_it_arrives() {
        let raw = "\x1b[2J\x1b[1;1Hinterface Vlan1\r\n description Büro \x1b[7m4\x1b[0m\r\nend"
            .as_bytes();
        for cut in 0..=raw.len() {
            let mut buf = Vec::new();
            for part in [&raw[..cut], &raw[cut..]] {
                take(&mut buf, part);
            }
            let text = String::from_utf8(buf).unwrap();
            assert_eq!(text, "interface Vlan1\r\n description Büro 4\r\nend", "cut at {cut}");
        }
    }

    #[test]
    fn lines_look_like_they_do_on_a_terminal() {
        for (raw, seen) in [
            ("interface Vlan1\r", "interface Vlan1"),
            (" \r          \r shutdown", " shutdown"),
            (
                " \x08\x08\x08\x08         \x08\x08\x08\x08\x08\x08\x08\x08\x08\x08ip routing",
                "ip routing",
            ),
            ("SW1#show ver\rSW1#show version", "SW1#show version"),
            ("[#    ] 10%\r[###  ] 60%", "[###  ] 60%"),
        ] {
            assert_eq!(settled(raw), seen, "{raw:?}");
        }
    }

    #[test]
    fn a_question_is_told_from_ordinary_output() {
        for q in [
            "Proceed with reload? [confirm]",
            "Overwrite the previous NVRAM configuration?[confirm]",
            "Are you sure you want to do this? [yes/no]: ",
            "Destination filename [startup-config]? ",
            "How many bits in the modulus [512]: ",
            "Do you want to continue (y/n)?  [n] ",
            "Password: ",
        ] {
            assert!(QUESTION.is_match(q), "{q}");
        }
        for l in
            ["Building configuration...", "[OK]", "[####   ] 40%", " description why", "SW1#", ""]
        {
            assert!(!QUESTION.is_match(l), "{l}");
        }
    }

    #[test]
    fn a_shortened_name_is_not_mistaken_for_a_neighbor() {
        assert!(same_name("NYC-HQ-FLOOR03-IDF2-", "NYC-HQ-FLOOR03-IDF2-ACCESS01"));
        assert!(same_name("HQ-ASW01", "HQ-ASW01"));
        assert!(!same_name("HQ-ASW0", "HQ-ASW01"), "too short to have been cut");
        assert!(!same_name("NYC-HQ-FLOOR04", "NYC-HQ-FLOOR03-IDF2-ACCESS01"));
    }

    #[tokio::test]
    async fn a_different_host_key_is_refused_until_it_is_accepted() {
        let keys = HostKeys::new(Arc::new(Store::memory().unwrap()));
        keys.check("10.0.0.1:22", "ssh-ed25519", "SHA256:aaa").unwrap();
        keys.check("10.0.0.1:22", "ssh-ed25519", "SHA256:aaa").unwrap();
        let e = keys.check("10.0.0.1:22", "ssh-ed25519", "SHA256:bbb").unwrap_err();
        assert_eq!(e.code, Code::HostKeyChanged);
        assert!(e.detail.unwrap().contains("known SHA256:aaa, now SHA256:bbb"));
        keys.forget("10.0.0.1:22").unwrap();
        keys.check("10.0.0.1:22", "ssh-ed25519", "SHA256:bbb").unwrap();
    }

    #[test]
    fn stricter_tiers_never_offer_old_algorithms() {
        let all = |t: Algorithms| {
            let p = t.preferred();
            let mut out: Vec<String> = p.kex.iter().map(|k| k.as_ref().to_string()).collect();
            out.extend(p.cipher.iter().map(|k| k.as_ref().to_string()));
            out.extend(p.mac.iter().map(|k| k.as_ref().to_string()));
            out.extend(p.key.iter().map(ToString::to_string));
            out
        };
        let modern = all(Algorithms::Modern);
        assert!(
            !modern.iter().any(|a| a.contains("sha1") || a.contains("cbc") || a == "ssh-rsa"),
            "{modern:?}"
        );
        assert!(modern[0].starts_with("mlkem"), "post-quantum first: {}", modern[0]);
        // Each only for a device that has none of those before it.
        let place = |t, name: &str| all(t).iter().position(|a| a == name).unwrap();
        for (t, better, worse) in [
            (Algorithms::Modern, "ecdh-sha2-nistp256", "diffie-hellman-group-exchange-sha256"),
            (
                Algorithms::Modern,
                "diffie-hellman-group14-sha256",
                "diffie-hellman-group-exchange-sha256",
            ),
            (
                Algorithms::Legacy,
                "diffie-hellman-group14-sha1",
                "diffie-hellman-group-exchange-sha1",
            ),
            (
                Algorithms::Legacy,
                "diffie-hellman-group-exchange-sha1",
                "diffie-hellman-group1-sha1",
            ),
        ] {
            assert!(place(t, better) < place(t, worse), "{better} before {worse}");
        }
        assert!(
            !all(Algorithms::Compatible)
                .iter()
                .any(|a| a.contains("cbc") || a.contains("group1-sha1"))
        );
        assert!(all(Algorithms::Legacy).iter().any(|a| a.contains("group1-sha1")));
    }
}
