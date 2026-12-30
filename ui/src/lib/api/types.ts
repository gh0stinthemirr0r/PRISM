// Generated from crates/prism-engine/src/rpc.rs. Do not edit: run `cargo run -p prism-cli -- types`.

/** Every method, with what goes in and what comes out. */
export interface Api {
  /** Version, lock state and what is running. */
  'app.status': { in: null; out: AppStatus };
  /** Open PRISM with its passphrase. */
  'app.unlock': { in: Unlock; out: null };
  /** Delete everything encrypted and make a new key. For a forgotten passphrase or a lost key. */
  'app.startOver': { in: StartOver; out: null };
  /** Close PRISM until the passphrase is entered. Work in progress continues. */
  'app.lock': { in: null; out: null };
  /** Set, change or remove the passphrase. */
  'app.passphrase': { in: ChangePassphrase; out: null };
  /** All settings. */
  'settings.get': { in: null; out: Settings };
  /** Replace all settings. */
  'settings.save': { in: Settings; out: null };
  /** Whether the simulated network runs. */
  'lab.status': { in: null; out: LabStatus };
  /** Bring up the simulated network and connect to it. */
  'lab.start': { in: LabInput; out: LabStatus };
  /** Stop the simulated network, and remove its data if asked. */
  'lab.stop': { in: StopLab; out: LabStatus };
  /** Change a simulated device behind PRISM's back. Says what was changed. */
  'lab.tamper': { in: Id; out: string };
  /** Credentials, without their secrets. */
  'credentials.list': { in: null; out: Array<Credential> };
  /** Add or change a credential. Secrets that are left out stay as they are. */
  'credentials.save': { in: CredentialInput; out: number };
  /** Delete a credential. */
  'credentials.remove': { in: Id; out: null };
  /** Where devices come from. */
  'sources.list': { in: null; out: Array<Source> };
  /** Add or change a source. */
  'sources.save': { in: SourceInput; out: number };
  /** Delete a source and its devices. */
  'sources.remove': { in: Id; out: null };
  /** Read the device list of a source again. */
  'sources.sync': { in: Id; out: Job };
  /** Look at a server's certificate before trusting it. */
  'sources.inspect': { in: HostPort; out: CertificateInfo };
  /** Devices that match, with counts. */
  'devices.list': { in: Search; out: DevicePage };
  /** Everything about one device. */
  'devices.get': { in: Id; out: DeviceDetail };
  /** Add a device, or change what is entered by hand. */
  'devices.save': { in: DeviceInput; out: number };
  /** Delete devices and everything collected from them. */
  'devices.remove': { in: Ids; out: null };
  /** Add devices from a list. */
  'devices.import': { in: ImportInput; out: ImportReport };
  /** What a list would add, without adding it. */
  'devices.readList': { in: ImportInput; out: ImportPreview };
  /** Read configuration and state from devices. */
  'devices.collect': { in: CollectInput; out: Job };
  /** Accept a device's new SSH identity. */
  'devices.trust': { in: Id; out: null };
  /** See which management services a device offers. */
  'devices.access': { in: Id; out: Array<AccessPath> };
  /** Ports that match, with counts. */
  'ports.list': { in: Search; out: PortPage };
  /** Everything about one port. */
  'ports.get': { in: PortInput; out: PortDetail };
  /** The state of the whole network. */
  'estate.overview': { in: null; out: Overview };
  /** Every port, compact, for drawing them all at once. */
  'estate.wall': { in: QueryInput; out: Array<WallDevice> };
  /** Devices and the links between them. */
  'estate.topology': { in: null; out: Topology };
  /** Sites with their totals. */
  'estate.sites': { in: null; out: Array<SiteSummary> };
  /** Unused ports by site, and what speaks against taking some of them back. */
  'estate.reclaim': { in: null; out: ReclaimSummary };
  /** Port use, models and VLANs over time. */
  'estate.capacity': { in: null; out: Capacity };
  /** Search devices, sites, ports and addresses at once. */
  'estate.find': { in: FindInput; out: Array<Hit> };
  /** Fields that searches understand. */
  'query.fields': { in: null; out: QueryFields };
  /** Policy packs with their rules. */
  'policy.packs': { in: null; out: Array<Pack> };
  /** How every rule comes out. */
  'policy.rules': { in: null; out: Array<RuleSummary> };
  /** One rule and the devices it concerns. */
  'policy.rule': { in: TextId; out: RuleDetail };
  /** Why a rule passes or fails, with the lines that show it. */
  'policy.explain': { in: ExplainInput; out: Explanation };
  /** Turn a rule on or off, or change its severity. */
  'policy.changeRule': { in: RuleChange; out: null };
  /** Turn a pack on or off. */
  'policy.enablePack': { in: PackToggle; out: null };
  /** Add or replace a custom pack. */
  'policy.savePack': { in: Pack; out: null };
  /** Delete a custom pack. */
  'policy.removePack': { in: TextId; out: null };
  /** Run a rule without saving it. */
  'policy.try': { in: Rule; out: RuleTrial };
  /** Site values that fixes need. */
  'policy.parameters': { in: null; out: Array<Parameter> };
  /** Accepted deviations. */
  'exceptions.list': { in: null; out: Array<Exception> };
  /** Accept a deviation or protect a port. */
  'exceptions.add': { in: ExceptionInput; out: number };
  /** End an exception. */
  'exceptions.remove': { in: Id; out: null };
  /** Stored configurations of a device, newest first. */
  'configs.versions': { in: Id; out: Array<ConfigVersion> };
  /** Latest configuration changes anywhere. */
  'configs.changes': { in: Limit; out: Array<ConfigChange> };
  /** A stored configuration, secrets hidden. */
  'configs.text': { in: Id; out: string };
  /** The difference between two stored configurations. */
  'configs.diff': { in: DiffInput; out: ConfigDiff };
  /** Search the newest configuration of every device. */
  'configs.search': { in: ConfigSearch; out: ConfigHits };
  /** Plans, newest first. */
  'plans.list': { in: Limit; out: Array<PlanSummary> };
  /** One plan with its commands, approval and outcome. */
  'plans.get': { in: Id; out: Plan };
  /** Work out a change. Nothing is sent to any device. */
  'plans.create': { in: PlanInput; out: Plan };
  /** Give up on a plan that has not started. */
  'plans.cancel': { in: Id; out: Plan };
  /** Make the same plan again from today's configuration. */
  'plans.renew': { in: Id; out: Plan };
  /** Plan the way back from a finished change. */
  'plans.undo': { in: Id; out: Plan };
  /** Try a plan on private simulated copies of its devices. */
  'plans.rehearse': { in: Id; out: Job };
  /** Approve a plan that only touches simulated devices. */
  'plans.approveLab': { in: Id; out: Plan };
  /** Approve with an approver's passphrase, entered by the approver. */
  'plans.approve': { in: ApproveInput; out: Plan };
  /** Approve with a code signed on another computer. */
  'plans.approveCode': { in: ApproveCode; out: Plan };
  /** Carry out an approved plan. */
  'plans.run': { in: Id; out: Job };
  /** People who may approve changes. */
  'approvers.list': { in: null; out: Array<Approver> };
  /** Add someone who may approve changes. */
  'approvers.add': { in: ApproverInput; out: number };
  /** Stop accepting someone's approvals. */
  'approvers.revoke': { in: Id; out: null };
  /** Whether real devices may be changed, and until when. */
  'live.get': { in: null; out: LiveAccess | null };
  /** Allow changes to real devices for some hours. */
  'live.allow': { in: LiveInput; out: LiveAccess };
  /** Stop allowing changes to real devices. */
  'live.stop': { in: null; out: null };
  /** Work in progress and recently finished. */
  'jobs.list': { in: Limit; out: Array<Job> };
  /** One job. */
  'jobs.get': { in: Id; out: Job };
  /** Ask a job to stop. */
  'jobs.cancel': { in: Id; out: null };
  /** Work that happens on its own. */
  'schedules.list': { in: null; out: Array<Schedule> };
  /** The next times a schedule would run. */
  'schedules.preview': { in: ScheduleInput; out: Array<string> };
  /** Add or change a schedule. */
  'schedules.save': { in: ScheduleInput; out: number };
  /** Delete a schedule. */
  'schedules.remove': { in: Id; out: null };
  /** Run a schedule now. */
  'schedules.run': { in: Id; out: Job };
  /** Open terminals. */
  'terminals.list': { in: null; out: Array<TerminalInfo> };
  /** Open a terminal over SSH or a serial port. */
  'terminals.open': { in: TerminalInput; out: TerminalInfo };
  /** Send what was typed. */
  'terminals.write': { in: TerminalWrite; out: null };
  /** Tell the device how large the window is. */
  'terminals.resize': { in: TerminalResize; out: null };
  /** Type the stored enable secret. */
  'terminals.enable': { in: TerminalId; out: null };
  /** What a terminal has shown so far. */
  'terminals.attach': { in: TerminalId; out: TerminalReplay };
  /** Close a terminal. */
  'terminals.close': { in: TerminalId; out: null };
  /** Serial ports of this computer. */
  'terminals.serial': { in: null; out: Array<SerialPort> };
  /** Lines that deserve a second look before they are pasted. */
  'terminals.inspect': { in: Pasted; out: Array<LineWarning> };
  /** Recorded terminal sessions. */
  'sessions.list': { in: null; out: Array<SessionLog> };
  /** The text of a recording. */
  'sessions.get': { in: Id; out: SessionText };
  /** Delete a recording. */
  'sessions.remove': { in: Id; out: null };
  /** Command snippets. */
  'snippets.list': { in: null; out: Array<Snippet> };
  /** Add or change a snippet of your own. */
  'snippets.save': { in: SnippetInput; out: number };
  /** Mark a snippet as a favorite. */
  'snippets.favor': { in: Favorite; out: null };
  /** Delete a snippet of your own. */
  'snippets.remove': { in: Id; out: null };
  /** Saved searches. */
  'views.list': { in: null; out: Array<SavedView> };
  /** Save a search under a name. */
  'views.save': { in: SavedView; out: number };
  /** Delete a saved search. */
  'views.remove': { in: Id; out: null };
  /** Audit entries, newest first. */
  'audit.list': { in: AuditSearch; out: Array<Entry> };
  /** Check that nothing in the audit log was changed or removed. */
  'audit.verify': { in: null; out: Verification };
  /** Make a file for people or other systems. */
  'exports.build': { in: ExportInput; out: ExportFile };
  /** Reports that schedules have written. */
  'reports.list': { in: null; out: Array<ReportFile> };
}

