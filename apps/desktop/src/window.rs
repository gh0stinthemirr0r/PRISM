//! The one window: where it may go, and what it shows outside its page.

use prism_engine::jobs::JobState;
use prism_engine::settings::Theme;
use prism_engine::{Engine, Event};
use std::sync::Arc;
use std::time::Duration;
use tauri::plugin::TauriPlugin;
use tauri::webview::{NewWindowResponse, PageLoadEvent, WebviewWindowBuilder};
use tauri::window::{ProgressBarState, ProgressBarStatus};
use tauri::{App, AppHandle, Manager, Url, UserAttentionType, WebviewWindow, Wry};
use tauri_plugin_window_state::StateFlags;
use tokio::sync::broadcast::error::RecvError;

use crate::host::Host;

const LABEL: &str = "main";

pub fn main(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window(LABEL)
}

/// The window comes back where it was. Whether it shows is decided here, not by the plugin.
pub fn remembered() -> TauriPlugin<Wry> {
    let flags = StateFlags::SIZE | StateFlags::POSITION | StateFlags::MAXIMIZED;
    tauri_plugin_window_state::Builder::new().with_state_flags(flags).build()
}

pub fn open(app: &App) -> tauri::Result<()> {
    tracing::debug!("the window is being made");
    let config = app.config().app.windows.first().cloned().unwrap_or_default();
    let dev = app.config().build.dev_url.clone().filter(|_| tauri::is_dev());
    let web = app.state::<Host>().options().dir.join("web");
    let window = WebviewWindowBuilder::from_config(app, &config)?
        .data_directory(web)
        // Whatever ends up in the page, it cannot take the window to another place.
        .on_navigation(move |url| is_ours(url, dev.as_ref()))
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .on_page_load(|window, page| match page.event() {
            // The page that listened is gone. The new one asks again.
            PageLoadEvent::Started => {
                tracing::debug!("the page is loading");
                window.state::<Host>().hush();
            }
            // Showing it earlier would flash an empty window.
            PageLoadEvent::Finished => {
                tracing::debug!("the page has loaded");
                show(&window);
            }
        })
        .build()?;
    tracing::debug!("the window is ready");
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(4)).await;
        show(&window);
    });
    Ok(())
}

fn is_ours(url: &Url, dev: Option<&Url>) -> bool {
    match dev {
        Some(dev) => url.origin() == dev.origin(),
        None => match url.scheme() {
            "tauri" => url.host_str() == Some("localhost"),
            "http" | "https" => url.host_str() == Some("tauri.localhost") && url.port().is_none(),
            _ => false,
        },
    }
}

fn show(window: &WebviewWindow) {
    if !window.is_visible().unwrap_or(false) {
        let _ = window.show();
        let _ = window.set_focus();
    }
}

pub fn to_front(app: &AppHandle) {
    if let Some(window) = main(app) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

pub fn say(app: &AppHandle, title: &str) {
    if let Some(window) = main(app) {
        let _ = window.set_title(title);
    }
}

/// Keep the frame of the window and its place in the taskbar up to date.
pub async fn follow(app: AppHandle, engine: Arc<Engine>) {
    let mut events = engine.subscribe();
    dress(&app, &engine);
    loop {
        match events.recv().await {
            Ok(Event::Changed { what }) if what == "settings" => dress(&app, &engine),
            Ok(Event::Job { job }) => {
                progress(&app, &engine);
                // A schedule that ran is no reason to call anyone. A change is.
                let calls = matches!(job.kind.as_str(), "change" | "rehearsal");
                if calls && job.state != JobState::Running {
                    call_back(&app);
                }
            }
            Ok(_) => {}
            Err(RecvError::Lagged(_)) => {
                dress(&app, &engine);
                progress(&app, &engine);
            }
            Err(RecvError::Closed) => return,
        }
    }
}

fn dress(app: &AppHandle, engine: &Engine) {
    let theme = match engine.settings().theme {
        Theme::Dark => Some(tauri::Theme::Dark),
        Theme::Light => Some(tauri::Theme::Light),
        Theme::System => None,
    };
    if let Some(window) = main(app) {
        let _ = window.set_theme(theme);
    }
}

fn progress(app: &AppHandle, engine: &Engine) {
    let Some(window) = main(app) else { return };
    let (done, total) = engine
        .running_jobs()
        .iter()
        .fold((0u64, 0u64), |(d, t), job| (d + u64::from(job.done), t + u64::from(job.total)));
    let percent = (done * 100).checked_div(total).map(|p| p.clamp(1, 100));
    let status =
        if percent.is_some() { ProgressBarStatus::Normal } else { ProgressBarStatus::None };
    let _ = window.set_progress_bar(ProgressBarState { status: Some(status), progress: percent });
}

fn call_back(app: &AppHandle) {
    if let Some(window) = main(app)
        && !window.is_focused().unwrap_or(true)
    {
        let _ = window.request_user_attention(Some(UserAttentionType::Informational));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_only_shows_its_own_pages() {
        let ours = |url: &str, dev: Option<&str>| {
            is_ours(&url.parse().unwrap(), dev.map(|d| d.parse().unwrap()).as_ref())
        };
        assert!(ours("http://tauri.localhost/devices/5", None));
        assert!(ours("tauri://localhost/", None));
        for other in [
            "https://example.com/",
            "http://tauri.localhost.example.com/",
            "http://tauri.localhost:8080/",
            "http://tauri.localhost@example.com/",
            "http://localhost:7421/",
            "tauri://example.com/",
            "file:///C:/Windows/win.ini",
            "data:text/html,hello",
        ] {
            assert!(!ours(other, None), "{other}");
        }
        let dev = Some("http://localhost:7421/");
        assert!(ours("http://localhost:7421/ports?q=idle", dev));
        assert!(!ours("http://localhost:7420/", dev));
        assert!(!ours("https://example.com/", dev));
    }
}
