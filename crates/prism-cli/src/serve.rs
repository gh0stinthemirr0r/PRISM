//! PRISM in a browser on this computer. Also what the interface is developed and
//! tested against.
//!
//! It only listens on the loopback address, answers to no other host name, and wants a
//! token that is printed at start, so neither web pages nor other people's processes
//! can use it. The token travels in a header of its own and never in a cookie: a browser
//! sends the cookies of 127.0.0.1 to every port, so to every other program here.

use anyhow::{Context, Result};
use axum::body::Bytes;
use axum::extract::{Path, Request, State};
use axum::http::{HeaderValue, StatusCode, Uri, header};
use axum::middleware::{self, Next};
use axum::response::sse::{self, KeepAlive, Sse};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Router, serve};
use base64::prelude::{BASE64_STANDARD, Engine as _};
use futures_util::Stream;
use prism_engine::error::{Code, Error};
use prism_engine::rpc::Feed;
use prism_engine::vault::{KeyStore, Secret};
use prism_engine::{Engine, Options, rpc};
use sha2::{Digest, Sha256};
use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tower_http::services::ServeDir;

/// The same policy the desktop app has: nothing from anywhere else, and of the scripts
/// written in the page only the ones that were built into it.
fn policy(html: &str) -> String {
    let mut scripts = String::new();
    for script in inline_scripts(html) {
        let hash = BASE64_STANDARD.encode(Sha256::digest(script));
        scripts.push_str(&format!(" 'sha256-{hash}'"));
    }
    format!(
        "default-src 'self'; script-src 'self'{scripts}; style-src 'self' 'unsafe-inline'; \
         img-src 'self' data: blob:; font-src 'self'; connect-src 'self'; object-src 'none'; \
         base-uri 'none'; frame-ancestors 'none'; form-action 'none'"
    )
}

fn inline_scripts(html: &str) -> impl Iterator<Item = &str> {
    html.split("<script").skip(1).filter_map(|rest| {
        let (attributes, rest) = rest.split_once('>')?;
        let (script, _) = rest.split_once("</script>")?;
        (!attributes.contains("src=")).then_some(script)
    })
}

#[derive(clap::Args)]
pub struct Args {
    #[arg(long, default_value_t = 7420)]
    port: u16,
    /// Where the data is kept. The desktop app's folder by default
    #[arg(long, conflicts_with = "throwaway")]
    data: Option<PathBuf>,
    /// Keep nothing: a new empty folder and a key in memory, both gone at the end
    #[arg(long)]
    throwaway: bool,
    /// Start the simulated network too
    #[arg(long)]
    lab: bool,
    /// The folder of the built interface. The one that was installed with PRISM by default
    #[arg(long)]
    ui: Option<PathBuf>,
}

#[derive(Clone)]
struct App {
    engine: Arc<Engine>,
    token: Arc<str>,
    hosts: Arc<[String]>,
}

fn failure(e: &Error) -> Response {
    let status = match e.code {
        Code::NotFound => StatusCode::NOT_FOUND,
        Code::Locked | Code::Denied => StatusCode::FORBIDDEN,
        Code::Internal => StatusCode::INTERNAL_SERVER_ERROR,
        _ => StatusCode::BAD_REQUEST,
    };
    (status, axum::Json(e)).into_response()
}

fn json(text: String) -> Response {
    ([(header::CONTENT_TYPE, "application/json")], text).into_response()
}

async fn call(State(app): State<App>, Path(method): Path<String>, body: Bytes) -> Response {
    let input =
        if body.is_empty() { Ok(serde_json::Value::Null) } else { serde_json::from_slice(&body) };
    let input = match input {
        Ok(v) => v,
        Err(e) => return failure(&Error::invalid("The request is not JSON.").detail(e)),
    };
    match rpc::dispatch(&app.engine, &method, input).await {
        Ok(text) => json(text),
        Err(e) => failure(&e),
    }
}

#[derive(serde::Deserialize)]
struct Backup {
    passphrase: String,
    current: Option<String>,
}

