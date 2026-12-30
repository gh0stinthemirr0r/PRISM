//! Cisco Catalyst Center: the device inventory, read-only.

use reqwest::{Client, Method, StatusCode, header};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use std::time::Duration;
use tokio::sync::Mutex;

use crate::error::{Code, Error, Result};
use crate::tls::{TlsPolicy, client_config};
use crate::vault::Secret;

/// The largest page the API allows.
const PAGE: usize = 500;
const MAX_BODY: usize = 64 * 1024 * 1024;
const ATTEMPTS: u32 = 5;

/// Only the fields PRISM uses. Every one can be missing or null in practice.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiDevice {
    pub id: String,
    pub hostname: Option<String>,
    pub management_ip_address: Option<String>,
    pub platform_id: Option<String>,
    pub serial_number: Option<String>,
    pub family: Option<String>,
    pub software_type: Option<String>,
    pub software_version: Option<String>,
    pub role: Option<String>,
    pub snmp_location: Option<String>,
    pub location_name: Option<String>,
    pub reachability_status: Option<String>,
}

#[derive(Deserialize)]
struct Wrapped<T> {
    response: T,
}

#[derive(Deserialize)]
struct Token {
    #[serde(rename = "Token")]
    token: String,
}

pub struct Catalyst {
    http: Client,
    base: String,
    username: String,
    password: Secret,
    token: Mutex<Option<String>>,
}

/// `https://host[:port]`, with nothing else a pasted address might carry.
pub fn base_url(input: &str) -> Result<String> {
    let text = input.trim();
    let text = if text.contains("://") { text.to_string() } else { format!("https://{text}") };
    let url = reqwest::Url::parse(&text)
        .map_err(|e| Error::invalid("That is not a valid address.").detail(e))?;
    if url.scheme() != "https" {
        return Err(Error::invalid("Catalyst Center must be reached over HTTPS."));
    }
    let host = url.host_str().ok_or_else(|| Error::invalid("The address has no host name."))?;
    Ok(url.port().map_or_else(|| format!("https://{host}"), |p| format!("https://{host}:{p}")))
}

