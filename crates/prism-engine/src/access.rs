//! Which management services a device offers to this computer, and how safe they are.
//!
//! Only looks: it reads greetings and asks questions that need no login.

use futures_util::future::join_all;
use russh::client;
use serde::Serialize;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::net::TcpStream;
use tokio::time::timeout;
use ts_rs::TS;

use crate::Engine;
use crate::error::{Error, Result};
use crate::tls::{TlsPolicy, client_config, inspect};

const LIMIT: Duration = Duration::from_secs(4);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum Reach {
    Open,
    /// The device answered that nothing listens there.
    Closed,
    /// No answer: filtered, or not reachable from here.
    Silent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum Verdict {
    Good,
    /// Works, with something to improve.
    Weak,
    /// Sends passwords in the clear or should not be reachable.
    Risk,
    None,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AccessPath {
    pub service: String,
    pub port: u16,
    pub reach: Reach,
    pub verdict: Verdict,
    pub detail: String,
}

async fn dial(host: &str, port: u16) -> std::result::Result<TcpStream, Reach> {
    match timeout(LIMIT, TcpStream::connect((host, port))).await {
        Ok(Ok(s)) => Ok(s),
        Ok(Err(e)) if e.kind() == std::io::ErrorKind::ConnectionRefused => Err(Reach::Closed),
        _ => Err(Reach::Silent),
    }
}

/// Accepts any key: nothing is sent over this connection.
struct Peek(Arc<Mutex<Option<String>>>);

impl client::Handler for Peek {
    type Error = russh::Error;
    async fn check_server_key(
        &mut self,
        _: &russh::keys::PublicKeyOrCertificate,
    ) -> std::result::Result<bool, Self::Error> {
        Ok(true)
    }
    async fn kex_done(
        &mut self,
        _: Option<&[u8]>,
        names: &russh::Names,
        _: &mut client::Session,
    ) -> std::result::Result<(), Self::Error> {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) =
            Some(names.kex.as_ref().to_string());
        Ok(())
    }
}

async fn ssh(host: &str, port: u16, service: &str) -> AccessPath {
    let path = |reach, verdict, detail: String| AccessPath {
        service: service.into(),
        port,
        reach,
        verdict,
        detail,
    };
    let mut stream = match dial(host, port).await {
        Ok(s) => s,
        Err(reach) => return path(reach, Verdict::None, String::new()),
    };
    let mut buf = [0u8; 255];
    let n = timeout(LIMIT, stream.read(&mut buf))
        .await
        .ok()
        .and_then(std::result::Result::ok)
        .unwrap_or(0);
    let greeting: String =
        String::from_utf8_lossy(&buf[..n]).lines().next().unwrap_or("").chars().take(80).collect();
    drop(stream);
    if !greeting.starts_with("SSH-") {
        return path(
            Reach::Open,
            Verdict::Weak,
            "Something listens, but it did not greet as SSH".into(),
        );
    }
    if greeting.starts_with("SSH-1.5") || greeting.starts_with("SSH-1.3") {
        return path(
            Reach::Open,
            Verdict::Risk,
            format!("{greeting}: only the broken SSH version 1"),
        );
    }
    // See what is agreed on when only current algorithms are offered.
    let kex = Arc::new(Mutex::new(None));
    let mut config = client::Config::default();
    config.preferred = crate::ssh::Algorithms::Modern.preferred();
    let config = Arc::new(config);
    let modern = timeout(LIMIT, client::connect(config, (host, port), Peek(kex.clone()))).await;
    let agreed = kex.lock().unwrap_or_else(PoisonError::into_inner).take();
    match (modern, agreed) {
        (Ok(Ok(_)), Some(k)) if k.contains("mlkem") || k.contains("sntrup") => path(
            Reach::Open,
            Verdict::Good,
            format!("{greeting}: {k}, safe against future quantum computers"),
        ),
        (Ok(Ok(_)), k) => {
            path(Reach::Open, Verdict::Good, format!("{greeting}: {}", k.unwrap_or_default()))
        }
        _ => {
            path(Reach::Open, Verdict::Weak, format!("{greeting}: refuses every current algorithm"))
        }
    }
}

async fn https(host: &str) -> Vec<AccessPath> {
    let path = |service: &str, reach, verdict, detail: String| AccessPath {
        service: service.into(),
        port: 443,
        reach,
        verdict,
        detail,
    };
    if let Err(reach) = dial(host, 443).await {
        return vec![
            path("RESTCONF", reach, Verdict::None, String::new()),
            path("NX-API", reach, Verdict::None, String::new()),
        ];
    }
    let certificate = inspect(host.to_string(), 443).await;
    // Trust the certificate just seen, for these two questions only.
    let answer = async {
        let certificate = certificate.as_ref().map_err(Clone::clone)?;
        let tls = client_config(&TlsPolicy::pin(&certificate.sha256))?;
        let http = reqwest::Client::builder()
            .tls_backend_preconfigured(tls)
            .timeout(LIMIT)
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .build()
            .map_err(Error::internal)?;
        let base = if host.contains(':') {
            format!("https://[{host}]")
        } else {
            format!("https://{host}")
        };
        let status = |path: &'static str| {
            let request = http.get(format!("{base}{path}")).send();
            async move { request.await.map(|r| r.status().as_u16()).unwrap_or(0) }
        };
        Ok::<_, Error>((status("/.well-known/host-meta").await, status("/ins").await))
    }
    .await;
    match answer {
        Ok((restconf, nxapi)) => {
            let judge = |service: &str, status: u16| match status {
                200..=299 | 401 | 403 | 405 => path(
                    service,
                    Reach::Open,
                    Verdict::Good,
                    "Available over HTTPS, asks for a login".into(),
                ),
                0 => path(service, Reach::Silent, Verdict::None, "No answer".into()),
                s => path(service, Reach::Closed, Verdict::None, format!("Not enabled (HTTP {s})")),
            };
            vec![judge("RESTCONF", restconf), judge("NX-API", nxapi)]
        }
        Err(e) => vec![path("HTTPS", Reach::Open, Verdict::Weak, e.message)],
    }
}

async fn plain(host: &str, port: u16, service: &str, why: &str) -> AccessPath {
    let (reach, verdict, detail) = match dial(host, port).await {
        Ok(_) => (Reach::Open, Verdict::Risk, why.to_string()),
        Err(r) => (r, Verdict::None, String::new()),
    };
    AccessPath { service: service.into(), port, reach, verdict, detail }
}

impl Engine {
    /// Look at every management service of one device.
    pub async fn check_access(&self, device: i64) -> Result<Vec<AccessPath>> {
        let record = self.estate().get(device)?;
        let host =
            record.device.connect_host.clone().unwrap_or_else(|| record.device.address.clone());
        let port = record.device.connect_port.unwrap_or(22);
        if record.device.lab {
            // Its other ports would be those of this computer.
            return Ok(vec![ssh(&host, port, "SSH").await]);
        }
        let (cli, netconf, web, others) = tokio::join!(
            ssh(&host, port, "SSH"),
            ssh(&host, 830, "NETCONF"),
            https(&host),
            join_all([
                plain(&host, 23, "Telnet", "Sends passwords in the clear. Turn it off"),
                plain(
                    &host,
                    80,
                    "HTTP",
                    "The web interface without encryption. Turn it off or redirect it"
                ),
            ])
        );
        Ok([vec![cli, netconf], web, others].concat())
    }
}