export type AccessPath = { service: string, port: number, reach: Reach, verdict: Verdict, detail: string, };

/**
 * Elapsed time as the device reports it.
 */
export type Age = { "kind": "never" } | { "kind": "ago", "secs": number };

/**
 * The algorithms that one device may use.
 */
export type AlgorithmChoice = "default" | "modern" | "compatible" | "legacy";

/**
 * How old an algorithm may be before PRISM refuses to use it.
 */
export type Algorithms = "modern" | "compatible" | "legacy";

/**
 * The first thing a window asks for. While PRISM is locked it says little else.
 */
export type AppStatus = { version: string, locked: boolean, 
/**
 * The key for this data is missing from the operating system's credential store.
 */
broken: boolean, hasPassphrase: boolean, theme: Theme, lockAfterMinutes: number, actor: string, devices: number, collected: number, lab: LabStatus, live: LiveAccess | null, dataFolder: string, lastBackup: string | null, };

export type Approval = { approver: string, at: string, expiresAt: string, 
/**
 * Missing only for lab plans, which their author may approve.
 */
publicKey: string | null, signature: string | null, };

export type ApproveCode = { id: number, code: string, };

export type ApproveInput = { id: number, approverId: number, passphrase: string, };

export type Approver = { id: number, name: string, publicKey: string, 
/**
 * The private key is somewhere else, and approvals arrive as codes.
 */
external: boolean, createdAt: string, revokedAt: string | null, };

