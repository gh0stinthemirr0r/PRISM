//! Files for people and other systems: CSV, Excel, JSON and printable HTML.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use jiff::Timestamp;
use prism_core::time::Moment;
use rust_xlsxwriter::{Color, Format as Style, Workbook};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::fmt::Write as _;
use std::path::PathBuf;
use ts_rs::TS;

use crate::Engine;
use crate::error::{Error, Result};
use crate::estate::Search;

const KEEP_REPORTS: usize = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum ReportKind {
    Devices,
    Ports,
    /// Rules, and the devices that fail them.
    Compliance,
    /// Ports that can be taken back, with the evidence.
    Reclaim,
    Audit,
    /// One plan's signed evidence.
    Evidence,
    /// One stored configuration, secrets hidden.
    Config,
    /// One recorded terminal session.
    Session,
    /// One policy pack, to share or to keep under version control. The query is its id.
    Pack,
    /// One report that a schedule wrote. The query is its name.
    Report,
}

impl ReportKind {
    /// About the whole network, so it is worth writing again and again.
    pub fn repeats(self) -> bool {
        matches!(self, Self::Devices | Self::Ports | Self::Compliance | Self::Reclaim | Self::Audit)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum Format {
    Csv,
    Xlsx,
    Json,
    Html,
    Text,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(optional_fields = nullable)]
pub struct ExportInput {
    pub kind: ReportKind,
    pub format: Format,
    #[serde(default)]
    pub query: String,
    /// Which plan, configuration or session, for the kinds that are about one.
    #[serde(default)]
    pub id: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ExportFile {
    pub name: String,
    pub mime: String,
    pub base64: String,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ReportFile {
    pub name: String,
    pub bytes: u64,
    pub created_at: Moment,
}

/// A report before it takes any particular shape.
struct Table {
    title: String,
    /// Sentences that put the numbers in context.
    notes: Vec<String>,
    columns: Vec<&'static str>,
    rows: Vec<Vec<Value>>,
}

fn show(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Number(n) => n
            .as_f64()
            .filter(|f| f.fract() != 0.0)
            .map_or_else(|| n.to_string(), |f| format!("{f:.1}")),
        v => v.to_string(),
    }
}

/// Spreadsheets run cells that look like formulas, and descriptions come from devices.
fn safe_cell(text: String) -> String {
    let risky = text.starts_with(['=', '+', '-', '@', '\t', '\r']) && text.parse::<f64>().is_err();
    if risky { format!("'{text}") } else { text }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

impl Table {
    fn csv(&self) -> Result<Vec<u8>> {
        let mut out = csv::Writer::from_writer(vec![0xEF, 0xBB, 0xBF]);
        out.write_record(&self.columns)?;
        for row in &self.rows {
            out.write_record(row.iter().map(|v| safe_cell(show(v))))?;
        }
        out.into_inner().map_err(Error::internal)
    }

    fn json(&self) -> Result<Vec<u8>> {
        let key = |c: &str| {
            let mut words = c.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty());
            let first = words.next().unwrap_or("").to_lowercase();
            words.fold(first, |acc, w| acc + &w[..1].to_uppercase() + &w[1..].to_lowercase())
        };
        let rows: Vec<Value> = self
            .rows
            .iter()
            .map(|r| {
                Value::Object(
                    self.columns
                        .iter()
                        .map(|c| key(c))
                        .zip(r.iter().cloned())
                        .collect::<Map<_, _>>(),
                )
            })
            .collect();
        let body = json!({ "title": self.title, "generatedAt": Moment::now(), "notes": self.notes, "rows": rows });
        Ok(serde_json::to_vec_pretty(&body)?)
    }

    fn xlsx(&self) -> Result<Vec<u8>> {
        let mut book = Workbook::new();
        let head = Style::new()
            .set_bold()
            .set_background_color(Color::RGB(0x1F_2733))
            .set_font_color(Color::White);
        let sheet = book.add_worksheet();
        sheet
            .set_name(
                self.title
                    .chars()
                    .filter(|c| !"[]:*?/\\".contains(*c))
                    .take(31)
                    .collect::<String>(),
            )
            .map_err(Error::internal)?;
        for (c, name) in self.columns.iter().enumerate() {
            sheet.write_with_format(0, c as u16, *name, &head).map_err(Error::internal)?;
        }
        for (r, row) in self.rows.iter().enumerate() {
            for (c, v) in row.iter().enumerate() {
                let (r, c) = (r as u32 + 1, c as u16);
                match v {
                    Value::Null => {}
                    Value::Number(n) => drop(
                        sheet
                            .write_number(r, c, n.as_f64().unwrap_or(0.0))
                            .map_err(Error::internal)?,
                    ),
                    // Written as text, never as a formula.
                    v => drop(sheet.write_string(r, c, show(v)).map_err(Error::internal)?),
                }
            }
        }
        if !self.rows.is_empty() {
            sheet
                .autofilter(0, 0, self.rows.len() as u32, self.columns.len() as u16 - 1)
                .map_err(Error::internal)?;
        }
        sheet.set_freeze_panes(1, 0).map_err(Error::internal)?;
        sheet.autofit();
        let about = book.add_worksheet().set_name("About").map_err(Error::internal)?;
        let lines = [format!(
            "{} — made by PRISM on {}",
            self.title,
            Moment::now().utc("%Y-%m-%d %H:%M UTC")
        )];
        for (i, line) in lines.iter().chain(&self.notes).enumerate() {
            about.write_string(i as u32, 0, line).map_err(Error::internal)?;
        }
        book.save_to_buffer().map_err(Error::internal)
    }

    fn html(&self) -> Vec<u8> {
        let mut t = String::new();
        let title = escape(&self.title);
        let _ = write!(
            t,
            "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>{title}</title><style>\
             body{{font:14px/1.45 system-ui,sans-serif;margin:2rem;color:#14181f}}h1{{font-size:1.5rem;margin:0 0 .25rem}}\
             p{{margin:.15rem 0;color:#4a5462}}table{{border-collapse:collapse;margin-top:1.25rem;width:100%;font-size:12px}}\
             th,td{{text-align:left;padding:.35rem .6rem;border-bottom:1px solid #d9dee5;vertical-align:top}}\
             th{{border-bottom-color:#14181f;white-space:nowrap}}thead{{display:table-header-group}}tr{{break-inside:avoid}}\
             @page{{margin:14mm}}@media print{{body{{margin:0}}}}</style></head><body><h1>{title}</h1>"
        );
        let _ = write!(
            t,
            "<p>Made by PRISM on {}. {} rows.</p>",
            Moment::now().utc("%Y-%m-%d %H:%M UTC"),
            self.rows.len()
        );
        for n in &self.notes {
            let _ = write!(t, "<p>{}</p>", escape(n));
        }
        t.push_str("<table><thead><tr>");
        for c in &self.columns {
            let _ = write!(t, "<th>{}</th>", escape(c));
        }
        t.push_str("</tr></thead><tbody>");
        for row in &self.rows {
            t.push_str("<tr>");
            for v in row {
                let _ = write!(t, "<td>{}</td>", escape(&show(v)));
            }
            t.push_str("</tr>");
        }
        t.push_str("</tbody></table></body></html>");
        t.into_bytes()
    }
}

fn round(v: Option<f64>) -> Value {
    v.map_or(Value::Null, |v| json!((v * 10.0).round() / 10.0))
}

impl Engine {
    fn table(&self, input: &ExportInput) -> Result<Table> {
        let filter = if input.query.trim().is_empty() {
            Vec::new()
        } else {
            vec![format!("Search: {}", input.query.trim())]
        };
        match input.kind {
            ReportKind::Devices => {
                let stale = self.settings().guard.stale_after_hours;
                let (estate, now) = (self.estate(), Moment::now());
                let mut devices = Vec::new();
                loop {
                    let next = Search {
                        query: input.query.clone(),
                        offset: devices.len(),
                        limit: 5000,
                        ..Search::default()
                    };
                    let page = estate.devices(&next, stale, now)?;
                    if page.rows.is_empty() {
                        break;
                    }
                    devices.extend(page.rows);
                }
                Ok(Table {
                    title: "Devices".into(),
                    notes: filter,
                    columns: vec![
                        "Device",
                        "Address",
                        "Site",
                        "Role",
                        "System",
                        "Model",
                        "Version",
                        "Serial",
                        "Data",
                        "Last read",
                        "Score",
                        "Edge ports",
                        "In use",
                        "Reclaimable",
                        "Uptime days",
                        "Last error",
                    ],
                    rows: devices
                        .into_iter()
                        .map(|d| {
                            vec![
                                json!(d.hostname),
                                json!(d.address),
                                json!(d.site),
                                json!(d.role),
                                json!(d.os),
                                json!(d.model),
                                json!(d.version),
                                json!(d.serial),
                                json!(d.data),
                                json!(d.collected_at),
                                round(d.score),
                                json!(d.ports),
                                json!(d.used),
                                json!(d.reclaimable),
                                round(d.uptime_days),
                                json!(d.error),
                            ]
                        })
                        .collect(),
                })
            }
            ReportKind::Ports | ReportKind::Reclaim => {
                let reclaim = input.kind == ReportKind::Reclaim;
                let query = match (reclaim, input.query.trim()) {
                    (true, "") => "reclaim:ready,review".to_string(),
                    (true, q) => format!("({q}) reclaim:ready,review"),
                    (false, q) => q.to_string(),
                };
                let policy = self.policy();
                let estate = self.estate();
                let q = crate::estate::parse_query::<crate::estate::PortRef>(&query)?;
                let rows = estate
                    .select(&q, &policy)
                    .map(|p| {
                        let f = &p.port.facts;
                        let mut row = vec![
                            json!(p.device.hostname),
                            json!(p.device.site),
                            json!(f.name.short()),
                            json!(f.description),
                            json!(f.status),
                            json!(p.port.role),
                            json!(f.access_vlan),
                            json!(f.voice_vlan),
                            json!(f.speed_mbps),
                            round(p.port.idle.days),
                            json!(p.port.idle.bound),
                            json!(p.port.reclaim),
                            json!(p.port.identity),
                            json!(f.neighbors.first().map(|n| &n.name)),
                            json!(
                                p.port
                                    .issues
                                    .iter()
                                    .map(|i| i.title.as_str())
                                    .collect::<Vec<_>>()
                                    .join("; ")
                            ),
                        ];
                        if reclaim {
                            row.push(json!(p.port.idle.evidence.join("; ")));
                            row.push(json!(
                                p.port
                                    .guards
                                    .iter()
                                    .map(|g| g.reason.as_str())
                                    .collect::<Vec<_>>()
                                    .join("; ")
                            ));
                        }
                        row
                    })
                    .collect();
                let mut columns = vec![
                    "Device",
                    "Site",
                    "Port",
                    "Description",
                    "Status",
                    "Role",
                    "VLAN",
                    "Voice VLAN",
                    "Speed Mb/s",
                    "Idle days",
                    "Idle is",
                    "Reclaim",
                    "802.1X",
                    "Neighbor",
                    "Problems",
                ];
                if reclaim {
                    columns.extend(["Evidence", "Things to consider"]);
                }
                Ok(Table {
                    title: if reclaim { "Ports to reclaim" } else { "Ports" }.into(),
                    notes: filter,
                    columns,
                    rows,
                })
            }
            ReportKind::Compliance => {
                let policy = self.policy();
                let estate = self.estate();
                let score = estate.overview(&policy, &self.settings(), Moment::now()).score;
                let mut rows = Vec::new();
                for record in estate.devices.values() {
                    let Some(view) = &record.view else { continue };
                    for r in &view.results {
                        let c = &policy.rules[usize::from(r.rule)];
                        rows.push(vec![
                            json!(record.device.hostname),
                            json!(record.device.site),
                            json!(c.rule.severity),
                            json!(c.rule.title),
                            json!(policy.packs[c.pack].name),
                            json!(if r.fail > 0 {
                                "fail"
                            } else if r.pass > 0 {
                                "pass"
                            } else if r.waived > 0 {
                                "waived"
                            } else {
                                "unknown"
                            }),
                            json!(r.fail),
                            json!(r.pass),
                            json!(r.waived),
                            json!(r.unknown),
                            json!(c.rule.id),
                        ]);
                    }
                }
                let mut notes = vec!["\"Unknown\" means a device did not give the evidence a rule needs. It is neither a pass nor a fail.".to_string()];
                notes
                    .extend(score.map(|s| format!("Average score across devices: {s:.1} of 100.")));
                Ok(Table {
                    title: "Compliance".into(),
                    notes,
                    columns: vec![
                        "Device", "Site", "Severity", "Rule", "Pack", "Result", "Failing",
                        "Passing", "Waived", "Unknown", "Rule ID",
                    ],
                    rows,
                })
            }
            ReportKind::Audit => {
                let check = self.audit.verify()?;
                let state = if check.intact {
                    "The chain of entries is intact"
                } else {
                    "The chain of entries is BROKEN"
                };
                Ok(Table {
                    title: "Audit log".into(),
                    notes: vec![format!("{state}. Public key: {}", check.public_key)],
                    columns: vec![
                        "Entry",
                        "Time",
                        "Who",
                        "Action",
                        "Subject",
                        "Detail",
                        "Hash",
                        "Signature",
                    ],
                    rows: self
                        .audit
                        .all(&input.query)?
                        .into_iter()
                        .map(|e| {
                            vec![
                                json!(e.seq),
                                json!(e.at),
                                json!(e.actor),
                                json!(e.action),
                                json!(e.subject),
                                json!(e.detail.to_string()),
                                json!(e.hash),
                                json!(e.signature),
                            ]
                        })
                        .collect(),
                })
            }
            _ => Err(Error::invalid("This report has only one format.")),
        }
    }

    /// Name, type and contents of an export.
    pub(crate) fn build(&self, input: &ExportInput) -> Result<(String, &'static str, Vec<u8>)> {
        let one = || input.id.ok_or_else(|| Error::invalid("Choose what to export."));
        let stamp = Moment::now().local("%Y%m%d-%H%M");
        match input.kind {
            ReportKind::Evidence => {
                let id = one()?;
                return Ok((
                    format!("prism-plan-{id}-evidence.json"),
                    "application/json",
                    self.evidence(id)?.into_bytes(),
                ));
            }
            ReportKind::Config => {
                let id = one()?;
                let (device, _) = self.config_version(id)?;
                let host = self.estate().get(device)?.device.hostname.clone();
                return Ok((
                    format!("{}-v{id}.cfg", file_name(&host)),
                    "text/plain",
                    self.config_text(id)?.into_bytes(),
                ));
            }
            ReportKind::Session => {
                let (name, text) = self.session_log(one()?)?;
                return Ok((name, "text/plain", text.into_bytes()));
            }
            ReportKind::Pack => {
                let pack = self
                    .packs()?
                    .into_iter()
                    .find(|p| p.id == input.query)
                    .ok_or_else(|| Error::missing("policy pack"))?;
                let name = format!("prism-policy-{}.json", pack.id);
                return Ok((name, "application/json", serde_json::to_vec_pretty(&pack)?));
            }
            ReportKind::Report => return self.report(&input.query),
            _ => {}
        }
        let table = self.table(input)?;
        let (ext, mime, bytes) = match input.format {
            Format::Csv => ("csv", "text/csv", table.csv()?),
            Format::Xlsx => (
                "xlsx",
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
                table.xlsx()?,
            ),
            Format::Json => ("json", "application/json", table.json()?),
            Format::Html => ("html", "text/html", table.html()),
            Format::Text => return Err(Error::invalid("Choose CSV, Excel, JSON or HTML.")),
        };
        let slug = table.title.to_lowercase().replace(' ', "-");
        Ok((format!("prism-{slug}-{stamp}.{ext}"), mime, bytes))
    }

    pub fn build_export(&self, input: &ExportInput) -> Result<ExportFile> {
        let (name, mime, bytes) = self.build(input)?;
        self.audit_event("export", &name, json!({ "kind": input.kind, "query": input.query }));
        Ok(ExportFile { name, mime: mime.into(), base64: B64.encode(bytes) })
    }

    fn reports_dir(&self) -> PathBuf {
        self.dir.join("reports")
    }

    /// Write a scheduled report, and drop the oldest ones beyond the limit.
    pub(crate) fn write_report(&self, schedule: &str, input: &ExportInput) -> Result<String> {
        let (name, _, bytes) = self.build(input)?;
        let dir = self.reports_dir();
        std::fs::create_dir_all(&dir)?;
        let ext = name.rsplit('.').next().unwrap_or("txt");
        let name =
            format!("{}-{}.{ext}", file_name(schedule), Moment::now().local("%Y%m%d-%H%M%S"));
        std::fs::write(dir.join(&name), bytes)?;
        self.audit_event(
            "schedule.report",
            schedule,
            json!({ "file": name, "query": input.query }),
        );
        for old in self.reports()?.into_iter().skip(KEEP_REPORTS) {
            std::fs::remove_file(dir.join(old.name))?;
        }
        Ok(name)
    }

    /// Scheduled reports on disk, newest first.
    pub fn reports(&self) -> Result<Vec<ReportFile>> {
        let Ok(entries) = std::fs::read_dir(self.reports_dir()) else { return Ok(Vec::new()) };
        let mut out: Vec<ReportFile> = entries
            .filter_map(|e| {
                let e = e.ok()?;
                let meta = e.metadata().ok().filter(std::fs::Metadata::is_file)?;
                Some(ReportFile {
                    name: e.file_name().into_string().ok()?,
                    bytes: meta.len(),
                    created_at: Timestamp::try_from(meta.modified().ok()?).ok()?.into(),
                })
            })
            .collect();
        out.sort_by(|a, b| b.created_at.cmp(&a.created_at).then_with(|| b.name.cmp(&a.name)));
        Ok(out)
    }

    fn report(&self, name: &str) -> Result<(String, &'static str, Vec<u8>)> {
        // Only names PRISM listed itself, so this cannot be pointed at another file.
        let known = self
            .reports()?
            .into_iter()
            .find(|r| r.name == name)
            .ok_or_else(|| Error::missing("report"))?;
        let bytes = std::fs::read(self.reports_dir().join(&known.name))?;
        let mime = match name.rsplit('.').next() {
            Some("csv") => "text/csv",
            Some("json") => "application/json",
            Some("html") => "text/html",
            _ => "application/octet-stream",
        };
        Ok((known.name, mime, bytes))
    }
}

/// The first part of a file name, safe on every system. Whatever is not a letter or a digit
/// becomes one hyphen.
pub(crate) fn file_name(text: &str) -> String {
    let words = text.split(|c: char| !c.is_alphanumeric() && c != '_').filter(|w| !w.is_empty());
    let clean: String = words.collect::<Vec<_>>().join("-").chars().take(60).collect();
    let clean = clean.trim_matches('-');
    if clean.is_empty() { "prism".into() } else { clean.into() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> Table {
        Table {
            title: "Ports".into(),
            notes: vec!["Search: a<b".into()],
            columns: vec!["Device", "Idle days", "Description"],
            rows: vec![
                vec![json!("SW1"), json!(12.25), json!("=HYPERLINK(\"http://x\")")],
                vec![json!("SW2"), Value::Null, json!("<script>alert(1)</script>")],
                vec![json!("SW3"), json!(-4), json!("-12")],
            ],
        }
    }

    #[test]
    fn nothing_from_a_device_can_run_in_a_spreadsheet_or_a_browser() {
        let csv = String::from_utf8(table().csv().unwrap()).unwrap();
        assert!(csv.contains("'=HYPERLINK"), "{csv}");
        assert!(csv.contains("SW3,-4,-12"), "plain numbers stay numbers: {csv}");
        let html = String::from_utf8(table().html()).unwrap();
        assert!(!html.contains("<script>") && html.contains("&lt;script&gt;"));
        assert!(table().xlsx().unwrap().starts_with(b"PK"));
        let json: Value = serde_json::from_slice(&table().json().unwrap()).unwrap();
        assert_eq!(json["rows"][0]["idleDays"], json!(12.25));
    }

    #[test]
    fn file_names_cannot_leave_their_folder() {
        assert_eq!(file_name("../../etc/passwd"), "etc-passwd");
        assert_eq!(file_name("C:\\Windows\\x"), "C-Windows-x");
        assert_eq!(file_name("Report: Zürich, 2nd floor"), "Report-Zürich-2nd-floor");
        assert_eq!(file_name("***"), "prism");
        assert!(file_name(&"é".repeat(500)).len() <= 180);
    }
}
