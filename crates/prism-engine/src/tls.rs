//! Whom to trust over HTTPS. There is deliberately no "ignore certificate errors".

use prism_core::time::{Moment, Span, days};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, aws_lc_rs, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use ts_rs::TS;

use crate::error::{Code, Error, Result};

/// How long one certificate is trusted by its fingerprint. Then a person has to look at it again.
pub const TRUST: Span = days(365);
/// PRISM starts to ask for that so long before the end.
const ASK: Span = days(30);

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum TlsPolicy {
    /// The certificates this computer already trusts.
    #[default]
    System,
    /// Only certificates issued by this authority.
    Ca { pem: String },
    /// Exactly this certificate, checked by its SHA-256 fingerprint.
    Pinned {
        sha256: String,
        /// When somebody has to confirm it again. Left out, it is as late as allowed.
        #[serde(default)]
        #[ts(optional = nullable)]
        until: Option<Moment>,
    },
}

impl TlsPolicy {
    /// Trust in exactly this certificate, confirmed just now.
    pub fn pin(sha256: impl Into<String>) -> Self {
        Self::Pinned { sha256: sha256.into(), until: None }.bounded()
    }

    /// The same, but nobody can trust a certificate for longer than [`TRUST`].
    pub(crate) fn bounded(self) -> Self {
        match self {
            Self::Pinned { sha256, until } => {
                let latest = Moment::now() + TRUST;
                Self::Pinned { sha256, until: Some(until.map_or(latest, |u| u.min(latest))) }
            }
            other => other,
        }
    }

    /// When the trust ends, if that is soon.
    pub(crate) fn confirm_by(&self, now: Moment) -> Option<Moment> {
        match self {
            Self::Pinned { until, .. } => {
                let until = until.unwrap_or(now);
                (until - ASK <= now).then_some(until)
            }
            Self::System | Self::Ca { .. } => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CertificateInfo {
    pub sha256: String,
    pub subject: String,
    pub issuer: String,
    pub names: Vec<String>,
    pub not_before: String,
    pub not_after: String,
    pub expired: bool,
    pub self_signed: bool,
    /// Whether this computer would trust it without any help.
    pub trusted: bool,
}

pub fn provider() -> Arc<CryptoProvider> {
    Arc::new(aws_lc_rs::default_provider())
}

#[derive(Debug)]
struct Pinned {
    sha256: String,
    provider: Arc<CryptoProvider>,
}

/// Records what the server presents and then stops the handshake.
#[derive(Debug)]
struct Recorder {
    seen: Arc<Mutex<Option<CertificateDer<'static>>>>,
    provider: Arc<CryptoProvider>,
}

macro_rules! check_signatures {
    () => {
        fn verify_tls12_signature(
            &self,
            message: &[u8],
            cert: &CertificateDer<'_>,
            dss: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, rustls::Error> {
            verify_tls12_signature(
                message,
                cert,
                dss,
                &self.provider.signature_verification_algorithms,
            )
        }
        fn verify_tls13_signature(
            &self,
            message: &[u8],
            cert: &CertificateDer<'_>,
            dss: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, rustls::Error> {
            verify_tls13_signature(
                message,
                cert,
                dss,
                &self.provider.signature_verification_algorithms,
            )
        }
        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
            self.provider.signature_verification_algorithms.supported_schemes()
        }
    };
}

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        if prism_core::sha256_hex(end_entity) == self.sha256 {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::General(
                "the certificate does not match the pinned fingerprint".into(),
            ))
        }
    }
    check_signatures!();
}

impl ServerCertVerifier for Recorder {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        *self.seen.lock().unwrap_or_else(PoisonError::into_inner) =
            Some(end_entity.clone().into_owned());
        Err(rustls::Error::General("inspected".into()))
    }
    check_signatures!();
}

fn system_verifier() -> Result<rustls_platform_verifier::Verifier> {
    rustls_platform_verifier::Verifier::new(provider()).map_err(|e| {
        Error::new(Code::Tls, "This computer's trusted certificates could not be read.").detail(e)
    })
}

pub fn client_config(policy: &TlsPolicy) -> Result<ClientConfig> {
    let builder = ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .map_err(Error::internal)?;
    let custom = |v: Arc<dyn ServerCertVerifier>| {
        builder.clone().dangerous().with_custom_certificate_verifier(v).with_no_client_auth()
    };
    Ok(match policy {
        TlsPolicy::System => custom(Arc::new(system_verifier()?)),
        TlsPolicy::Pinned { sha256, until } => {
            if until.is_none_or(|u| u <= Moment::now()) {
                return Err(Error::new(Code::Tls, "The trust in this certificate has ended.")
                    .hint("Compare the certificate once more, and confirm it for another year."));
            }
            let sha256: String = sha256
                .chars()
                .filter(char::is_ascii_hexdigit)
                .collect::<String>()
                .to_ascii_lowercase();
            if sha256.len() != 64 {
                return Err(Error::invalid("A SHA-256 fingerprint has 64 hexadecimal digits."));
            }
            custom(Arc::new(Pinned { sha256, provider: provider() }))
        }
        TlsPolicy::Ca { pem } => {
            let mut roots = RootCertStore::empty();
            for cert in CertificateDer::pem_slice_iter(pem.as_bytes()) {
                let cert = cert.map_err(|e| {
                    Error::invalid("The CA certificate is not valid PEM.").detail(format!("{e:?}"))
                })?;
                roots
                    .add(cert)
                    .map_err(|e| Error::invalid("The CA certificate cannot be used.").detail(e))?;
            }
            if roots.is_empty() {
                return Err(Error::invalid("No certificate was found in the CA file."));
            }
            builder.with_root_certificates(roots).with_no_client_auth()
        }
    })
}