/**
 * A passphrase makes a key on this computer. A public key belongs to someone who
 * approves on their own.
 */
export type ApproverInput = { name: string, passphrase?: string | null, publicKey?: string | null, };

/**
 * Something worth a person's time, with the search that shows it.
 */
export type Attention = { id: string, severity: Severity, title: string, detail: string, count: number, 
/**
 * Where to go: a page and the query to open it with.
 */
page: string, query: string, };

export type AuditSearch = { text: string, before?: number | null, limit: number, };

export type AuthSession = { mac: string, method: string, domain: string, authorized: boolean, };

export type Capacity = { sites: Array<SiteSummary>, models: Array<ModelRow>, 
/**
 * Share of edge ports in use, per site and day.
 */
trends: Array<Trend>, vlans: Array<VlanRow>, };

export type CertificateInfo = { sha256: string, subject: string, issuer: string, names: Array<string>, notBefore: string, notAfter: string, expired: boolean, selfSigned: boolean, 
/**
 * Whether this computer would trust it without any help.
 */
trusted: boolean, };

export type ChangePassphrase = { current?: string | null, new?: string | null, };

export type ChangeRules = { 
/**
 * Write the startup configuration once a change has been verified.
 */
saveAfterVerify: boolean, 
/**
 * Devices changed at the same time within a wave.
 */
concurrency: number, 
/**
 * The most devices one plan may touch.
 */
maxDevices: number, 
/**
 * Time to notice trouble and cancel before the next wave starts. The lab skips it.
 */
pauseBetweenWavesSecs: number, 
/**
 * How long an approval stays valid.
 */
approvalHours: number, requireTicket: boolean, };

/**
 * When a plan may run.
 */
export type ChangeWindow = { from: string, until: string, 
/**
 * Start by itself when the window opens, if it is approved by then.
 */
automatic: boolean, };

export type Check = { "kind": "line", line: string, } | { "kind": "matches", pattern: string, min: number, 
/**
 * How to describe the requirement when nothing matches.
 */
label: string, } | { "kind": "absent", pattern: string, } | { "kind": "number", prefix: string, min: number | null, max: number | null, 
/**
 * What the device does when no line says it. It leaves its defaults out.
 */
default: number | null, } | { "kind": "all", checks: Array<Check>, } | { "kind": "any", checks: Array<Check>, } | { "kind": "not", check: Check, } | { "kind": "sections", header: string, check: Check, };

export type Code = "locked" | "invalid" | "not-found" | "conflict" | "denied" | "unreachable" | "timeout" | "auth-failed" | "tls" | "host-key-changed" | "algorithms" | "refused" | "busy" | "cancelled" | "internal";

/**
 * These devices, or every device that matches. Neither means all.
 */
export type CollectInput = { ids?: Array<number> | null, query?: string | null, };

export type Collection = { concurrency: number, connectTimeoutSecs: number, commandTimeoutSecs: number, 
/**
 * Configuration versions kept per device.
 */
keepVersions: number, 
/**
 * Days of daily snapshots and trends kept.
 */
keepDays: number, };

export type Compliance = "compliant" | "partial" | "non-compliant" | "not-applicable" | "unknown";

export type ConfigChange = { hostname: string, site: string, 
/**
 * The version before it, to compare with.
 */
previous: number | null, id: number, deviceId: number, firstSeen: string, lastSeen: string, lines: number, added: number, removed: number, 
/**
 * The plan that led to this version. Without one, PRISM found it like this.
 */
plan: number | null, };

export type ConfigDiff = { sections: Array<SectionDiff>, added: number, removed: number, };

export type ConfigHit = { deviceId: number, hostname: string, version: number, section: string | null, line: string, };

export type ConfigHits = { 
/**
 * Devices searched, and devices with at least one hit.
 */
searched: number, devices: number, total: number, hits: Array<ConfigHit>, };

export type ConfigSearch = { text: string, regex: boolean, 
/**
 * Only inside sections that start with this, such as `interface` or `router`.
 */
section: string, 
/**
 * Devices whose configuration does *not* contain the text.
 */
missing: boolean, };

export type ConfigVersion = { id: number, deviceId: number, firstSeen: string, lastSeen: string, lines: number, added: number, removed: number, 
/**
 * The plan that led to this version. Without one, PRISM found it like this.
 */
plan: number | null, };

export type Counters = { inPackets: number, outPackets: number, inBytes: number, outBytes: number, inErrors: number, outErrors: number, crc: number, collisions: number, outDrops: number, inBps: number, outBps: number, };

export type Credential = { id: number, name: string, username: string, usesKey: boolean, hasEnable: boolean, usedBy: number, updatedAt: string, };

/**
 * `None` keeps the stored secret. Secrets are write-only: PRISM never sends them back.
 */
export type CredentialInput = { id?: number | null, name: string, username: string, 
/**
 * Also the passphrase of the private key, if there is one.
 */
password?: string | null, enable?: string | null, privateKey?: string | null, };

/**
 * What PRISM knows about a device apart from what it collects from it.
 */
