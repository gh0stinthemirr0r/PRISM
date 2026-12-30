//! Everything a window may ask of the engine, by name.
//!
//! One table drives dispatch, the lock, and the TypeScript types the interface is
//! written against, so the three cannot drift apart. Every transport goes through
//! [`dispatch`]; nothing else is reachable from a window.

use futures_util::future::BoxFuture;
use prism_core::config::ConfigDiff;
use prism_core::policy::{Explanation, Pack, Rule};
use prism_core::query::{Field, Record};
use prism_core::time::Moment;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::Arc;
use tokio::sync::broadcast::{Receiver, error::RecvError};
use ts_rs::{Config as TsConfig, TS, TypeVisitor};

use crate::access::AccessPath;
use crate::audit::{Entry, Verification};
use crate::change::{Approver, LiveAccess, Plan, PlanInput, PlanSummary};
use crate::configs::{ConfigChange, ConfigHits, ConfigSearch, ConfigVersion};
use crate::details::{Capacity, DeviceDetail, Hit, PortDetail};
use crate::error::{Code, Error, Result};
use crate::estate::{
    DevicePage, DeviceRef, Exception, Overview, PortPage, PortRef, ReclaimSummary, RuleSummary,
    Search, SiteSummary, Topology, WallDevice,
};
use crate::export::{ExportFile, ExportInput, ReportFile};
use crate::import::ImportPreview;
use crate::inventory::{
    Credential, CredentialInput, DeviceInput, ImportReport, Source, SourceInput,
};
use crate::jobs::Job;
use crate::lab::LabStatus;
use crate::library::{SavedView, Snippet, SnippetInput};
use crate::policies::{ExceptionInput, Parameter, RuleChange, RuleDetail, RuleTrial};
use crate::schedule::{Schedule, ScheduleInput};
use crate::settings::Settings;
use crate::terminal::{
    LineWarning, SerialPort, SessionLog, TerminalInfo, TerminalInput, TerminalReplay, inspect_paste,
};
use crate::tls::{CertificateInfo, inspect};
use crate::workspace::AppStatus;
use crate::{Engine, Event};

/// A list of a hundred thousand switches is still shorter than this.
fn short(text: &str) -> Result<()> {
    if text.len() > 8 * 1024 * 1024 {
        return Err(Error::invalid("This file is too large."));
    }
    Ok(())
}