/// Everything in one encrypted file. It is made in the data folder and sent from there, and
/// it can be larger than what fits into one answer.
async fn backup(State(app): State<App>, body: Bytes) -> Response {
    let made = async {
        let b: Backup = serde_json::from_slice(&body)?;
        let (passphrase, current) = (Secret::new(b.passphrase), b.current.map(Secret::new));
        let path = app.engine.dir.join(format!("copy-{}.tmp", uuid::Uuid::new_v4().simple()));
        let (engine, to) = (app.engine.clone(), path.clone());
        tokio::task::spawn_blocking(move || {
            engine.back_up(&to, &passphrase, current.as_ref().map(|c| c.as_str()))
        })
        .await??;
        let file = tokio::fs::File::open(&path).await?;
        // It is gone as soon as nobody reads it any more.
        tokio::fs::remove_file(&path).await?;
        Ok::<_, Error>(file)
    };
    match made.await {
        Ok(file) => {
            let body = axum::body::Body::from_stream(tokio_util::io::ReaderStream::new(file));
            ([(header::CONTENT_TYPE, "application/octet-stream")], body).into_response()
        }
        Err(e) => failure(&e),
    }
}

async fn events(State(app): State<App>) -> Sse<impl Stream<Item = Result<sse::Event, Infallible>>> {
    let stream = futures_util::stream::unfold(Feed::new(app.engine), |mut feed| async move {
        let text = feed.next().await?;
        Some((Ok(sse::Event::default().data(text)), feed))
    });
    Sse::new(stream).keep_alive(KeepAlive::default())
}

fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// The interface itself is no secret. What the engine knows and does is.
async fn with_token(State(app): State<App>, request: Request, next: Next) -> Response {
    let given = request.headers().get("x-prism-token").and_then(|h| h.to_str().ok());
    if !given.is_some_and(|t| same(t, &app.token)) {
        let e = Error::new(Code::Denied, "This page may not use PRISM.")
            .hint("Open the address that PRISM printed when it started.");
        return (StatusCode::UNAUTHORIZED, axum::Json(e)).into_response();
    }
    next.run(request).await
}

async fn guard(State(app): State<App>, request: Request, next: Next) -> Response {
    // A web page that points its own name at 127.0.0.1 still sends its own name.
    let host = request.headers().get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or("");
    if !app.hosts.iter().any(|h| h == host) {
        return StatusCode::MISDIRECTED_REQUEST.into_response();
    }
    // Files with a hash in their name never change. Answers may hold configurations.
    let cache = match request.uri().path() {
        p if p.starts_with("/_app/immutable/") => "public, max-age=31536000, immutable",
        p if p.starts_with("/rpc/") || p == "/backup" => "no-store",
        _ => "no-cache",
    };
    let mut response = next.run(request).await;
    let found = response.status().is_success();
    let h = response.headers_mut();
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(if found { cache } else { "no-store" }),
    );
    if !h.contains_key(header::CONTENT_SECURITY_POLICY) {
        h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'"));
    }
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    h.insert("cross-origin-resource-policy", HeaderValue::from_static("same-origin"));
    response
}

/// Every address of the interface is the same page.
async fn page(uri: Uri, index: PathBuf) -> Response {
    if uri.path().starts_with("/_app/") {
        return StatusCode::NOT_FOUND.into_response();
    }
    match tokio::fs::read_to_string(index).await {
        Ok(html) => {
            // Browsers do the same before they hash a script.
            let html = html.replace("\r\n", "\n");
            ([(header::CONTENT_SECURITY_POLICY, policy(&html))], Html(html)).into_response()
        }
        Err(_) => (StatusCode::NOT_FOUND, "The interface has not been built. Run: npm run build")
            .into_response(),
    }
}

fn router(app: App, ui: Option<PathBuf>) -> Router {
    let mut router = Router::new()
        .route("/rpc/{method}", post(call))
        .route("/backup", post(backup))
        .route("/events", get(events))
        .route_layer(middleware::from_fn_with_state(app.clone(), with_token));
    if let Some(ui) = ui {
        let index = ui.join("index.html");
        let page = get(move |uri: Uri| page(uri, index.clone()));
        let files = ServeDir::new(ui).append_index_html_on_directories(false).fallback(page);
        router = router.fallback_service(files);
    }
    router.layer(middleware::from_fn_with_state(app.clone(), guard)).with_state(app)
}