export type Device = { id: number, sourceId: number, source: string, hostname: string, address: string, site: string, role: string, os: OsFamily, model: string | null, version: string | null, serial: string | null, tags: Array<string>, notes: string, connectHost: string | null, connectPort: number | null, credentialId: number | null, algorithms: Algorithms | null, 
/**
 * What the source says about it, for example "Unreachable".
 */
reachability: string | null, lab: boolean, security: Security | null, lastError: Failure | null, lastAttempt: string | null, missingSince: string | null, };

export type DeviceDetail = { device: Device, data: Freshness, collectedAt: string | null, facts: DeviceFacts | null, coverage: { [key in Probe]?: ProbeState }, score: number | null, ports: number, used: number, reclaimable: number, parked: number, poeWatts: number, findings: Array<Finding>, issues: Array<PortIssue>, configId: number | null, configVersions: number, };

export type DeviceFacts = { hostname: string, os: OsFamily, version: string | null, image: string | null, model: string | null, serial: string | null, uptimeSecs: number | null, reloadReason: string | null, members: Array<StackMember>, vlans: Array<Vlan>, };

/**
 * Everything a person can edit about a device. Unset fields are left alone.
 */
export type DeviceInput = { id?: number | null, sourceId?: number | null, hostname?: string | null, address?: string | null, site?: string | null, role?: string | null, tags?: Array<string> | null, notes?: string | null, 
/**
 * `host` or `host:port`; empty goes back to the management address.
 */
connect?: string | null, 
/**
 * 0 goes back to the source's credential.
 */
credentialId?: number | null, algorithms?: AlgorithmChoice | null, };

export type DevicePage = { total: number, rows: Array<DeviceRow>, facets: { [key in string]: Array<Facet> }, };

export type DevicePlan = { 
/**
 * Every port whose configuration this changes.
 */
ports: Array<string>, commands: Array<string>, rollback: Array<string>, diff: ConfigDiff, 
/**
 * Fingerprint of everything this plan touches, as it was when planned.
 */
baseline: string, risk: Risk, effects: Array<PolicyEffect>, skipped: Array<Skipped>, 
/**
 * Site parameters that need a value first.
 */
needs: Array<string>, 
/**
 * Reasons this plan cannot run at all.
 */
blockers: Array<string>, };

export type DeviceRow = { id: number, hostname: string, address: string, site: string, role: string, os: OsFamily, model: string | null, version: string | null, serial: string | null, members: number, tags: Array<string>, source: string, lab: boolean, data: Freshness, collectedAt: string | null, error: string | null, score: number | null, ports: number, used: number, reclaimable: number, uptimeDays: number | null, security: Posture | null, };

export type DeviceRun = { deviceId: number, state: RunState, steps: Array<Step>, error: Failure | null, notes: Array<string>, 
/**
 * Stored configurations from right before and right after.
 */
before: number | null, after: number | null, };

export type DiffInput = { from: number, to: number, };

export type DiffLine = { op: DiffOp, text: string, };

export type DiffOp = "add" | "remove" | "context";

export type Duplex = "full" | "half" | "auto";

/**
 * One line that applies to an interface, and where it came from.
 */
export type EffectiveLine = { text: string, 
/**
 * Name of the interface template that supplied the line, if any.
 */
template: string | null, };

/**
 * Something changed that an open window may want to show.
 */
export type EngineEvent = { "type": "estate", revision: number, deviceId: number | null, } | { "type": "job", job: Job, } | { "type": "plan", id: number, } | { "type": "terminal", id: number, 
/**
 * How many bytes this terminal had shown before these.
 */
at: number, data: string, } | { "type": "terminal-closed", id: number, reason: string | null, } | { "type": "lock", locked: boolean, } | { "type": "changed", what: string, };

export type Entry = { seq: number, at: string, actor: string, action: string, subject: string, detail: JsonValue, prev: string, hash: string, signature: string | null, };

export type Evidence = { kind: EvidenceKind, text: string, 
/**
 * Section or interface template the line came from.
 */
source: string | null, };

export type EvidenceKind = "found" | "missing" | "negated" | "forbidden";

/**
 * An accepted deviation from a rule.
 */
export type Exception = { id: number, rule: string, deviceId: number | null, port: string | null, reason: string, createdBy: string, createdAt: string, expiresAt: string, };

export type ExceptionInput = { rule: string, deviceId?: number | null, port?: string | null, reason: string, days: number, };

export type ExplainInput = { deviceId: number, port?: string | null, rule: string, };

export type Explanation = { rule: string, outcome: Outcome, evidence: Array<Evidence>, 
/**
 * Headers of the sections that failed, where the fix has to be entered.
 */
sections: Array<string>, };

export type ExportFile = { name: string, mime: string, base64: string, };

export type ExportInput = { kind: ReportKind, format: Format, query: string, 
/**
 * Which plan, configuration or session, for the kinds that are about one.
 */
id?: number | null, };

export type Facet = { value: string, count: number, };

export type Failure = { code: Code, message: string, 
/**
 * What the person can do next.
 */
hint: string | null, 
/**
 * Technical detail for a support case. Never contains secrets.
 */
detail: string | null, 
/**
 * Finds the entry in PRISM's log. Only errors that should never happen have one.
 */
reference: string | null, };

export type Favorite = { id: number, favorite: boolean, };

export type Field = { name: string, kind: FieldKind, help: string, values: Array<string>, };

export type FieldKind = "text" | "choice" | "number";

export type FindInput = { text: string, limit: number, };

export type Finding = { rule: string, title: string, packName: string, severity: Severity, scope: Scope, fail: number, pass: number, waived: number, unknown: number, since: string | null, fixable: boolean, };

export type Forecast = { 
/**
 * Percentage points of utilization gained per 30 days.
 */
perMonth: number, 
/**
 * Days until 90 % of edge ports are in use, if growing.
 */
daysTo90: number | null, samples: number, spanDays: number, 
/**
 * Share of the variation the trend explains, 0 to 1.
 */
fit: number, };

