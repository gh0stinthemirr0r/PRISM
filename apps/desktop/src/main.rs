//! PRISM in a window of its own. The engine does the work and checks every request. This
//! hosts it: one window, five commands and a tidy end.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod host;
mod window;

use prism_engine::Options;
use prism_engine::error::{Error, Result};
use rfd::{MessageDialog, MessageLevel};
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;
use tauri::{Manager, RunEvent, WindowEvent};
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::EnvFilter;

use host::Host;

fn main() -> ExitCode {
    let ended = options().and_then(run);
    let Err(e) = ended else { return ExitCode::SUCCESS };
    tracing::error!(error = %e, detail = ?e.detail, "PRISM could not start");
    // There is no console to write to.
    let more = [e.hint, e.detail].into_iter().flatten().collect::<Vec<_>>().join("\n\n");
    MessageDialog::new()
        .set_level(MessageLevel::Error)
        .set_title("PRISM could not start")
        .set_description(format!("{}\n\n{more}", e.message))
        .show();
    ExitCode::FAILURE
}

/// `--throwaway` shows PRISM without leaving anything on this computer.
fn options() -> Result<Options> {
    if std::env::args().any(|a| a == "--throwaway") {
        return Ok(Options::throwaway());
    }
    Options::usual()
}

fn run(options: Options) -> Result<()> {
    keep_log(&options.dir)?;
    let nothing_stays = options.throwaway.then(|| options.dir.clone());
    let mut app = tauri::Builder::default();
    if nothing_stays.is_none() {
        // First, so that a second PRISM does nothing but bring the first to the front.
        app = app
            .plugin(tauri_plugin_single_instance::init(|app, _, _| window::to_front(app)))
            .plugin(window::remembered());
    }
    app.plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(Host::new(options))
        .invoke_handler(tauri::generate_handler![
            host::rpc,
            host::listen,
            host::save_export,
            host::save_backup,
            host::restore_backup,
        ])
        .setup(|app| {
            window::open(app)?;
            // The page asks for the engine soon. Until then it can get ready.
            let app = app.handle().clone();
            tauri::async_runtime::spawn(async move { app.state::<Host>().engine(&app).await });
            Ok(())
        })
        .build(tauri::generate_context!())
        .map_err(|e| {
            Error::internal(e).hint("On Windows, PRISM needs the Microsoft Edge WebView2 Runtime.")
        })?
        .run_return(|app, event| match event {
            RunEvent::WindowEvent { event: WindowEvent::CloseRequested { api, .. }, .. } => {
                api.prevent_close();
                tauri::async_runtime::spawn(host::leave(app.clone()));
            }
            // Without a code it was the person who wants to quit, and not `leave` that is done.
            RunEvent::ExitRequested { code: None, api, .. } => {
                api.prevent_exit();
                tauri::async_runtime::spawn(host::leave(app.clone()));
            }
            _ => {}
        });
    if let Some(dir) = nothing_stays {
        prism_engine::throw_away(&dir, Duration::from_secs(5));
    }
    Ok(())
}

/// Two weeks of what went wrong, next to the data. Secrets are never logged.
fn keep_log(dir: &Path) -> Result<()> {
    let dir = dir.join("logs");
    std::fs::create_dir_all(&dir)?;
    let file = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix("prism")
        .filename_suffix("log")
        .max_log_files(14)
        .build(dir)
        .map_err(|e| Error::internal(e).hint("PRISM cannot write to its data folder."))?;
    // A certificate that nobody vouches for is shown to the person. It is not a fault of PRISM.
    let normal = "warn,prism_engine=info,prism_desktop=info,rustls_platform_verifier=off";
    let filter = EnvFilter::try_from_env("PRISM_LOG").unwrap_or_else(|_| normal.into());
    tracing_subscriber::fmt().with_env_filter(filter).with_ansi(false).with_writer(file).init();
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        tracing::error!(%panic, "a part of PRISM crashed");
        usual(panic);
    }));
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "PRISM starts");
    Ok(())
}