fn token() -> String {
    let mut raw = [0u8; 24];
    rand::fill(&mut raw);
    raw.iter().map(|b| format!("{b:02x}")).collect()
}

/// The interface that was installed with this program.
fn installed() -> Option<PathBuf> {
    let ui = std::env::current_exe().ok()?.with_file_name("ui");
    ui.join("index.html").is_file().then_some(ui)
}

pub async fn run(args: Args) -> Result<()> {
    let options = match args.data {
        _ if args.throwaway => Options::throwaway(),
        Some(dir) => Options::at(dir, KeyStore::Os),
        None => Options::usual().map_err(crate::human)?,
    };
    let engine = Engine::open(options.clone()).map_err(crate::human)?;
    engine.start_background();
    if args.lab {
        engine.start_lab(prism_lab::Options::default()).await.map_err(crate::human)?;
        engine.collect_some(None, None).map_err(crate::human)?;
    }
    let listener = TcpListener::bind(("127.0.0.1", args.port))
        .await
        .with_context(|| format!("port {} is not free", args.port))?;
    let port = listener.local_addr()?.port();
    let token: Arc<str> =
        std::env::var("PRISM_TOKEN").ok().filter(|t| t.len() >= 8).unwrap_or_else(token).into();
    let hosts = [format!("127.0.0.1:{port}"), format!("localhost:{port}")].into();
    // Browsers never send what follows the #, so the token stays out of logs and histories.
    println!("PRISM is at http://127.0.0.1:{port}/#token={token}");
    let ui = args.ui.or_else(installed);
    if ui.is_none() {
        eprintln!("There are no pages in it. Say where they are with --ui.");
    }
    let app = App { engine: engine.clone(), token, hosts };
    let stop = async {
        let _ = tokio::signal::ctrl_c().await;
        engine.close(Duration::from_secs(5)).await;
    };
    // Event streams never end by themselves, so do not wait for them.
    tokio::select! {
        r = serve(listener, router(app, ui)).into_future() => r?,
        () = stop => {}
    }
    drop(engine);
    if options.throwaway {
        prism_engine::throw_away(&options.dir, Duration::from_secs(1));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::{Client, redirect::Policy};

    async fn start() -> (String, tempfile::TempDir) {
        start_with(None).await
    }

    async fn start_with(ui: Option<PathBuf>) -> (String, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let engine = Engine::open(Options::at(dir.path(), KeyStore::memory())).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let app =
            App { engine, token: "test-token".into(), hosts: [format!("127.0.0.1:{port}")].into() };
        tokio::spawn(async move { serve(listener, router(app, ui)).await });
        (format!("http://127.0.0.1:{port}"), dir)
    }

    fn client() -> Client {
        let tls = prism_engine::tls::client_config(&prism_engine::tls::TlsPolicy::System).unwrap();
        Client::builder()
            .tls_backend_preconfigured(tls)
            .redirect(Policy::none())
            .no_proxy()
            .build()
            .unwrap()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn only_someone_with_the_token_gets_an_answer() {
        let (base, _dir) = start().await;
        let http = client();
        let url = format!("{base}/rpc/app.status");
        assert_eq!(http.post(&url).send().await.unwrap().status(), 401);
        assert_eq!(
            http.post(&url).header("x-prism-token", "test-tokeX").send().await.unwrap().status(),
            401
        );
        let ok = http.post(&url).header("x-prism-token", "test-token").send().await.unwrap();
        assert_eq!(ok.status(), 200);
        assert_eq!(ok.headers()["cache-control"], "no-store");

        // Other programs on this computer see the cookies and addresses of 127.0.0.1.
        let cookie = http.post(&url).header("cookie", "x-prism-token=test-token");
        assert_eq!(cookie.send().await.unwrap().status(), 401);
        let address = http.post(format!("{url}?token=test-token"));
        assert_eq!(address.send().await.unwrap().status(), 401);
        let events = http.get(format!("{base}/events")).send().await.unwrap();
        assert_eq!(events.status(), 401);

        let rebound = http
            .post(&url)
            .header("host", "evil.example")
            .header("x-prism-token", "test-token")
            .send()
            .await
            .unwrap();
        assert_eq!(rebound.status(), 421, "another host name is refused even with the token");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_interface_runs_only_the_scripts_it_was_built_with() {
        let ui = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(ui.path().join("_app/immutable")).unwrap();
        std::fs::write(ui.path().join("_app/immutable/a.js"), "1").unwrap();
        std::fs::write(
            ui.path().join("index.html"),
            "<script>\r\n  one()\r\n</script><script src=\"/_app/immutable/a.js\"></script><script type=\"module\">two()</script>",
        )
        .unwrap();
        let (base, _dir) = start_with(Some(ui.path().into())).await;
        let http = client();
        let get = async |path: &str| http.get(format!("{base}{path}")).send().await.unwrap();
        for path in ["/", "/changes/3", "/changes/new?kind=park"] {
            let r = get(path).await;
            assert_eq!(r.status(), 200, "{path}");
            let csp = r.headers()["content-security-policy"].to_str().unwrap().to_string();
            assert_eq!(csp.matches("sha256-").count(), 2, "{csp}");
            for script in ["\n  one()\n", "two()"] {
                let hash = BASE64_STANDARD.encode(Sha256::digest(script));
                assert!(csp.contains(&hash), "{path}: {script:?} is not in {csp}");
            }
            let scripts = csp.split(';').find(|p| p.contains("script-src")).unwrap();
            assert!(!scripts.contains("unsafe"), "{scripts}");
            assert!(r.text().await.unwrap().contains("one()"));
        }
        let file = get("/_app/immutable/a.js").await;
        assert!(file.headers()["cache-control"].to_str().unwrap().contains("immutable"));
        // A file of an older build is gone. The page in its place would be a riddle.
        let gone = get("/_app/immutable/b.js").await;
        assert_eq!(
            (gone.status().as_u16(), &gone.headers()["cache-control"]),
            (404, &"no-store".parse().unwrap())
        );
        assert_eq!(
            get("/..%2f..%2fCargo.toml").await.text().await.unwrap().matches("[package]").count(),
            0
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_backup_is_sent_and_nothing_of_it_stays() {
        let (base, dir) = start().await;
        let http = client();
        let post = async |token: &str, body: &str| {
            let r = http.post(format!("{base}/backup")).header("x-prism-token", token);
            r.body(body.to_string()).send().await.unwrap()
        };
        let good = r#"{"passphrase":"a long walk by the sea","current":null}"#;
        assert_eq!(post("guess", good).await.status(), 401);
        let short = post("test-token", r#"{"passphrase":"short","current":null}"#).await;
        assert_eq!(short.status(), 400);
        assert!(short.text().await.unwrap().contains("at least 10 characters"));

        let answer = post("test-token", good).await;
        assert_eq!(answer.status(), 200);
        assert_eq!(answer.headers()["cache-control"], "no-store");
        let there = tempfile::tempdir().unwrap();
        let file = there.path().join("from-the-browser");
        std::fs::write(&file, answer.bytes().await.unwrap()).unwrap();
        prism_engine::backup::check(&file, "a long walk by the sea").unwrap();
        let left = std::fs::read_dir(dir.path()).unwrap().flatten();
        let left: Vec<_> = left.map(|f| f.file_name()).collect();
        assert!(!left.iter().any(|n| n.to_string_lossy().starts_with("copy-")), "{left:?}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn mistakes_come_back_as_errors_a_person_can_read() {
        let (base, _dir) = start().await;
        let http = client();
        let call = async |method: &str, body: &str| {
            let r = http
                .post(format!("{base}/rpc/{method}"))
                .header("x-prism-token", "test-token")
                .body(body.to_string());
            let r = r.send().await.unwrap();
            (
                r.status().as_u16(),
                serde_json::from_str::<serde_json::Value>(&r.text().await.unwrap()).unwrap(),
            )
        };
        let (status, body) = call("devices.get", r#"{"id":99}"#).await;
        assert_eq!((status, body["code"].as_str()), (404, Some("not-found")));
        assert!(body["message"].as_str().is_some_and(|m| !m.is_empty()));
        assert_eq!(call("devices.get", "{").await.0, 400);
        assert_eq!(call("nope", "null").await.0, 404);
    }
}