macro_rules! inputs {
    ($($(#[doc = $help:literal])* $name:ident { $($(#[$attr:meta])* $field:ident: $type:ty),+ $(,)? })+) => {
        $(
            $(#[doc = $help])*
            #[derive(Clone, Deserialize, TS)]
            #[serde(rename_all = "camelCase")]
            #[ts(optional_fields = nullable)]
            pub struct $name { $($(#[$attr])* pub $field: $type),+ }
        )+
    };
}

inputs! {
    Id { id: i64 }
    Ids { ids: Vec<i64> }
    Pasted { text: String }
    Limit { limit: u32 }
    Unlock { passphrase: String }
    ChangePassphrase { current: Option<String>, new: Option<String> }
    StartOver { confirm: String }
    /// How many devices to add to the 24 that are always there.
    LabInput { extra: u32 }
    StopLab { remove: bool }
    HostPort { host: String, port: u16 }
    /// Names and addresses, one switch per line, with or without headings.
    ImportInput { text: String, source_id: Option<i64> }
    /// These devices, or every device that matches. Neither means all.
    CollectInput { ids: Option<Vec<i64>>, query: Option<String> }
    PortInput { device_id: i64, port: String }
    QueryInput { query: String }
    FindInput { text: String, limit: u32 }
    ExplainInput { device_id: i64, port: Option<String>, rule: String }
    PackToggle { id: String, enabled: bool }
    TextId { id: String }
    DiffInput { from: i64, to: i64 }
    ApproveInput { id: i64, approver_id: i64, passphrase: String }
    ApproveCode { id: i64, code: String }
    /// A passphrase makes a key on this computer. A public key belongs to someone who
    /// approves on their own.
    ApproverInput { name: String, passphrase: Option<String>, public_key: Option<String> }
    LiveInput { reason: String, hours: u32 }
    TerminalId { id: u32 }
    TerminalWrite { id: u32, data: String }
    TerminalResize { id: u32, cols: u16, rows: u16 }
    Favorite { id: i64, favorite: bool }
    AuditSearch { text: String, before: Option<i64>, limit: u32 }
}

/// What can be typed into a search box.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct QueryFields {
    pub ports: Vec<Field>,
    pub devices: Vec<Field>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SessionText {
    pub name: String,
    pub text: String,
}

type Reply = BoxFuture<'static, Result<String>>;

pub struct Method {
    pub name: &'static str,
    pub help: &'static str,
    /// Also answers while PRISM is locked.
    pub open: bool,
    run: fn(Arc<Engine>, Value) -> Reply,
    describe: fn(&mut Types) -> (String, String),
}

fn parse<T: DeserializeOwned>(input: Value) -> Result<T> {
    serde_json::from_value(input).map_err(|e| Error::invalid("The request is not valid.").detail(e))
}

/// `blocking` work runs on a thread of its own, because SQLite and analysis do not yield.
macro_rules! methods {
    ($($(#[doc = $help:literal])+ $who:ident $how:ident $name:literal($input:ty) -> $output:ty = |$e:ident, $i:pat_param| $body:expr;)+) => {
        pub const METHODS: &[Method] = &[$(Method {
            name: $name,
            help: concat!($($help),+),
            open: methods!(@who $who),
            run: |engine, input| Box::pin(async move {
                let $i: $input = parse(input)?;
                methods!(@how $how, engine, $output, |$e| $body)
            }),
            describe: |types| (types.name::<$input>(), types.name::<$output>()),
        }),+];
    };
    (@who open) => { true };
    (@who user) => { false };
    (@how blocking, $engine:ident, $output:ty, |$e:ident| $body:expr) => {
        tokio::task::spawn_blocking(move || {
            let $e = &$engine;
            let out: $output = $body?;
            Ok(serde_json::to_string(&out)?)
        })
        .await?
    };
    (@how waiting, $engine:ident, $output:ty, |$e:ident| $body:expr) => {{
        let $e = &$engine;
        let out: $output = $body.await?;
        Ok(serde_json::to_string(&out)?)
    }};
}

methods! {
    /// Version, lock state and what is running.
    open waiting "app.status"(()) -> AppStatus = |e, ()| e.app_status();
    /// Open PRISM with its passphrase.
    open blocking "app.unlock"(Unlock) -> () = |e, i| e.unlock(&zeroize::Zeroizing::new(i.passphrase));
    /// Delete everything encrypted and make a new key. For a forgotten passphrase or a lost key.
    open waiting "app.startOver"(StartOver) -> () = |e, i| e.start_over(&i.confirm);
    /// Close PRISM until the passphrase is entered. Work in progress continues.
    user blocking "app.lock"(()) -> () = |e, ()| e.lock();
    /// Set, change or remove the passphrase.
    user blocking "app.passphrase"(ChangePassphrase) -> () = |e, i| e.change_passphrase(i.current.as_deref(), i.new.as_deref());
    /// All settings.
    user blocking "settings.get"(()) -> Settings = |e, ()| Ok::<_, Error>((*e.settings()).clone());
    /// Replace all settings.
    user blocking "settings.save"(Settings) -> () = |e, i| e.save_settings(i);

    /// Whether the simulated network runs.
    user waiting "lab.status"(()) -> LabStatus = |e, ()| async { Ok::<_, Error>(e.lab_status().await) };
    /// Bring up the simulated network and connect to it.
    user waiting "lab.start"(LabInput) -> LabStatus = |e, i| e.start_lab(prism_lab::Options { extra: i.extra.min(476) as usize, ..prism_lab::Options::default() });
    /// Stop the simulated network, and remove its data if asked.
    user waiting "lab.stop"(StopLab) -> LabStatus = |e, i| e.stop_lab(i.remove);
    /// Change a simulated device behind PRISM's back. Says what was changed.
    user waiting "lab.tamper"(Id) -> String = |e, i| e.tamper_lab(i.id);

    /// Credentials, without their secrets.
    user blocking "credentials.list"(()) -> Vec<Credential> = |e, ()| e.credentials();
    /// Add or change a credential. Secrets that are left out stay as they are.
    user blocking "credentials.save"(CredentialInput) -> i64 = |e, i| e.save_credential(i);
    /// Delete a credential.
    user blocking "credentials.remove"(Id) -> () = |e, i| e.remove_credential(i.id);

    /// Where devices come from.
    user blocking "sources.list"(()) -> Vec<Source> = |e, ()| e.sources();
    /// Add or change a source.
    user blocking "sources.save"(SourceInput) -> i64 = |e, i| e.save_source(i);
    /// Delete a source and its devices.
    user blocking "sources.remove"(Id) -> () = |e, i| e.remove_source(i.id);
    /// Read the device list of a source again.
    user blocking "sources.sync"(Id) -> Job = |e, i| e.sync_source(i.id);
    /// Look at a server's certificate before trusting it.
    user waiting "sources.inspect"(HostPort) -> CertificateInfo = |e, i| { let _ = e; inspect(i.host, i.port) };

    /// Devices that match, with counts.
    user blocking "devices.list"(Search) -> DevicePage = |e, i| { let stale = e.settings().guard.stale_after_hours; e.estate().devices(&i, stale, Moment::now()) };
    /// Everything about one device.
    user blocking "devices.get"(Id) -> DeviceDetail = |e, i| e.device_detail(i.id);
    /// Add a device, or change what is entered by hand.
    user blocking "devices.save"(DeviceInput) -> i64 = |e, i| e.save_device(i);
    /// Delete devices and everything collected from them.
    user blocking "devices.remove"(Ids) -> () = |e, i| e.remove_devices(&i.ids);
    /// Add devices from a list.
    user blocking "devices.import"(ImportInput) -> ImportReport = |e, i| { short(&i.text)?; e.import_devices(&i.text, i.source_id) };
    /// What a list would add, without adding it.
    user blocking "devices.readList"(ImportInput) -> ImportPreview = |e, i| { short(&i.text)?; e.preview_import(&i.text, i.source_id) };
    /// Read configuration and state from devices.
    user blocking "devices.collect"(CollectInput) -> Job = |e, i| e.collect_some(i.ids, i.query.as_deref());
    /// Accept a device's new SSH identity.
    user blocking "devices.trust"(Id) -> () = |e, i| e.trust_host_key(i.id);
    /// See which management services a device offers.
    user waiting "devices.access"(Id) -> Vec<AccessPath> = |e, i| e.check_access(i.id);

    /// Ports that match, with counts.
    user blocking "ports.list"(Search) -> PortPage = |e, i| e.estate().ports(&i, &e.policy());
    /// Everything about one port.
    user blocking "ports.get"(PortInput) -> PortDetail = |e, i| e.port_detail(i.device_id, &i.port);

    /// The state of the whole network.
    user blocking "estate.overview"(()) -> Overview = |e, ()| e.overview();
    /// Every port, compact, for drawing them all at once.
    user blocking "estate.wall"(QueryInput) -> Vec<WallDevice> = |e, i| { let stale = e.settings().guard.stale_after_hours; e.estate().wall(&i.query, &e.policy(), stale, Moment::now()) };
    /// Devices and the links between them.
    user blocking "estate.topology"(()) -> Topology = |e, ()| { let stale = e.settings().guard.stale_after_hours; Ok::<_, Error>(e.estate().topology(stale, Moment::now())) };
    /// Sites with their totals.
    user blocking "estate.sites"(()) -> Vec<SiteSummary> = |e, ()| Ok::<_, Error>(e.estate().sites());
    /// Unused ports by site, and what speaks against taking some of them back.
    user blocking "estate.reclaim"(()) -> ReclaimSummary = |e, ()| Ok::<_, Error>(e.estate().reclaim(e.settings().guard.min_idle_days));
    /// Port use, models and VLANs over time.
    user blocking "estate.capacity"(()) -> Capacity = |e, ()| e.capacity();
    /// Search devices, sites, ports and addresses at once.
    user blocking "estate.find"(FindInput) -> Vec<Hit> = |e, i| Ok::<_, Error>(e.find(&i.text, i.limit as usize));
    /// Fields that searches understand.
    user blocking "query.fields"(()) -> QueryFields = |e, ()| { let _ = e; Ok::<_, Error>(QueryFields { ports: PortRef::FIELDS.to_vec(), devices: DeviceRef::FIELDS.to_vec() }) };

    /// Policy packs with their rules.
    user blocking "policy.packs"(()) -> Vec<Pack> = |e, ()| e.packs();
    /// How every rule comes out.
    user blocking "policy.rules"(()) -> Vec<RuleSummary> = |e, ()| Ok::<_, Error>(e.estate().rules(&e.policy()));
    /// One rule and the devices it concerns.
    user blocking "policy.rule"(TextId) -> RuleDetail = |e, i| e.rule_detail(&i.id);
    /// Why a rule passes or fails, with the lines that show it.
    user blocking "policy.explain"(ExplainInput) -> Explanation = |e, i| e.explain(i.device_id, i.port.as_deref(), &i.rule);
    /// Turn a rule on or off, or change its severity.
    user blocking "policy.changeRule"(RuleChange) -> () = |e, i| e.change_rule(&i);
    /// Turn a pack on or off.
    user blocking "policy.enablePack"(PackToggle) -> () = |e, i| e.enable_pack(&i.id, i.enabled);
    /// Add or replace a custom pack.
    user blocking "policy.savePack"(Pack) -> () = |e, i| e.save_pack(i);
    /// Delete a custom pack.
    user blocking "policy.removePack"(TextId) -> () = |e, i| e.remove_pack(&i.id);
    /// Run a rule without saving it.
    user blocking "policy.try"(Rule) -> RuleTrial = |e, i| e.try_rule(i);
    /// Site values that fixes need.
    user blocking "policy.parameters"(()) -> Vec<Parameter> = |e, ()| e.parameters();
    /// Accepted deviations.
    user blocking "exceptions.list"(()) -> Vec<Exception> = |e, ()| Ok::<_, Error>((*e.exceptions()).clone());
    /// Accept a deviation or protect a port.
    user blocking "exceptions.add"(ExceptionInput) -> i64 = |e, i| e.add_exception(&i);
    /// End an exception.
    user blocking "exceptions.remove"(Id) -> () = |e, i| e.remove_exception(i.id);

    /// Stored configurations of a device, newest first.
    user blocking "configs.versions"(Id) -> Vec<ConfigVersion> = |e, i| e.config_versions(i.id);
    /// Latest configuration changes anywhere.
    user blocking "configs.changes"(Limit) -> Vec<ConfigChange> = |e, i| e.config_changes(i.limit);
    /// A stored configuration, secrets hidden.
    user blocking "configs.text"(Id) -> String = |e, i| e.config_text(i.id);
    /// The difference between two stored configurations.
    user blocking "configs.diff"(DiffInput) -> ConfigDiff = |e, i| e.config_diff(i.from, i.to);
    /// Search the newest configuration of every device.
    user blocking "configs.search"(ConfigSearch) -> ConfigHits = |e, i| e.search_configs(&i);

    /// Plans, newest first.
    user blocking "plans.list"(Limit) -> Vec<PlanSummary> = |e, i| e.plans(i.limit);
    /// One plan with its commands, approval and outcome.
    user blocking "plans.get"(Id) -> Plan = |e, i| e.plan(i.id);
    /// Work out a change. Nothing is sent to any device.
    user blocking "plans.create"(PlanInput) -> Plan = |e, i| e.create_plan(&i);
    /// Give up on a plan that has not started.
    user blocking "plans.cancel"(Id) -> Plan = |e, i| e.cancel_plan(i.id);
    /// Make the same plan again from today's configuration.
    user blocking "plans.renew"(Id) -> Plan = |e, i| e.renew_plan(i.id);
    /// Plan the way back from a finished change.
    user blocking "plans.undo"(Id) -> Plan = |e, i| e.undo_plan(i.id);
    /// Try a plan on private simulated copies of its devices.
    user blocking "plans.rehearse"(Id) -> Job = |e, i| e.rehearse_plan(i.id);
    /// Approve a plan that only touches simulated devices.
    user blocking "plans.approveLab"(Id) -> Plan = |e, i| e.approve_lab_plan(i.id);
    /// Approve with an approver's passphrase, entered by the approver.
    user blocking "plans.approve"(ApproveInput) -> Plan = |e, i| e.approve_plan(i.id, i.approver_id, &zeroize::Zeroizing::new(i.passphrase));
    /// Approve with a code signed on another computer.
    user blocking "plans.approveCode"(ApproveCode) -> Plan = |e, i| e.approve_with_code(i.id, &i.code);
    /// Carry out an approved plan.
    user blocking "plans.run"(Id) -> Job = |e, i| e.run_plan(i.id);
    /// People who may approve changes.
    user blocking "approvers.list"(()) -> Vec<Approver> = |e, ()| e.approvers();
    /// Add someone who may approve changes.
    user blocking "approvers.add"(ApproverInput) -> i64 = |e, i| e.add_approver(&i.name, i.passphrase.as_deref(), i.public_key.as_deref());
    /// Stop accepting someone's approvals.
    user blocking "approvers.revoke"(Id) -> () = |e, i| e.revoke_approver(i.id);
    /// Whether real devices may be changed, and until when.
    user blocking "live.get"(()) -> Option<LiveAccess> = |e, ()| e.live();
    /// Allow changes to real devices for some hours.
    user blocking "live.allow"(LiveInput) -> LiveAccess = |e, i| e.allow_live(&i.reason, i.hours);
    /// Stop allowing changes to real devices.
    user blocking "live.stop"(()) -> () = |e, ()| e.stop_live();

    /// Work in progress and recently finished.
    user blocking "jobs.list"(Limit) -> Vec<Job> = |e, i| e.list_jobs(i.limit);
    /// One job.
    user blocking "jobs.get"(Id) -> Job = |e, i| e.job(i.id);
    /// Ask a job to stop.
    user blocking "jobs.cancel"(Id) -> () = |e, i| e.cancel_job(i.id);
    /// Work that happens on its own.
    user blocking "schedules.list"(()) -> Vec<Schedule> = |e, ()| e.schedules();
    /// The next times a schedule would run.
    user blocking "schedules.preview"(ScheduleInput) -> Vec<Moment> = |e, i| e.preview_schedule(&i);
    /// Add or change a schedule.
    user blocking "schedules.save"(ScheduleInput) -> i64 = |e, i| e.save_schedule(&i);
    /// Delete a schedule.
    user blocking "schedules.remove"(Id) -> () = |e, i| e.remove_schedule(i.id);
    /// Run a schedule now.
    user blocking "schedules.run"(Id) -> Job = |e, i| e.run_schedule(i.id);

    /// Open terminals.
    user blocking "terminals.list"(()) -> Vec<TerminalInfo> = |e, ()| Ok::<_, Error>(e.terminals());
    /// Open a terminal over SSH or a serial port.
    user waiting "terminals.open"(TerminalInput) -> TerminalInfo = |e, i| e.open_terminal(i);
    /// Send what was typed.
    user blocking "terminals.write"(TerminalWrite) -> () = |e, i| e.write_terminal(i.id, &i.data);
    /// Tell the device how large the window is.
    user blocking "terminals.resize"(TerminalResize) -> () = |e, i| e.resize_terminal(i.id, i.cols, i.rows);
    /// Type the stored enable secret.
    user blocking "terminals.enable"(TerminalId) -> () = |e, i| e.send_enable(i.id);
    /// What a terminal has shown so far.
    user blocking "terminals.attach"(TerminalId) -> TerminalReplay = |e, i| e.attach_terminal(i.id);
    /// Close a terminal.
    user blocking "terminals.close"(TerminalId) -> () = |e, i| e.close_terminal(i.id);
    /// Serial ports of this computer.
    user blocking "terminals.serial"(()) -> Vec<SerialPort> = |e, ()| e.serial_ports();
    /// Lines that deserve a second look before they are pasted.
    user blocking "terminals.inspect"(Pasted) -> Vec<LineWarning> = |e, i| { let _ = e; Ok::<_, Error>(inspect_paste(&i.text)) };
    /// Recorded terminal sessions.
    user blocking "sessions.list"(()) -> Vec<SessionLog> = |e, ()| e.session_logs();
    /// The text of a recording.
    user blocking "sessions.get"(Id) -> SessionText = |e, i| e.session_log(i.id).map(|(name, text)| SessionText { name, text });
    /// Delete a recording.
    user blocking "sessions.remove"(Id) -> () = |e, i| e.remove_session_log(i.id);

    /// Command snippets.
    user blocking "snippets.list"(()) -> Vec<Snippet> = |e, ()| e.snippets();
    /// Add or change a snippet of your own.
    user blocking "snippets.save"(SnippetInput) -> i64 = |e, i| e.save_snippet(&i);
    /// Mark a snippet as a favorite.
    user blocking "snippets.favor"(Favorite) -> () = |e, i| e.favor_snippet(i.id, i.favorite);
    /// Delete a snippet of your own.
    user blocking "snippets.remove"(Id) -> () = |e, i| e.remove_snippet(i.id);
    /// Saved searches.
    user blocking "views.list"(()) -> Vec<SavedView> = |e, ()| e.views();
    /// Save a search under a name.
    user blocking "views.save"(SavedView) -> i64 = |e, i| e.save_view(&i);
    /// Delete a saved search.
    user blocking "views.remove"(Id) -> () = |e, i| e.remove_view(i.id);

    /// Audit entries, newest first.
    user blocking "audit.list"(AuditSearch) -> Vec<Entry> = |e, i| e.audit.list(&i.text, i.before, i.limit);
    /// Check that nothing in the audit log was changed or removed.
    user blocking "audit.verify"(()) -> Verification = |e, ()| e.audit.verify();
    /// Make a file for people or other systems.
    user blocking "exports.build"(ExportInput) -> ExportFile = |e, i| e.build_export(&i);
    /// Reports that schedules have written.
    user blocking "reports.list"(()) -> Vec<ReportFile> = |e, ()| e.reports();
}

/// Answer one request with JSON.
pub async fn dispatch(engine: &Arc<Engine>, method: &str, input: Value) -> Result<String> {
    let method =
        METHODS.iter().find(|m| m.name == method).ok_or_else(|| Error::missing("method"))?;
    if !method.open {
        if engine.vault.is_locked() {
            return Err(Error::new(Code::Locked, "PRISM is locked.")
                .hint("Unlock it with your passphrase to continue."));
        }
        if engine.vault.is_broken() {
            return Err(Error::new(Code::Locked, "The key for this data is missing."));
        }
    }
    (method.run)(engine.clone(), input).await.map_err(|e| e.noted(method.name))
}

/// What a window may see of an event. A locked window learns nothing but that.
fn visible(engine: &Engine, event: &Event) -> bool {
    matches!(event, Event::Lock { .. }) || !engine.vault.is_locked()
}

/// What a window is told as it happens, as JSON.
pub struct Feed {
    engine: Arc<Engine>,
    receiver: Receiver<Event>,
}

impl Feed {
    pub fn new(engine: Arc<Engine>) -> Self {
        Self { receiver: engine.subscribe(), engine }
    }

    pub async fn next(&mut self) -> Option<String> {
        let event = loop {
            match self.receiver.recv().await {
                Ok(e) if visible(&self.engine, &e) => break e,
                Ok(_) => {}
                // Too slow to keep up. The window reads everything again.
                Err(RecvError::Lagged(_)) => break Event::Changed { what: "everything".into() },
                Err(RecvError::Closed) => return None,
            }
        };
        serde_json::to_string(&event).ok()
    }
}

// ──────────────────────────────── TypeScript ────────────────────────────────

struct Types {
    config: TsConfig,
    found: BTreeMap<String, String>,
}

impl Types {
    fn name<T: TS + 'static + ?Sized>(&mut self) -> String {
        self.visit::<T>();
        T::name(&self.config)
    }
}

impl TypeVisitor for Types {
    fn visit<T: TS + 'static + ?Sized>(&mut self) {
        // `Vec`, `Option` and `Box` have no name of their own. Look at what they hold.
        if T::output_path().is_none() {
            return T::visit_generics(self);
        }
        let name = T::ident(&self.config);
        let text = format!("{}export {}\n", T::docs().unwrap_or_default(), T::decl(&self.config));
        if let Some(known) = self.found.get(&name) {
            assert!(*known == text, "two different types are called {name}");
            return;
        }
        self.found.insert(name, text);
        T::visit_generics(self);
        T::visit_dependencies(self);
    }
}

/// The whole interface as TypeScript.
pub fn typescript() -> String {
    let mut types =
        Types { config: TsConfig::new().with_large_int("number"), found: BTreeMap::new() };
    let mut api = String::from(
        "/** Every method, with what goes in and what comes out. */\nexport interface Api {\n",
    );
    for m in METHODS {
        let (input, output) = (m.describe)(&mut types);
        api.push_str(&format!(
            "  /** {} */\n  '{}': {{ in: {input}; out: {output} }};\n",
            m.help.trim(),
            m.name
        ));
    }
    api.push_str("}\n");
    types.visit::<Event>();
    types.visit::<Error>();
    let mut out = String::from(
        "// Generated from crates/prism-engine/src/rpc.rs. Do not edit: run `cargo run -p prism-cli -- types`.\n\n",
    );
    out.push_str(&api);
    for text in types.found.values() {
        out.push('\n');
        out.push_str(text);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::KeyStore;
    use crate::{Engine, Options};
    use serde_json::json;
    use std::collections::BTreeSet;

    #[test]
    fn names_are_unique_and_only_the_door_is_open() {
        let names: BTreeSet<_> = METHODS.iter().map(|m| m.name).collect();
        assert_eq!(names.len(), METHODS.len());
        let open: Vec<_> = METHODS.iter().filter(|m| m.open).map(|m| m.name).collect();
        assert_eq!(
            open,
            ["app.status", "app.unlock", "app.startOver"],
            "everything else needs an unlocked PRISM"
        );
    }

    #[test]
    fn the_generated_types_are_complete() {
        let text = typescript();
        if let Ok(path) = std::env::var("PRISM_TYPES") {
            std::fs::write(path, &text).unwrap();
        }
        for name in ["PortDetail", "Settings", "EngineEvent", "Failure", "PlanInput", "Check"] {
            assert!(text.contains(&format!("export type {name} =")), "{name} is missing");
        }
        assert!(!text.contains("bigint"), "JSON has no big integers");
        // Every named type that is used is also declared.
        let word = regex::Regex::new(r"\b[A-Z][A-Za-z]+\b").unwrap();
        let code = regex::Regex::new(r#"(?s)/\*.*?\*/|//[^\n]*|"[^"]*""#)
            .unwrap()
            .replace_all(&text, "")
            .into_owned();
        let known = ["Array", "Record", "Api", "Partial"];
        for m in word.find_iter(&code) {
            let name = m.as_str();
            let declared = known.contains(&name) || text.contains(&format!("export type {name} ="));
            assert!(declared, "{name} is used but not declared");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_locked_window_gets_nothing_until_it_is_unlocked() {
        let dir = tempfile::tempdir().unwrap();
        let keys = KeyStore::memory();
        let engine = Engine::open(Options::at(dir.path(), keys.clone())).unwrap();
        let call =
            |e: Arc<Engine>, m: &'static str, i: Value| async move { dispatch(&e, m, i).await };

        assert_eq!(
            call(engine.clone(), "no.such", Value::Null).await.unwrap_err().code,
            Code::NotFound
        );
        assert_eq!(
            call(engine.clone(), "devices.get", json!({ "id": "x" })).await.unwrap_err().code,
            Code::Invalid
        );
        assert!(
            call(engine.clone(), "app.lock", Value::Null).await.is_err(),
            "there is no passphrase to open it again"
        );

        let pass = "correct horse battery";
        call(engine.clone(), "app.passphrase", json!({ "new": pass })).await.unwrap();
        call(engine.clone(), "app.lock", Value::Null).await.unwrap();
        for m in METHODS.iter().filter(|m| !m.open) {
            assert_eq!(
                dispatch(&engine, m.name, Value::Null).await.unwrap_err().code,
                Code::Locked,
                "{}",
                m.name
            );
        }
        let status: Value =
            serde_json::from_str(&call(engine.clone(), "app.status", Value::Null).await.unwrap())
                .unwrap();
        assert_eq!(
            (status["locked"].as_bool(), status["dataFolder"].as_str()),
            (Some(true), Some(""))
        );
        assert!(
            !visible(&engine, &Event::Changed { what: "x".into() })
                && visible(&engine, &Event::Lock { locked: true })
        );

        // After a restart nothing can be decrypted until the passphrase is entered.
        engine.close(std::time::Duration::from_secs(5)).await;
        let engine = Engine::open(Options::at(dir.path(), keys)).unwrap();
        assert!(!engine.vault.is_ready());
        assert_eq!(
            call(engine.clone(), "app.unlock", json!({ "passphrase": "wrong" }))
                .await
                .unwrap_err()
                .code,
            Code::AuthFailed
        );
        call(engine.clone(), "app.unlock", json!({ "passphrase": pass })).await.unwrap();
        assert!(call(engine.clone(), "settings.get", Value::Null).await.is_ok());
        let log = engine.audit.verify().unwrap();
        assert!(
            log.intact && log.unsigned >= 1,
            "the failed attempt was written before the key was there: {log:?}"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn starting_over_keeps_the_audit_chain_and_loses_the_secrets() {
        let dir = tempfile::tempdir().unwrap();
        let engine = Engine::open(Options::at(dir.path(), KeyStore::memory())).unwrap();
        let credential = json!({ "name": "Core", "username": "ops", "password": "s3cret-value" });
        dispatch(&engine, "credentials.save", credential).await.unwrap();
        engine.close(std::time::Duration::from_secs(5)).await;

        // The same files with another computer's key store.
        let engine = Engine::open(Options::at(dir.path(), KeyStore::memory())).unwrap();
        assert!(engine.vault.is_broken());
        assert_eq!(
            dispatch(&engine, "credentials.list", Value::Null).await.unwrap_err().code,
            Code::Locked
        );
        assert!(dispatch(&engine, "app.startOver", json!({ "confirm": "yes" })).await.is_err());
        dispatch(&engine, "app.startOver", json!({ "confirm": "Start over" })).await.unwrap();
        assert_eq!(dispatch(&engine, "credentials.list", Value::Null).await.unwrap(), "[]");
        let log = engine.audit.verify().unwrap();
        assert!(log.intact, "{log:?}");
        assert!(log.unsigned >= 1, "older signatures cannot be checked any more, and it says so");

        // Hiding a change behind a made-up reset does not work without the key.
        engine.store.with(|c| {
            c.execute_batch("DROP TRIGGER audit_no_update; UPDATE audit SET actor = 'someone' WHERE seq = 1;")?;
            Ok(())
        }).unwrap();
        assert!(!engine.audit.verify().unwrap().intact);
    }
}