export type Format = "csv" | "xlsx" | "json" | "html" | "text";

/**
 * How current the data about a device is.
 */
export type Freshness = "current" | "stale" | "failing" | "failed" | "never";

export type Guard = { id: string, level: GuardLevel, reason: string, };

export type GuardLevel = "note" | "review" | "block";

/**
 * Site rules for what must not be touched without a person deciding.
 */
export type GuardPolicy = { protectedVlans: Array<number>, protectedKeywords: Array<string>, 
/**
 * A port must have been idle at least this long to be reclaimed.
 */
minIdleDays: number, 
/**
 * Endpoints seen within this window count as recent use.
 */
macRecencyDays: number, 
/**
 * Facts older than this cannot justify a change.
 */
staleAfterHours: number, };

export type Hit = { kind: HitKind, title: string, detail: string, deviceId: number | null, port: string | null, };

export type HitKind = "device" | "port" | "site";

export type HostPort = { host: string, port: number, };

export type Id = { id: number, };

export type Idle = { days: number | null, bound: IdleBound, evidence: Array<string>, };

export type IdleBound = "in-use" | "measured" | "at-least" | "unknown";

export type Ids = { ids: Array<number>, };

/**
 * Names and addresses, one switch per line, with or without headings.
 */
export type ImportInput = { text: string, sourceId?: number | null, };

/**
 * What a list would do, before anything is done.
 */
export type ImportPreview = { added: number, updated: number, 
/**
 * Lines that make no sense.
 */
skipped: Array<string>, 
/**
 * Switches that another source has already. One switch is only kept once.
 */
taken: Array<string>, 
/**
 * The first of the others.
 */
rows: Array<ImportRow>, };

export type ImportReport = { added: number, updated: number, missing: number, skipped: Array<string>, 
/**
 * Left out, because another source has them.
 */
taken: Array<string>, };

export type ImportRow = { 
/**
 * The address, until the switch itself says what it is called.
 */
hostname: string, address: string, site: string, role: string, tags: Array<string>, port: number | null, 
/**
 * This address is there already, so its entry is brought up to date.
 */
known: boolean, };

/**
 * What an operator wants to achieve. The commands follow from it.
 */
export type Intent = { "kind": "park", 
/**
 * Move the port to this VLAN first.
 */
vlan: number | null, 
/**
 * Written to the description, so the next person knows what happened.
 */
note: string, } | { "kind": "enable" } | { "kind": "configure", settings: PortSettings, } | { "kind": "remediate", rules: Array<string>, } | { "kind": "custom", commands: Array<string>, 
/**
 * Enter them inside each selected port instead of globally.
 */
perPort: boolean, } | { "kind": "restore", version: number, 
/**
 * Section headers to restore. Empty means everything.
 */
sections: Array<string>, } | { "kind": "undo", plan: number, };

export type Issue = { id: string, severity: Severity, title: string, detail: string, };

export type Job = { id: number, kind: string, title: string, 
/**
 * The change this belongs to.
 */
plan: number | null, state: JobState, actor: string, startedAt: string, finishedAt: string | null, total: number, done: number, 
/**
 * What is being worked on right now.
 */
current: Array<string>, failures: Array<JobFailure>, message: string | null, };

export type JobFailure = { label: string, deviceId: number | null, error: Failure, };

export type JobState = "running" | "succeeded" | "partial" | "failed" | "cancelled" | "interrupted";

export type JsonValue = number | string | boolean | Array<JsonValue> | { [key in string]: JsonValue } | null;

/**
 * How many devices to add to the 24 that are always there.
 */
export type LabInput = { extra: number, };

export type LabStatus = { running: boolean, devices: number, 
/**
 * There is lab data in this workspace, running or not.
 */
present: boolean, };

export type Limit = { limit: number, };

export type LineWarning = { line: number, text: string, reason: string, };

/**
 * Permission to change real devices. Off unless someone turned it on, and never for long.
 */
export type LiveAccess = { by: string, reason: string, since: string, until: string, };

export type LiveInput = { reason: string, hours: number, };

export type MacEntry = { mac: string, vlan: number | null, };

export type ModelRow = { model: string, devices: number, ports: number, used: number, versions: { [key in string]: number }, };

export type Neighbor = { protocol: string, name: string, port: string | null, platform: string | null, address: string | null, kind: NeighborKind, };

export type NeighborKind = "switch" | "router" | "access-point" | "phone" | "camera" | "server" | "other";

/**
 * How PRISM's own past observations bound a port's last use.
 */
export type Observed = { 
/**
 * When PRISM first found the port down in the current unbroken run of
 * observations without a link.
 */
downSince: string | null, 
/**
 * Most recent observation of a live link.
 */
lastUp: string | null, 
/**
 * Most recent observation of an endpoint behind the port.
 */
lastMac: string | null, };

export type OsFamily = "ios" | "ios-xe" | "nx-os" | "unknown";

export type Outcome = "pass" | "fail" | "not-applicable" | "unknown";

export type Overlap = { 
/**
 * The other source.
 */
source: string, devices: number, };

export type Overview = { devices: number, data: { [key in string]: number }, ports: number, status: { [key in string]: number }, roles: { [key in string]: number }, reclaim: { [key in string]: number }, identity: { [key in string]: number }, security: { [key in string]: number }, findings: { [key in string]: number }, 
/**
 * Unused edge ports by how long: 0-30, 30-60, 60-90, 90-180, 180-365, longer, unknown.
 */
idle: [number, number, number, number, number, number, number], edgePorts: number, edgeUsed: number, score: number | null, poeWatts: number, sites: Array<SiteSummary>, attention: Array<Attention>, trends: Array<Trend>, };

