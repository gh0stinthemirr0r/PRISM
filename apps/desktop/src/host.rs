//! The engine inside the app: opening it, what the page may ask, and closing it.

use base64::prelude::{BASE64_STANDARD, Engine as _};
use prism_core::time::Moment;
use prism_engine::error::{Code, Error, Result};
use prism_engine::export::ExportFile;
use prism_engine::rpc::{self, Feed};
use prism_engine::vault::Secret;
use prism_engine::{Engine, Options, backup};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use tauri::ipc::{Channel, InvokeResponseBody, Response};
use tauri::{AppHandle, State, WebviewWindow, Wry};
use tauri_plugin_dialog::{DialogExt, FileDialogBuilder, MessageDialogButtons, MessageDialogKind};
use tokio::sync::oneshot;
use tokio::task::AbortHandle;

use crate::window;

/// How the name of a backup ends.
const BACKUP: &str = "prism-backup";

pub struct Host {
    options: Options,
    engine: tokio::sync::Mutex<Option<Arc<Engine>>>,
    /// What sends events to the page. There is one page, so there is one.
    feed: Mutex<Option<AbortHandle>>,
    /// What keeps the window's frame up to date.
    frame: Mutex<Option<AbortHandle>>,
    leaving: AtomicBool,
}

impl Host {
    pub fn new(options: Options) -> Self {
        Self {
            options,
            engine: tokio::sync::Mutex::default(),
            feed: Mutex::default(),
            frame: Mutex::default(),
            leaving: AtomicBool::new(false),
        }
    }

    pub fn options(&self) -> &Options {
        &self.options
    }

    /// Stop telling the page what happens.
    pub fn hush(&self) {
        replace(&self.feed, None);
    }

    /// The engine, opened when it is needed first. If that fails, the page says why and the
    /// next request tries again: another PRISM may have closed by then.
    pub async fn engine(&self, app: &AppHandle) -> Result<Arc<Engine>> {
        let mut slot = self.engine.lock().await;
        if let Some(engine) = &*slot {
            return Ok(engine.clone());
        }
        let options = self.options.clone();
        let opened = tauri::async_runtime::spawn_blocking(move || Engine::open(options))
            .await
            .map_err(Error::internal)?;
        let engine = opened.inspect_err(|e| {
            tracing::warn!(error = %e, detail = ?e.detail, "the data could not be opened");
        })?;
        tracing::debug!("the engine is ready");
        engine.start_background();
        let frame = tokio::spawn(window::follow(app.clone(), engine.clone()));
        replace(&self.frame, Some(frame.abort_handle()));
        *slot = Some(engine.clone());
        Ok(engine)
    }