/// Fetch a server's certificate without trusting it or sending it anything.
pub async fn inspect(host: String, port: u16) -> Result<CertificateInfo> {
    tokio::task::spawn_blocking(move || inspect_blocking(&host, port)).await?
}

fn inspect_blocking(host: &str, port: u16) -> Result<CertificateInfo> {
    use std::net::ToSocketAddrs;
    let limit = Duration::from_secs(10);
    let unreachable = |e: std::io::Error| {
        Error::new(Code::Unreachable, format!("{host}:{port} could not be reached.")).detail(e)
    };
    let addr = (host, port).to_socket_addrs().map_err(unreachable)?.next().ok_or_else(|| {
        Error::new(Code::Unreachable, format!("The name {host} could not be resolved."))
    })?;
    let mut stream = std::net::TcpStream::connect_timeout(&addr, limit).map_err(unreachable)?;
    stream
        .set_read_timeout(Some(limit))
        .and_then(|()| stream.set_write_timeout(Some(limit)))
        .map_err(unreachable)?;

    let seen = Arc::new(Mutex::new(None));
    let config = ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .map_err(Error::internal)?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Recorder {
            seen: seen.clone(),
            provider: provider(),
        }))
        .with_no_client_auth();
    let name = ServerName::try_from(host.to_string())
        .map_err(|_| Error::invalid("That is not a valid host name."))?;
    let mut conn =
        rustls::ClientConnection::new(Arc::new(config), name.clone()).map_err(Error::internal)?;
    let result = conn.complete_io(&mut stream);
    let der = seen.lock().unwrap_or_else(PoisonError::into_inner).take().ok_or_else(|| {
        Error::new(Code::Tls, format!("{host}:{port} did not present a certificate."))
            .detail(result.err().map_or(String::new(), |e| e.to_string()))
    })?;
    describe(&der, &name)
}

fn describe(der: &CertificateDer<'_>, name: &ServerName<'_>) -> Result<CertificateInfo> {
    use x509_parser::prelude::*;
    let (_, cert) = X509Certificate::from_der(der)
        .map_err(|e| Error::new(Code::Tls, "The certificate could not be read.").detail(e))?;
    let names = cert
        .subject_alternative_name()
        .ok()
        .flatten()
        .map(|san| {
            san.value
                .general_names
                .iter()
                .filter_map(|n| match n {
                    GeneralName::DNSName(d) => Some((*d).to_string()),
                    GeneralName::IPAddress([a, b, c, d]) => Some(format!("{a}.{b}.{c}.{d}")),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();
    let trusted =
        system_verifier()?.verify_server_cert(der, &[], name, &[], UnixTime::now()).is_ok();
    Ok(CertificateInfo {
        sha256: prism_core::sha256_hex(der),
        subject: cert.subject().to_string(),
        issuer: cert.issuer().to_string(),
        names,
        not_before: cert.validity().not_before.to_rfc2822().unwrap_or_default(),
        not_after: cert.validity().not_after.to_rfc2822().unwrap_or_default(),
        expired: !cert.validity().is_valid(),
        self_signed: cert.subject() == cert.issuer(),
        trusted,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pinned(until: Option<Moment>) -> TlsPolicy {
        TlsPolicy::Pinned { sha256: "ab".repeat(32), until }
    }

    #[test]
    fn trust_in_one_certificate_ends() {
        let now = Moment::now();
        assert!(client_config(&TlsPolicy::pin("AB:".repeat(32))).is_ok());
        for ended in [None, Some(now), Some(now - days(1))] {
            let refused = client_config(&pinned(ended)).unwrap_err();
            assert_eq!(refused.code, Code::Tls, "{ended:?}");
            assert!(refused.message.contains("has ended"), "{refused:?}");
        }
        let kept = |until| match pinned(until).bounded() {
            TlsPolicy::Pinned { until: Some(until), .. } => until,
            other => panic!("{other:?}"),
        };
        for longest in [None, Some(now + days(9999))] {
            let until = kept(longest);
            assert!(until >= now + TRUST && until < now + TRUST + days(1), "{until}");
        }
        assert_eq!(kept(Some(now + days(3))), now + days(3), "saving again adds nothing");
        assert_eq!(kept(Some(now - days(3))), now - days(3));

        // Written before there was an end, or by somebody who left it out.
        let old = format!(r#"{{"kind":"pinned","sha256":"{}"}}"#, "ab".repeat(32));
        assert_eq!(serde_json::from_str::<TlsPolicy>(&old).unwrap(), pinned(None));
    }

    #[test]
    fn prism_asks_in_time() {
        let now = Moment::now();
        assert_eq!(pinned(Some(now + days(31))).confirm_by(now), None);
        for soon in [now + days(30), now + days(1), now - days(1)] {
            assert_eq!(pinned(Some(soon)).confirm_by(now), Some(soon));
        }
        assert_eq!(pinned(None).confirm_by(now), Some(now));
        assert_eq!(TlsPolicy::System.confirm_by(now), None);
        assert_eq!(TlsPolicy::Ca { pem: String::new() }.confirm_by(now), None);
    }
}