export type Pack = { id: string, name: string, version: string, description: string, builtin: boolean, enabled: boolean, rules: Array<Rule>, };

export type PackToggle = { id: string, enabled: boolean, };

export type Parameter = { name: string, value: string | null, usedBy: Array<string>, };

export type Pasted = { text: string, };

export type Plan = { id: number, runs: Array<DeviceRun>, input: PlanInput, hash: string, createdBy: string, createdAt: string, 
/**
 * The date written into descriptions.
 */
today: string, 
/**
 * Only simulated devices.
 */
lab: boolean, risk: Risk, devices: Array<PlanDevice>, 
/**
 * Devices that were asked for and are not part of the plan, with the reason.
 */
excluded: Array<Skipped>, state: PlanState, approval: Approval | null, rehearsal: Rehearsal | null, startedBy: string | null, startedAt: string | null, finishedAt: string | null, job: number | null, message: string | null, 
/**
 * The plan that took this one back.
 */
undoneBy: number | null, };

export type PlanDevice = { deviceId: number, hostname: string, address: string, 
/**
 * Where PRISM connects to, which is what gets approved.
 */
endpoint: string, site: string, 
/**
 * Ports that were selected, before guards.
 */
selected: Array<string>, 
/**
 * 0 is the canary.
 */
wave: number, plan: DevicePlan, };

export type PlanInput = { title: string, 
/**
 * Why this change is needed. Approvers and auditors read it.
 */
reason: string, ticket: string, intent: Intent, options: PlanOptions, ports: Array<PortKey>, 
/**
 * Whole devices, for device-wide intents.
 */
devices: Array<number>, 
/**
 * Every port that matches this search.
 */
query?: string | null, window?: ChangeWindow | null, };

export type PlanOptions = { 
/**
 * Include ports whose guards ask for a person to look. The operator has.
 */
includeReview: boolean, 
/**
 * Include uplinks, trunks and other infrastructure ports.
 */
includeInfrastructure: boolean, };

export type PlanState = "draft" | "approved" | "running" | "completed" | "failed" | "cancelled" | "interrupted";

export type PlanSummary = { id: number, title: string, kind: string, ticket: string, lab: boolean, risk: RiskLevel, devices: number, ports: number, createdBy: string, createdAt: string, window: ChangeWindow | null, 
/**
 * Something is missing or in the way, so nobody can approve it as it is.
 */
stuck: boolean, state: PlanState, finishedAt: string | null, message: string | null, 
/**
 * Devices by outcome.
 */
outcome: { [key in string]: number }, };

export type Poe = { state: PoeState, watts: number, maxWatts: number | null, device: string | null, class: string | null, };

export type PoeState = "delivering" | "off" | "fault" | "denied" | "disabled";

/**
 * How a policy pack's verdict would change on this device.
 */
export type PolicyEffect = { rule: string, title: string, fixed: number, broken: number, };

export type PortDetail = { deviceId: number, hostname: string, site: string, lab: boolean, collectedAt: string, port: string, facts: PortFacts, role: PortRole, roleReasons: Array<string>, idle: Idle, issues: Array<Issue>, guards: Array<Guard>, reclaim: Reclaim, identity: Compliance, 
/**
 * What PRISM itself has seen on the port over time.
 */
seen: Observed, rules: Array<PortRule>, exceptions: Array<Exception>, };

export type PortFacts = { name: string, description: string | null, status: PortStatus, errReason: string | null, speedMbps: number | null, duplex: Duplex | null, media: string | null, mtu: number | null, mac: string | null, lastInput: Age | null, lastOutput: Age | null, lastFlap: Age | null, counters: Counters | null, mode: PortMode, accessVlan: number | null, voiceVlan: number | null, nativeVlan: number | null, trunkVlans: string | null, channel: string | null, stpRoot: boolean, poe: Poe | null, neighbors: Array<Neighbor>, macs: Array<MacEntry>, sessions: Array<AuthSession>, config: Array<EffectiveLine>, };

export type PortInput = { deviceId: number, port: string, };

export type PortIssue = { port: string, issue: Issue, };

export type PortKey = { deviceId: number, port: string, };

export type PortMode = "access" | "trunk" | "dynamic" | "routed" | "unknown";

export type PortPage = { total: number, rows: Array<PortRow>, 
/**
 * Counts over everything that matched, by field.
 */
facets: { [key in string]: Array<Facet> }, };

/**
 * What a port is for, derived from evidence rather than from its name alone.
 */
export type PortRole = "access" | "access-voice" | "access-point" | "uplink" | "trunk" | "channel-member" | "port-channel" | "routed" | "svi" | "loopback" | "tunnel" | "management" | "internal" | "unconfigured";

export type PortRow = { deviceId: number, device: string, site: string, name: string, port: string, description: string | null, status: PortStatus, role: PortRole, vlan: number | null, voice: number | null, trunk: boolean, speed: number | null, watts: number | null, idleDays: number | null, idleBound: IdleBound, reclaim: Reclaim, severity: Severity | null, issue: string | null, identity: Compliance, failing: number, neighbor: string | null, neighborKind: NeighborKind | null, macs: number, util: number | null, };

export type PortRule = { title: string, packName: string, severity: Severity, waived: boolean, fixable: boolean, explanation: Explanation, };

export type PortSettings = { 
/**
 * An empty string removes the description.
 */
description?: string | null, enabled?: boolean | null, mode?: PortMode | null, accessVlan?: number | null, 
/**
 * 0 removes the voice VLAN.
 */
voiceVlan?: number | null, 
/**
 * `auto` or a value in Mb/s.
 */
speed?: string | null, duplex?: Duplex | null, poe?: boolean | null, portfast?: boolean | null, bpduGuard?: boolean | null, };

export type PortStatus = "connected" | "not-connected" | "admin-down" | "err-disabled" | "unknown";