    /// Close the engine, do something with its folder, and let the next request open it again.
    async fn without_engine<T, F>(&self, work: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(Options) -> Result<T> + Send + 'static,
    {
        let mut slot = self.engine.lock().await;
        if let Some(engine) = &*slot {
            if engine.running_change().is_some() {
                return Err(Error::new(Code::Busy, "A change is being carried out.")
                    .hint("PRISM always finishes a switch it has started. Try again after that."));
            }
            engine.close(Duration::from_secs(5)).await;
        }
        self.hush();
        replace(&self.frame, None);
        if let Some(engine) = slot.take() {
            // Its files are closed when the last one who uses it is gone.
            let until = Instant::now() + Duration::from_secs(5);
            while Arc::strong_count(&engine) > 1 && Instant::now() < until {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }
        let options = self.options.clone();
        tokio::task::spawn_blocking(move || work(options)).await?
    }
}

fn replace(slot: &Mutex<Option<AbortHandle>>, with: Option<AbortHandle>) {
    let mut slot = slot.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(before) = std::mem::replace(&mut *slot, with) {
        before.abort();
    }
}

/// Everything the page asks goes through the engine's registry, which knows the methods,
/// checks the input and refuses while PRISM is locked.
#[tauri::command]
pub async fn rpc(
    app: AppHandle,
    host: State<'_, Host>,
    method: String,
    input: Value,
) -> Result<Response> {
    let engine = host.engine(&app).await?;
    rpc::dispatch(&engine, &method, input).await.map(Response::new)
}

/// Tell the page what happens, until it asks again or is gone.
#[tauri::command]
pub async fn listen(
    app: AppHandle,
    host: State<'_, Host>,
    channel: Channel<InvokeResponseBody>,
) -> Result<()> {
    let mut feed = Feed::new(host.engine(&app).await?);
    let task = tokio::spawn(async move {
        while let Some(event) = feed.next().await {
            if channel.send(InvokeResponseBody::Json(event)).is_err() {
                return;
            }
        }
    });
    replace(&host.feed, Some(task.abort_handle()));
    Ok(())
}

/// Make a file and save it where the person says. The page never sees a path.
#[tauri::command]
pub async fn save_export(
    app: AppHandle,
    window: WebviewWindow,
    host: State<'_, Host>,
    input: Value,
) -> Result<Option<String>> {
    let engine = host.engine(&app).await?;
    let file = rpc::dispatch(&engine, "exports.build", input).await?;
    let file: ExportFile = serde_json::from_str(&file).map_err(Error::internal)?;
    let bytes = BASE64_STANDARD.decode(file.base64).map_err(Error::internal)?;

    let ending = Path::new(&file.name).extension().and_then(|e| e.to_str()).unwrap_or("txt");
    let kind = format!("{} file", ending.to_uppercase());
    let dialog = app.dialog().file().set_parent(&window).add_filter(kind, &[ending]);
    let Some(path) = where_to(dialog.set_file_name(&file.name)).await? else { return Ok(None) };
    tokio::fs::write(&path, bytes).await.map_err(|e| {
        Error::invalid("The file could not be saved.")
            .hint("Close it if another program has it open, or choose another folder.")
            .detail(e)
    })?;
    Ok(Some(name_of(&path)))
}

async fn where_to(dialog: FileDialogBuilder<Wry>) -> Result<Option<PathBuf>> {
    let (chosen, answer) = oneshot::channel();
    dialog.save_file(move |path| {
        let _ = chosen.send(path);
    });
    answer.await.ok().flatten().map(|p| p.into_path().map_err(Error::internal)).transpose()
}

fn name_of(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Write everything to one encrypted file where the person says.
#[tauri::command]
pub async fn save_backup(
    app: AppHandle,
    window: WebviewWindow,
    host: State<'_, Host>,
    passphrase: String,
    current: Option<String>,
) -> Result<Option<String>> {
    let (passphrase, current) = (Secret::new(passphrase), current.map(Secret::new));
    let engine = host.engine(&app).await?;
    let name = format!("PRISM {}.{BACKUP}", Moment::now().local("%Y-%m-%d"));
    let dialog = app.dialog().file().set_parent(&window).add_filter("PRISM backup", &[BACKUP]);
    let Some(path) = where_to(dialog.set_file_name(name)).await? else { return Ok(None) };
    let name = name_of(&path);
    tokio::task::spawn_blocking(move || {
        engine.back_up(&path, &passphrase, current.as_ref().map(|c| c.as_str()))
    })
    .await??;
    Ok(Some(name))
}

/// Put a backup that the person picks in place of everything here. The page loads again
/// afterwards. The answer says when the backup was made, and nothing if they changed their mind.
#[tauri::command]
pub async fn restore_backup(
    app: AppHandle,
    window: WebviewWindow,
    host: State<'_, Host>,
    passphrase: String,
) -> Result<Option<Moment>> {
    let passphrase = Secret::new(passphrase);
    let (chosen, answer) = oneshot::channel();
    let dialog = app.dialog().file().set_parent(&window).add_filter("PRISM backup", &[BACKUP]);
    dialog.pick_file(move |path| {
        let _ = chosen.send(path);
    });
    let Some(path) = answer.await.ok().flatten() else { return Ok(None) };
    let path = path.into_path().map_err(Error::internal)?;
    let (file, key) = (path.clone(), passphrase.clone());
    // Nothing is closed for a file that turns out to be no good.
    tokio::task::spawn_blocking(move || backup::check(&file, &key)).await??;
    let done =
        host.without_engine(move |options| backup::restore(&options, &path, &passphrase)).await?;
    tracing::info!(made_at = %done.made_at, before = ?done.before, "a backup was restored");
    Ok(Some(done.made_at))
}

/// The person closes PRISM. Ask first if that cuts something off, then let everything end
/// tidily: a switch that a change has started is always finished.
pub async fn leave(app: AppHandle) {
    let host = tauri::Manager::state::<Host>(&app);
    if host.leaving.swap(true, Ordering::AcqRel) {
        return;
    }
    // While it is still being opened there is nothing to lose.
    let engine = host.engine.try_lock().ok().and_then(|e| e.clone());
    if let Some(engine) = engine {
        if let Some(question) = Question::about(&engine)
            && !question.ask(&app).await
        {
            host.leaving.store(false, Ordering::Release);
            return;
        }
        if engine.running_change().is_some() {
            window::say(&app, "PRISM closes when the change is finished");
        }
        engine.close(Duration::from_secs(5)).await;
        // Let go of everything, so that the files are closed.
        host.hush();
        replace(&host.frame, None);
        host.engine.lock().await.take();
    }
    if let Some(window) = window::main(&app) {
        let _ = window.destroy();
    }
    tracing::info!("PRISM ends");
    app.exit(0);
}

struct Question {
    title: &'static str,
    text: String,
    yes: &'static str,
    no: &'static str,
}

impl Question {
    fn about(engine: &Engine) -> Option<Self> {
        let open = engine.terminals().iter().filter(|t| !t.closed).count();
        let terminals = match open {
            0 => None,
            1 => Some("One terminal is open. Its session ends.".to_owned()),
            n => Some(format!("{n} terminals are open. Their sessions end.")),
        };
        if let Some(job) = engine.running_change() {
            let plan = job.plan.map_or_else(|| "A change".into(), |id| format!("Plan {id}"));
            let more = terminals.map(|t| format!("\n\n{t}")).unwrap_or_default();
            return Some(Self {
                title: "A change is being carried out",
                text: format!(
                    "{plan} is on its way. PRISM finishes the switches it has started, leaves \
                     the others as they are, and then closes.{more}"
                ),
                yes: "Finish and close",
                no: "Keep PRISM open",
            });
        }
        terminals.map(|text| Self {
            title: "Close PRISM?",
            text,
            yes: "Close PRISM",
            no: "Keep it open",
        })
    }

    async fn ask(self, app: &AppHandle) -> bool {
        let (said, answer) = oneshot::channel();
        let buttons = MessageDialogButtons::OkCancelCustom(self.yes.into(), self.no.into());
        let mut dialog = app
            .dialog()
            .message(self.text)
            .title(self.title)
            .kind(MessageDialogKind::Warning)
            .buttons(buttons);
        if let Some(window) = window::main(app) {
            dialog = dialog.parent(&window);
        }
        dialog.show(move |yes| {
            let _ = said.send(yes);
        });
        answer.await.unwrap_or(false)
    }
}