impl Catalyst {
    pub fn new(address: &str, tls: &TlsPolicy, username: String, password: Secret) -> Result<Self> {
        let http = Client::builder()
            .tls_backend_preconfigured(client_config(tls)?)
            .https_only(true)
            // A redirect could carry the token to another host.
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(60))
            .user_agent("PRISM")
            .build()
            .map_err(Error::internal)?;
        Ok(Self { http, base: base_url(address)?, username, password, token: Mutex::new(None) })
    }

    fn unreachable(&self, e: &reqwest::Error) -> Error {
        let mut detail = e.to_string();
        let mut source = std::error::Error::source(e);
        while let Some(s) = source {
            detail = format!("{detail}: {s}");
            source = s.source();
        }
        let certificate = detail.contains("certificate") || detail.contains("UnknownIssuer");
        if certificate {
            return Error::new(Code::Tls, "Catalyst Center's certificate is not trusted.")
                .hint("Look at the certificate and compare it, or trust the authority that issued it.")
                .detail(detail);
        }
        let code = if e.is_timeout() { Code::Timeout } else { Code::Unreachable };
        Error::new(code, format!("{} could not be reached.", self.base)).detail(detail)
    }

    async fn sign_in(&self) -> Result<String> {
        let response = self
            .http
            .post(format!("{}/dna/system/api/v1/auth/token", self.base))
            .basic_auth(&self.username, Some(self.password.as_str()))
            .header(header::CONTENT_TYPE, "application/json")
            .send()
            .await
            .map_err(|e| self.unreachable(&e))?;
        match response.status() {
            s if s.is_success() => {
                let token: Token = self.body(response).await?;
                Ok(token.token)
            }
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Err(Error::new(
                Code::AuthFailed,
                format!("Catalyst Center rejected the login for \"{}\".", self.username),
            )),
            s => Err(Error::new(
                Code::Refused,
                format!("Catalyst Center answered {s} to the login."),
            )),
        }
    }

    async fn body<T: DeserializeOwned>(&self, mut response: reqwest::Response) -> Result<T> {
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|e| self.unreachable(&e))? {
            if bytes.len() + chunk.len() > MAX_BODY {
                return Err(Error::new(
                    Code::Refused,
                    "Catalyst Center sent an unreasonably large answer.",
                ));
            }
            bytes.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&bytes).map_err(|e| {
            Error::new(Code::Refused, "Catalyst Center sent something unexpected.").detail(e)
        })
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        let mut renewed = false;
        for attempt in 1..=ATTEMPTS {
            let token = {
                let mut slot = self.token.lock().await;
                match slot.as_ref() {
                    Some(t) => t.clone(),
                    None => slot.insert(self.sign_in().await?).clone(),
                }
            };
            let response = self
                .http
                .request(Method::GET, format!("{}/dna/intent/api/v1{path}", self.base))
                .header("X-Auth-Token", &token)
                .send()
                .await
                .map_err(|e| self.unreachable(&e))?;
            let status = response.status();
            if status.is_success() {
                return self.body(response).await;
            }
            match status {
                // Tokens last an hour, and a large sync can take longer.
                StatusCode::UNAUTHORIZED if !renewed => {
                    renewed = true;
                    let mut slot = self.token.lock().await;
                    if slot.as_deref() == Some(token.as_str()) {
                        *slot = None;
                    }
                }
                StatusCode::TOO_MANY_REQUESTS
                | StatusCode::BAD_GATEWAY
                | StatusCode::SERVICE_UNAVAILABLE
                    if attempt < ATTEMPTS =>
                {
                    let asked = response
                        .headers()
                        .get(header::RETRY_AFTER)
                        .and_then(|v| v.to_str().ok())
                        .and_then(|v| v.parse::<u64>().ok());
                    let wait = Duration::from_secs(asked.unwrap_or(1 << attempt).min(60));
                    // Everybody was told to wait. They should not all come back at once.
                    tokio::time::sleep(wait.mul_f64(rand::random_range(1.0..1.25))).await;
                }
                StatusCode::FORBIDDEN => {
                    return Err(Error::denied(
                        "This Catalyst Center account may not read the inventory.",
                    ));
                }
                s => {
                    return Err(Error::new(
                        Code::Refused,
                        format!("Catalyst Center answered {s}."),
                    )
                    .detail(path));
                }
            }
        }
        Err(Error::new(Code::Busy, "Catalyst Center is limiting requests. Try again in a minute."))
    }

    pub async fn count(&self) -> Result<usize> {
        Ok(self.get::<Wrapped<usize>>("/network-device/count").await?.response)
    }

    /// Every device, page by page. Asking once returns at most 500 of them.
    pub async fn devices(&self) -> Result<Vec<ApiDevice>> {
        self.devices_paged(PAGE).await
    }

    async fn devices_paged(&self, page: usize) -> Result<Vec<ApiDevice>> {
        let mut out: Vec<ApiDevice> = Vec::new();
        loop {
            let path = format!("/network-device?offset={}&limit={page}", out.len() + 1);
            let batch = self.get::<Wrapped<Vec<ApiDevice>>>(&path).await?.response;
            let last = batch.len() < page;
            out.extend(batch);
            if last || out.len() > 100_000 {
                return Ok(out);
            }
        }
    }

    /// The running configuration as Catalyst Center last saw it.
    pub async fn config(&self, id: &str) -> Result<String> {
        if !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err(Error::invalid("That is not a device id."));
        }
        Ok(self.get::<Wrapped<String>>(&format!("/network-device/{id}/config")).await?.response)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tls;
    use prism_lab::{Lab, Options, estate};
    use zeroize::Zeroizing;

    fn client(lab: &Lab, tls: &TlsPolicy, password: &str) -> Catalyst {
        Catalyst::new(
            &lab.controller,
            tls,
            estate::USERNAME.into(),
            Zeroizing::new(password.into()),
        )
        .unwrap()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn reads_every_page_and_survives_expiry_and_throttling() {
        let lab = Lab::start(Options::default()).await.unwrap();
        let pin = TlsPolicy::pin(&lab.controller_fingerprint);

        let untrusted =
            client(&lab, &TlsPolicy::System, estate::PASSWORD).count().await.unwrap_err();
        assert_eq!(untrusted.code, Code::Tls, "{untrusted:?}");
        let wrong = TlsPolicy::pin("0".repeat(64));
        assert_eq!(
            client(&lab, &wrong, estate::PASSWORD).count().await.unwrap_err().code,
            Code::Tls
        );
        assert_eq!(client(&lab, &pin, "wrong").count().await.unwrap_err().code, Code::AuthFailed);

        let api = client(&lab, &pin, estate::PASSWORD);
        let total = api.count().await.unwrap();
        // Pages of three make enough requests to hit both the 429 and the token limit.
        for _ in 0..6 {
            let devices = api.devices_paged(3).await.unwrap();
            assert_eq!(devices.len(), total);
            assert!(devices.iter().all(|d| d.hostname.is_some()));
        }
        let first = api.devices().await.unwrap().remove(0);
        assert!(api.config(&first.id).await.unwrap().contains("hostname "));
        assert!(api.config("../../../etc").await.is_err());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_certificate_can_be_inspected_before_it_is_trusted() {
        let lab = Lab::start(Options::default()).await.unwrap();
        let port = lab.controller.rsplit(':').next().unwrap().parse().unwrap();
        let info = tls::inspect("127.0.0.1".into(), port).await.unwrap();
        assert_eq!(info.sha256, lab.controller_fingerprint);
        assert!(info.self_signed && !info.trusted && !info.expired);
        assert!(info.names.contains(&"localhost".to_string()));
    }

    #[test]
    fn addresses_are_normalized_and_plain_http_is_refused() {
        assert_eq!(base_url(" dnac.example.com/ ").unwrap(), "https://dnac.example.com");
        assert_eq!(
            base_url("https://10.1.1.1:8443/dna/home?x=1").unwrap(),
            "https://10.1.1.1:8443"
        );
        assert!(base_url("http://dnac.example.com").is_err());
    }
}