export type Posture = "quantum-safe" | "modern" | "weak";

/**
 * One thing PRISM asks a device for.
 */
export type Probe = "version" | "running-config" | "interfaces" | "interface-status" | "err-disabled" | "switchport" | "vlans" | "ether-channel" | "cdp" | "lldp" | "mac-table" | "power-inline" | "access-sessions" | "spanning-tree" | "stack";

/**
 * What happened when a probe ran. Only `Observed` lets an analysis treat an
 * empty answer as "none".
 */
export type ProbeState = "observed" | "unsupported" | "failed" | "not-collected";

/**
 * What can be typed into a search box.
 */
export type QueryFields = { ports: Array<Field>, devices: Array<Field>, };

export type QueryInput = { query: string, };

export type Reach = "open" | "closed" | "silent";

export type Reclaim = "ready" | "review" | "waiting" | "blocked" | "parked" | "not-applicable";

export type ReclaimReason = { 
/**
 * The search `guard:<id>` finds these ports.
 */
id: string, level: GuardLevel, ports: number, 
/**
 * How it reads on one of them.
 */
example: string, };

export type ReclaimSite = { site: string, ready: number, review: number, waiting: number, blocked: number, parked: number, };

/**
 * Unused ports: what could be taken back, where, and what speaks against the rest.
 */
export type ReclaimSummary = { sites: Array<ReclaimSite>, 
/**
 * Why ports need a look or are protected. A port counts once for each reason.
 */
reasons: Array<ReclaimReason>, 
/**
 * Edge ports without a link that are not shut down, by how long they have been idle:
 * under 30, 60, 90, 180 and 365 days, longer, and unknown.
 */
idle: [number, number, number, number, number, number, number], minIdleDays: number, };

export type Rehearsal = { at: string, devices: Array<Rehearsed>, };

export type Rehearsed = { deviceId: number, hostname: string, outcome: Trial, detail: string, };

export type ReportFile = { name: string, bytes: number, createdAt: string, };

export type ReportKind = "devices" | "ports" | "compliance" | "reclaim" | "audit" | "evidence" | "config" | "session" | "pack" | "report";

export type Risk = { level: RiskLevel, score: number, reasons: Array<RiskReason>, };

export type RiskLevel = "low" | "medium" | "high" | "critical";

export type RiskReason = { points: number, text: string, };

export type Rule = { id: string, title: string, severity: Severity, scope: Scope, 
/**
 * Platforms the rule applies to. Empty means all.
 */
os: Array<OsFamily>, 
/**
 * Port roles the rule applies to. Empty means every edge port.
 */
roles: Array<PortRole>, 
/**
 * Only evaluate where this holds.
 */
when: Check | null, check: Check, rationale: string, 
/**
 * Commands that satisfy the rule. `{{name}}` is filled from site parameters.
 */
fix: Array<string>, references: Array<string>, enabled: boolean, };

export type RuleChange = { rule: string, enabled?: boolean | null, severity?: Severity | null, };

export type RuleDetail = { rule: Rule, pack: string, packName: string, builtin: boolean, 
/**
 * Site values the fix needs, and which of them are still missing.
 */
parameters: Array<string>, missing: Array<string>, devices: Array<RuleDevice>, };

/**
 * One device's result for one rule.
 */
export type RuleDevice = { deviceId: number, hostname: string, site: string, fail: number, pass: number, waived: number, unknown: number, since: string | null, 
/**
 * The first ports that fail, for port rules.
 */
ports: Array<string>, };

export type RuleSummary = { rule: string, pack: string, packName: string, title: string, severity: Severity, scope: Scope, fixable: boolean, devices: number, fail: number, pass: number, waived: number, unknown: number, };

/**
 * How a rule would come out, before it is saved.
 */
export type RuleTrial = { pass: number, fail: number, unknown: number, notApplicable: number, examples: Array<TrialExample>, };

/**
 * How a device came out of a run.
 */
export type RunState = "waiting" | "running" | "verified" | "unchanged" | "rolled-back" | "stranded" | "unknown";

/**
 * A search with its sorting and columns, kept under a name.
 */
export type SavedView = { id: number, name: string, page: string, body: Record<string, unknown>, };

export type Schedule = { 
/**
 * The timing in words.
 */
timing: string, nextRun: string | null, lastRun: string | null, lastJob: number | null, lastState: JobState | null, id?: number | null, name: string, task: Task, 
/**
 * Minute, hour, day of month, month, day of week.
 */
cron: string, timezone: string, 
/**
 * Skip every second week.
 */
everyOtherWeek: boolean, 
/**
 * Run once at start-up if PRISM was closed when it was due.
 */
catchUp: boolean, enabled: boolean, };

export type ScheduleInput = { id?: number | null, name: string, task: Task, 
/**
 * Minute, hour, day of month, month, day of week.
 */
cron: string, timezone: string, 
/**
 * Skip every second week.
 */
everyOtherWeek: boolean, 
/**
 * Run once at start-up if PRISM was closed when it was due.
 */
catchUp: boolean, enabled: boolean, };

export type Scope = "device" | "port";

export type Search = { query: string, sort?: string | null, descending: boolean, offset: number, limit: number, };

/**
 * Changes inside one configuration section. An empty path is global config.
 */
export type SectionDiff = { path: Array<string>, lines: Array<DiffLine>, };

/**
 * What was actually negotiated.
 */
export type Security = { posture: Posture, kex: string, hostKey: string, cipher: string, mac: string, fingerprint: string, };

export type SerialPort = { name: string, detail: string, };

export type SessionLog = { id: number, title: string, deviceId: number | null, startedAt: string, finishedAt: string | null, bytes: number, };

export type SessionText = { name: string, text: string, };

