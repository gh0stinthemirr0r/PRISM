//! A mock Catalyst Center: the parts of the Intent API that PRISM reads.
//!
//! It has the habits of the real one: pages of devices, tokens that expire in the
//! middle of a run, and the occasional 429.

use axum::extract::{Path, Query, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use axum_server::tls_rustls::RustlsConfig;
use base64::Engine as _;
use prism_core::model::{OsFamily, PortStatus};
use prism_core::time::Moment;
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use serde::Deserialize;
use serde_json::{Value, json};
use std::net::{SocketAddr, TcpListener};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::device::Device;
use crate::estate::{Fault, PASSWORD, USERNAME};

/// Requests one token is good for.
const TOKEN_USES: u32 = 40;
/// Which request is turned away with 429.
const THROTTLED: u32 = 6;

struct Controller {
    devices: Vec<Arc<Device>>,
    token: Mutex<Option<(String, u32)>>,
    requests: AtomicU32,
}

type App = Arc<Controller>;

fn problem(status: StatusCode, message: &str) -> Response {
    (
        status,
        Json(
            json!({ "response": { "errorCode": status.as_u16().to_string(), "message": message } }),
        ),
    )
        .into_response()
}

fn id(device: &Device) -> Uuid {
    let n = device.spec.hostname.bytes().fold(0xcbf2_9ce4_8422_2325_u128, |h, b| {
        (h ^ u128::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    Uuid::from_u128(n | (4 << 76) | (2 << 62))
}

async fn token(State(app): State<App>, headers: HeaderMap) -> Response {
    let expected =
        base64::engine::general_purpose::STANDARD.encode(format!("{USERNAME}:{PASSWORD}"));
    let given = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).unwrap_or("");
    if given.strip_prefix("Basic ") != Some(expected.as_str()) {
        return problem(StatusCode::UNAUTHORIZED, "Invalid credentials");
    }
    let token = Uuid::new_v4().simple().to_string();
    *app.token.lock().unwrap_or_else(PoisonError::into_inner) = Some((token.clone(), TOKEN_USES));
    Json(json!({ "Token": token })).into_response()
}

async fn guard(State(app): State<App>, request: Request, next: Next) -> Response {
    let given = request.headers().get("x-auth-token").and_then(|v| v.to_str().ok()).unwrap_or("");
    let valid = {
        let mut slot = app.token.lock().unwrap_or_else(PoisonError::into_inner);
        match slot.as_mut() {
            Some((token, left)) if token == given && *left > 0 => {
                *left -= 1;
                true
            }
            _ => false,
        }
    };
    if !valid {
        return problem(StatusCode::UNAUTHORIZED, "Token expired or invalid");
    }
    if app.requests.fetch_add(1, Ordering::Relaxed) == THROTTLED {
        let mut r = problem(StatusCode::TOO_MANY_REQUESTS, "API rate limit exceeded");
        r.headers_mut().insert(header::RETRY_AFTER, header::HeaderValue::from_static("1"));
        return r;
    }
    next.run(request).await
}

fn describe(d: &Device) -> Value {
    let s = &d.spec;
    let up = d.uptime();
    let reachable = s.fault != Fault::Unreachable;
    json!({
        "id": id(d),
        "hostname": s.hostname,
        "managementIpAddress": s.address,
        "platformId": vec![s.model; usize::from(s.members)].join(", "),
        "serialNumber": s.serials.join(", "),
        "type": format!("Cisco {} Switch", s.model),
        "family": "Switches and Hubs",
        "series": "Cisco Catalyst Series Switches",
        "softwareType": if s.os == OsFamily::Ios { "IOS" } else { "IOS-XE" },
        "softwareVersion": s.version,
        "role": s.role,
        "location": null,
        "locationName": null,
        "snmpLocation": s.site,
        "macAddress": "00:de:ad:be:ef:01",
        "interfaceCount": s.links.len().to_string(),
        "reachabilityStatus": if reachable { "Reachable" } else { "Unreachable" },
        "collectionStatus": if reachable { "Managed" } else { "Could Not Synchronize" },
        "upTime": format!("{} days, {}:{:02}:{:02}.00", up / 86_400, up % 86_400 / 3600, up % 3600 / 60, up % 60),
        "uptimeSeconds": up,
        "lastUpdated": Moment::now().utc("%Y-%m-%d %H:%M:%S"),
        "lastUpdateTime": Moment::now().millis(),
    })
}

#[derive(Deserialize)]
struct Page {
    offset: Option<usize>,
    limit: Option<usize>,
}

async fn devices(State(app): State<App>, Query(page): Query<Page>) -> Json<Value> {
    let start = page.offset.unwrap_or(1).max(1) - 1;
    let limit = page.limit.unwrap_or(500).min(500);
    let list: Vec<Value> =
        app.devices.iter().skip(start).take(limit).map(|d| describe(d)).collect();
    Json(json!({ "response": list, "version": "1.0" }))
}

async fn count(State(app): State<App>) -> Json<Value> {
    Json(json!({ "response": app.devices.len(), "version": "1.0" }))
}

fn find(app: &Controller, wanted: Uuid) -> Option<&Arc<Device>> {
    app.devices.iter().find(|d| id(d) == wanted)
}

async fn config(State(app): State<App>, Path(wanted): Path<Uuid>) -> Response {
    match find(&app, wanted) {
        Some(d) => {
            Json(json!({ "response": d.running().render(), "version": "1.0" })).into_response()
        }
        None => problem(StatusCode::NOT_FOUND, "No device with that id"),
    }
}

async fn interfaces(State(app): State<App>, Path(wanted): Path<Uuid>) -> Response {
    let Some(d) = find(&app, wanted) else {
        return problem(StatusCode::NOT_FOUND, "No device with that id");
    };
    let running = d.running();
    let list: Vec<Value> = d
        .spec
        .links
        .iter()
        .map(|l| {
            let status = d.port_status(&l.name);
            let lines = running.effective_interface(&l.name);
            let value = |p: &str| {
                lines.iter().find_map(|x| x.text.strip_prefix(p)).unwrap_or("").to_string()
            };
            json!({
                "portName": l.name.to_string(),
                "description": value("description "),
                "interfaceType": "Physical",
                "adminStatus": if status == PortStatus::AdminDown { "DOWN" } else { "UP" },
                "status": if status == PortStatus::Connected { "up" } else { "down" },
                "vlanId": value("switchport access vlan "),
                "voiceVlan": value("switchport voice vlan "),
                "portMode": if value("switchport mode ") == "trunk" { "trunk" } else { "access" },
                "speed": "1000000",
                "duplex": "FullDuplex",
                "mtu": "1500",
            })
        })
        .collect();
    Json(json!({ "response": list, "version": "1.0" })).into_response()
}

pub struct Running {
    pub address: SocketAddr,
    /// SHA-256 of the certificate, for pinning.
    pub fingerprint: String,
}

/// Start the controller for every device it would manage in real life.
pub fn serve(devices: &[Arc<Device>], stop: CancellationToken) -> anyhow::Result<Running> {
    let app = Arc::new(Controller {
        devices: devices.iter().filter(|d| d.spec.os != OsFamily::NxOs).cloned().collect(),
        token: Mutex::new(None),
        requests: AtomicU32::new(0),
    });
    let intent = Router::new()
        .route("/network-device", get(self::devices))
        .route("/network-device/count", get(count))
        .route("/network-device/{id}/config", get(config))
        .route("/interface/network-device/{id}", get(interfaces))
        .layer(middleware::from_fn_with_state(app.clone(), guard));
    let router = Router::new()
        .route("/dna/system/api/v1/auth/token", post(token))
        .nest("/dna/intent/api/v1", intent)
        .with_state(app);

    let made =
        rcgen::generate_simple_self_signed(vec!["localhost".to_string(), "127.0.0.1".to_string()])?;
    let der = made.cert.der().clone();
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(made.signing_key.serialize_der()));
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut tls = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(vec![der.clone()], key)?;
    tls.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];

    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    listener.set_nonblocking(true)?;
    let address = listener.local_addr()?;
    let handle = axum_server::Handle::new();
    let server = axum_server::from_tcp_rustls(listener, RustlsConfig::from_config(Arc::new(tls)))?
        .handle(handle.clone())
        .serve(router.into_make_service());
    tokio::spawn(server);
    tokio::spawn(async move {
        stop.cancelled().await;
        handle.shutdown();
    });
    Ok(Running { address, fingerprint: prism_core::sha256_hex(&der) })
}
