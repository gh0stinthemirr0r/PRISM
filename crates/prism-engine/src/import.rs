//! Lists of switches the way people have them: an export with headings, cells copied
//! from a spreadsheet, or just addresses one below the other.

use prism_core::time::Moment;
use rusqlite::{Connection, params};
use serde::Serialize;
use serde_json::json;
use std::collections::HashMap;
use std::net::IpAddr;
use ts_rs::TS;

use crate::Engine;
use crate::error::{Error, Result};
use crate::inventory::{ImportReport, endpoints, host, manual_source, named};
use crate::ssh::Endpoint;

const SHOWN: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ImportRow {
    /// The address, until the switch itself says what it is called.
    pub hostname: String,
    pub address: String,
    pub site: String,
    pub role: String,
    pub tags: Vec<String>,
    pub port: Option<u16>,
    /// This address is there already, so its entry is brought up to date.
    pub known: bool,
}

impl ImportRow {
    /// What tells switches of one list apart. Behind a jump host they share an address.
    fn key(&self) -> String {
        match self.port {
            Some(p) if p != 22 => format!("{}:{p}", self.address),
            _ => self.address.clone(),
        }
    }
}

/// What a list would do, before anything is done.
#[derive(Debug, Clone, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ImportPreview {
    pub added: u32,
    pub updated: u32,
    /// Lines that make no sense.
    pub skipped: Vec<String>,
    /// Switches that another source has already. One switch is only kept once.
    pub taken: Vec<String>,
    /// The first of the others.
    pub rows: Vec<ImportRow>,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct List {
    rows: Vec<ImportRow>,
    skipped: Vec<String>,
}

/// What separates the columns, judged by the first line that has any.
fn separator(text: &str) -> u8 {
    let first = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let count = |s: &u8| first.bytes().filter(|b| b == s).count();
    // The last of several with the same count wins, so a comma when there is none.
    b"\t;,".iter().copied().max_by_key(count).unwrap_or(b',')
}