export type Settings = { guard: GuardPolicy, 
/**
 * Values that fixes need, such as `ntp_server`.
 */
parameters: { [key in string]: string }, collection: Collection, changes: ChangeRules, algorithms: Algorithms, 
/**
 * Finds the site in a hostname when the source does not know it.
 */
sitePattern: SitePattern, terminal: TerminalSettings, 
/**
 * Lock after this many idle minutes. 0 means never.
 */
lockAfterMinutes: number, theme: Theme, };

export type Severity = "info" | "low" | "medium" | "high" | "critical";

export type SitePattern = string;

export type SiteSummary = { site: string, devices: number, ports: number, used: number, reclaimable: number, parked: number, poeWatts: number, score: number | null, forecast: Forecast | null, };

/**
 * A port, or part of the intent, that the plan leaves alone.
 */
export type Skipped = { target: string, reason: string, };

export type Snippet = { id: number, name: string, category: string, command: string, description: string, favorite: boolean, builtin: boolean, 
/**
 * Why it deserves a second look, if it does.
 */
warning: string | null, };

export type SnippetInput = { id?: number | null, name: string, category: string, command: string, description: string, };

export type Source = { id: number, name: string, kind: SourceKind, url: string, tls: TlsPolicy, 
/**
 * When the trust in its certificate ends, if that is soon. Then a person has to look at it again.
 */
confirmBy: string | null, apiCredential: number | null, cliCredential: number | null, lab: boolean, devices: number, 
/**
 * Its switches that other sources have too. PRISM counts them twice.
 */
overlaps: Array<Overlap>, lastSync: string | null, lastError: Failure | null, };

export type SourceInput = { id?: number | null, name: string, kind: SourceKind, url: string, tls: TlsPolicy, apiCredential?: number | null, cliCredential?: number | null, };

export type SourceKind = "catalyst" | "manual";

export type StackMember = { number: number, role: string, state: string, model: string | null, serial: string | null, mac: string | null, };

export type StartOver = { confirm: string, };

export type Step = { kind: StepKind, at: string, millis: number, ok: boolean, detail: string, };

export type StepKind = "connect" | "check" | "configure" | "verify" | "save" | "roll-back";

export type StopLab = { remove: boolean, };

export type Task = { "kind": "collect", query: string, } | { "kind": "sync", source: number, } | { "kind": "report", report: ReportKind, format: Format, query: string, };

export type TerminalId = { id: number, };

export type TerminalInfo = { id: number, title: string, deviceId: number | null, endpoint: string, security: Security | null, startedAt: string, recording: boolean, 
/**
 * The credential has an enable secret that can be sent without showing it.
 */
hasEnable: boolean, closed: boolean, };

export type TerminalInput = { target: TerminalTarget, cols: number, rows: number, };

export type TerminalReplay = { info: TerminalInfo, 
/**
 * Base64 of everything still remembered.
 */
data: string, 
/**
 * How many bytes the terminal has shown so far. Output events count the same way,
 * so a window can continue exactly where this ends.
 */
at: number, };

export type TerminalResize = { id: number, cols: number, rows: number, };

export type TerminalSettings = { fontSize: number, scrollback: number, copyOnSelect: boolean, rightClickPaste: boolean, 
/**
 * Keep an encrypted recording of every session.
 */
record: boolean, };

export type TerminalTarget = { "kind": "device", deviceId: number, } | { "kind": "host", host: string, port: number, credentialId: number | null, 
/**
 * Used once and not stored.
 */
username: string, password: string, algorithms: Algorithms, } | { "kind": "serial", port: string, baud: number, };

export type TerminalWrite = { id: number, data: string, };

export type TextId = { id: string, };

export type Theme = "dark" | "light" | "system";

export type TlsPolicy = { "kind": "system" } | { "kind": "ca", pem: string, } | { "kind": "pinned", sha256: string, 
/**
 * When somebody has to confirm it again. Left out, it is as late as allowed.
 */
until?: string | null, };

export type Topology = { nodes: Array<TopologyNode>, links: Array<TopologyLink>, };

export type TopologyLink = { from: string, to: string, 
/**
 * `Te1/1/1 ↔ Te1/0/3`, one per cable.
 */
cables: Array<string>, speed: number, util: number | null, 
/**
 * Only one side reported it.
 */
oneSided: boolean, };

export type TopologyNode = { id: string, deviceId: number | null, name: string, site: string, kind: NeighborKind, platform: string | null, data: Freshness | null, score: number | null, };

export type Trend = { name: string, points: Array<TrendPoint>, };

export type TrendPoint = { day: string, value: number, 
/**
 * Invented for the lab, not measured.
 */
simulated: boolean, };

export type Trial = "passed" | "failed" | "inconclusive";

export type TrialExample = { hostname: string, port: string | null, explanation: Explanation, };

export type Unlock = { passphrase: string, };

export type Verdict = "good" | "weak" | "risk" | "none";

export type Verification = { entries: number, intact: boolean, 
/**
 * The first entry that does not check out, and why.
 */
brokenAt: number | null, reason: string | null, 
/**
 * Written while the vault was locked, or signed with a key that is gone. Still
 * covered by the hash chain, and so by every signature after them.
 */
unsigned: number, publicKey: string, };

export type Vlan = { id: number, name: string, active: boolean, };

export type VlanRow = { id: number, names: Array<string>, devices: number, ports: number, };

export type WallDevice = { id: number, hostname: string, site: string, model: string | null, os: OsFamily, data: Freshness, score: number | null, ports: Array<WallPort>, };

/**
 * One port on the wall: name, status, role, reclaim, identity, worst issue,
 * idle days (-1 unknown), VLAN, watts, speed, utilization %.
 */
export type WallPort = [string, PortStatus, PortRole, Reclaim, Compliance, Severity | null, number, number, number, number, number];