/// Quotes only count as such at the very start of a cell, but people write `a, "b"` too.
fn clean(cell: &str) -> &str {
    let cell = cell.trim();
    cell.strip_prefix('"').and_then(|c| c.strip_suffix('"')).map_or(cell, str::trim)
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Column {
    Hostname,
    Address,
    Site,
    Role,
    Tags,
    Port,
}

fn heading(cell: &str) -> Option<Column> {
    let name: String =
        cell.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    Some(match name.as_str() {
        "hostname" | "name" | "device" | "switch" | "devicename" | "switchname" | "host" => {
            Column::Hostname
        }
        "address"
        | "ip"
        | "ipaddress"
        | "managementip"
        | "managementipaddress"
        | "mgmtip"
        | "mgmtipaddress"
        | "ipv4"
        | "ipv4address"
        | "primaryip" => Column::Address,
        "site" | "location" | "building" => Column::Site,
        "role" | "devicerole" => Column::Role,
        "tags" | "tag" => Column::Tags,
        "port" | "sshport" => Column::Port,
        _ => return None,
    })
}

/// An address, with a port if one is written behind it.
fn address(text: &str) -> Result<(String, Option<u16>)> {
    if text.parse::<IpAddr>().is_err()
        && let Some((h, p)) = text.rsplit_once(':')
        && let Ok(port) = p.parse::<u16>()
        && !h.contains(':')
    {
        return Ok((host(h)?, Some(port)));
    }
    Ok((host(text)?, None))
}

fn looks_like_address(text: &str) -> bool {
    let bare = text.rsplit_once(':').filter(|(h, _)| !h.contains(':')).map_or(text, |(h, _)| h);
    text.parse::<IpAddr>().is_ok() || bare.parse::<IpAddr>().is_ok()
}

fn read_list(text: &str) -> Result<List> {
    let text = text.trim_start_matches('\u{feff}');
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .trim(csv::Trim::All)
        .comment(Some(b'#'))
        .delimiter(separator(text))
        .from_reader(text.as_bytes());

    let mut columns: Option<HashMap<Column, usize>> = None;
    let mut list = List::default();
    let mut at: HashMap<String, usize> = HashMap::new();
    let mut first = true;
    for record in reader.records() {
        let record = match record {
            Ok(r) => r,
            Err(e) => {
                list.skipped.push(e.to_string());
                continue;
            }
        };
        let line = record.position().map_or(0, csv::Position::line);
        let cells: Vec<&str> = record.iter().map(clean).collect();
        if cells.iter().all(|c| c.is_empty()) {
            continue;
        }
        if std::mem::take(&mut first) {
            let found: HashMap<Column, usize> = cells
                .iter()
                .enumerate()
                .filter_map(|(i, cell)| Some((heading(cell)?, i)))
                .collect();
            if found.contains_key(&Column::Hostname) || found.contains_key(&Column::Address) {
                columns = Some(found);
                continue;
            }
        }
        match read_row(&cells, columns.as_ref()) {
            Ok(row) => {
                let key = row.key();
                if let Some(i) = at.get(&key) {
                    list.skipped.push(format!("Line {line}: {key} is listed more than once."));
                    list.rows[*i] = row;
                } else {
                    at.insert(key, list.rows.len());
                    list.rows.push(row);
                }
            }
            Err(e) => list.skipped.push(format!("Line {line}: {}", e.message)),
        }
    }
    if list.rows.is_empty() && list.skipped.is_empty() {
        return Err(Error::invalid("There is nothing in this list."));
    }
    Ok(list)
}

fn read_row(cells: &[&str], columns: Option<&HashMap<Column, usize>>) -> Result<ImportRow> {
    let (name, addr, rest) = match columns {
        Some(columns) => {
            let get =
                |c| columns.get(&c).and_then(|i| cells.get(*i)).copied().unwrap_or("").to_string();
            (
                get(Column::Hostname),
                get(Column::Address),
                [get(Column::Site), get(Column::Role), get(Column::Tags), get(Column::Port)],
            )
        }
        // Without headings, an address speaks for itself and what stands beside it is the name.
        None => {
            let mut cells: Vec<&str> = cells.iter().copied().filter(|c| !c.is_empty()).collect();
            if let [one] = cells[..] {
                cells = one.split_whitespace().collect();
            }
            let i = match (cells.iter().position(|c| looks_like_address(c)), &cells[..]) {
                (Some(i), _) => i,
                (None, [_]) => 0,
                (None, cells) => cells.iter().position(|c| c.contains('.')).ok_or_else(|| {
                    Error::invalid(format!("\"{}\" has no address.", cells.join(" ")))
                })?,
            };
            let name = cells.iter().enumerate().find(|(k, _)| *k != i).map_or("", |(_, c)| c);
            (name.to_string(), cells[i].to_string(), <[String; 4]>::default())
        }
    };
    let [site, role, tags, port] = rest;
    // Either is enough: a name that DNS knows, or an address whose name PRISM will learn.
    let (address, written) = address(if addr.is_empty() { &name } else { &addr })?;
    let hostname = if name.is_empty() { address.clone() } else { named("device", &name)? };
    let port = match port.as_str() {
        "" => written,
        p => Some(p.parse().map_err(|_| Error::invalid(format!("\"{p}\" is not a port number.")))?),
    };
    let tags =
        tags.split([';', '|', ',']).map(|t| t.trim().to_lowercase()).filter(|t| !t.is_empty());
    Ok(ImportRow { hostname, address, site, role, tags: tags.collect(), port, known: false })
}

/// Mark what this source has already, and take out what another one has.
fn compare(c: &Connection, source: Option<i64>, rows: &mut Vec<ImportRow>) -> Result<Vec<String>> {
    let mut lab = false;
    if let Some(source) = source {
        lab = c.query_row("SELECT lab FROM sources WHERE id = ?1", [source], |r| r.get(0))?;
        let mut q =
            c.prepare_cached("SELECT 1 FROM devices WHERE source_id = ?1 AND external_id = ?2")?;
        for r in rows.iter_mut() {
            r.known = q.exists(params![source, r.key()])?;
        }
    }
    let mut taken = Vec::new();
    // The addresses of the simulated network are invented, and somebody may really have them.
    if !lab {
        let others = endpoints(c)?;
        rows.retain(|r| {
            let at = Endpoint { host: r.address.to_lowercase(), port: r.port.unwrap_or(22) };
            match others.get(&at).filter(|_| !r.known) {
                Some(other) => {
                    taken.push(format!("{} is {other} already.", r.key()));
                    false
                }
                None => true,
            }
        });
    }
    Ok(taken)
}

impl Engine {
    /// What a list would add, without adding it.
    pub fn preview_import(&self, text: &str, source: Option<i64>) -> Result<ImportPreview> {
        let mut list = read_list(text)?;
        let taken = self.store.with(|c| compare(c, source, &mut list.rows))?;
        let updated = list.rows.iter().filter(|r| r.known).count() as u32;
        let added = list.rows.len() as u32 - updated;
        list.rows.truncate(SHOWN);
        list.skipped.truncate(SHOWN);
        Ok(ImportPreview { added, updated, skipped: list.skipped, taken, rows: list.rows })
    }

    /// Add the switches of a list, and bring those that are there up to date.
    pub fn import_devices(&self, text: &str, source: Option<i64>) -> Result<ImportReport> {
        let mut list = read_list(text)?;
        if list.rows.is_empty() {
            return Err(Error::invalid("No line of this list has an address.")
                .detail(list.skipped.join("\n")));
        }
        let pattern = self.settings().site_pattern.clone();
        let mut report = ImportReport { skipped: list.skipped, ..ImportReport::default() };
        self.store.tx(|t| {
            let source = match source {
                Some(s) => s,
                None => manual_source(t)?,
            };
            report.taken = compare(t, Some(source), &mut list.rows)?;
            for r in &list.rows {
                let site = if r.site.is_empty() { pattern.site(&r.hostname) } else { r.site.clone() };
                // What the list leaves open does not wipe out what somebody entered.
                t.prepare_cached(
                    "INSERT INTO devices(source_id, external_id, hostname, address, site, role, tags, connect_port, created_at)
                     VALUES (?1,?9,?3,?2,?4,?5,?6,?7,?8)
                     ON CONFLICT(source_id, external_id) DO UPDATE SET
                       hostname = CASE WHEN ?3 = ?2 THEN hostname ELSE ?3 END,
                       site = CASE WHEN ?4 = '' THEN site ELSE ?4 END,
                       role = CASE WHEN ?5 = '' THEN role ELSE ?5 END,
                       tags = CASE WHEN ?6 = '[]' THEN tags ELSE ?6 END,
                       connect_port = COALESCE(?7, connect_port)",
                )?
                .execute(params![
                    source, r.address, r.hostname, site, r.role,
                    serde_json::to_string(&r.tags)?, r.port, Moment::now(), r.key()
                ])?;
                if r.known { report.updated += 1 } else { report.added += 1 }
            }
            let name: String =
                t.query_row("SELECT name FROM sources WHERE id = ?1", [source], |r| r.get(0))?;
            self.audit.append_in(t, &self.actor, "device.import", &name,
                &json!({ "added": report.added, "updated": report.updated, "elsewhere": report.taken.len() }))?;
            Ok(())
        })?;
        self.reload_devices()?;
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(text: &str) -> Vec<(String, String, String, Option<u16>)> {
        let list = read_list(text).unwrap();
        assert_eq!(list.skipped, [""; 0], "{text}");
        list.rows.into_iter().map(|r| (r.hostname, r.address, r.site, r.port)).collect()
    }

    fn one(name: &str, address: &str, site: &str) -> (String, String, String, Option<u16>) {
        (name.into(), address.into(), site.into(), None)
    }

    #[test]
    fn headings_decide_whatever_their_order_and_separator() {
        let wanted = [one("SW1", "10.0.0.1", "HQ"), one("SW2", "10.0.0.2", "Plant 3")];
        for text in [
            "hostname,address,site\nSW1,10.0.0.1,HQ\nSW2,10.0.0.2,Plant 3\n",
            "Site;Management IP;Device Name\r\nHQ;10.0.0.1;SW1\r\nPlant 3;10.0.0.2;SW2\r\n",
            "\u{feff}IP Address\tSerial\tSwitch\tLocation\n10.0.0.1\tX\tSW1\tHQ\n10.0.0.2\tY\tSW2\tPlant 3",
            "\n# from the wiki\nname, ip, building\n\"SW1\", 10.0.0.1, \"HQ\"\n,,\nSW2, 10.0.0.2, Plant 3\n",
        ] {
            assert_eq!(rows(text), wanted, "{text}");
        }
    }

    #[test]
    fn plain_lists_need_no_headings() {
        assert_eq!(
            rows("10.0.0.1\n10.0.0.2\n"),
            [one("10.0.0.1", "10.0.0.1", ""), one("10.0.0.2", "10.0.0.2", "")]
        );
        assert_eq!(
            rows(
                "SW1 10.0.0.1\n10.0.0.2   SW2\nSW3\t10.0.0.3\nsw4.example.net\nSW5 sw5.example.net\n"
            ),
            [
                one("SW1", "10.0.0.1", ""),
                one("SW2", "10.0.0.2", ""),
                one("SW3", "10.0.0.3", ""),
                one("sw4.example.net", "sw4.example.net", ""),
                one("SW5", "sw5.example.net", ""),
            ]
        );
        assert_eq!(rows("fe80::1, SW6"), [one("SW6", "fe80::1", "")]);
        assert_eq!(
            rows("SW7,10.0.0.7:2222")[0],
            ("SW7".into(), "10.0.0.7".into(), String::new(), Some(2222))
        );
    }

    #[test]
    fn one_of_name_and_address_is_enough() {
        assert_eq!(rows("ip\n10.0.0.1"), [one("10.0.0.1", "10.0.0.1", "")]);
        assert_eq!(
            rows("hostname\nsw1.example.net"),
            [one("sw1.example.net", "sw1.example.net", "")]
        );
    }

    #[test]
    fn what_cannot_be_used_is_named_with_its_line() {
        let list = read_list("hostname,address,port\nSW1,10.0.0.1,22\nSW2,not an address,\nSW3,10.0.0.3,ssh\nSW1b,10.0.0.1,\n").unwrap();
        assert_eq!(list.rows.len(), 1);
        assert_eq!(list.rows[0].hostname, "SW1b", "the last line about an address counts");
        assert_eq!(list.skipped.len(), 3);
        assert!(list.skipped[0].starts_with("Line 3:") && list.skipped[1].starts_with("Line 4:"));
        // Headings nobody knows are not taken for a switch.
        let list = read_list("Geraet;Etage\nSW1;10.0.0.1\n").unwrap();
        assert_eq!((list.rows.len(), list.skipped.len()), (1, 1));
        assert!(read_list(" \n\n").is_err());
        for text in ["-oProxyCommand=x", "a b c", "10.0.0.1;rm -rf", "x\u{7}"] {
            let bad = read_list(text).unwrap();
            assert!(bad.rows.iter().all(|r| host(&r.address).is_ok()), "{text}");
        }
    }
}
