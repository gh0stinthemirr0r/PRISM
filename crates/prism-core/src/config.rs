//! Structured device configuration.
//!
//! A running configuration is a tree, not text. Treating it as one lets PRISM
//! answer four questions with a single engine:
//!
//! * **Read**: which lines actually govern this interface, templates included?
//! * **Predict**: what will the configuration look like after these commands?
//! * **Reverse**: which commands take it back to where it was?
//! * **Compare**: what changed between two versions, section by section?

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use ts_rs::TS;

use crate::ifname::IfName;
use crate::model::OsFamily;

mod meaning;
mod spans;
pub use meaning::LONGEST;
use meaning::{
    PerVlan, continues, each, entered, fold, is_neutral, negate, plain, set_line, setting,
};
pub(crate) use meaning::{fitted, is_spread};
pub(crate) use spans::spans;
use spans::{aligned, answers_to};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Node {
    pub text: String,
    pub children: Vec<Node>,
    /// Banner bodies and similar free text: never interpreted as commands.
    pub verbatim: bool,
}

impl Node {
    fn new(text: impl Into<String>) -> Self {
        Self { text: text.into(), children: Vec::new(), verbatim: false }
    }

    pub fn lines(&self) -> impl Iterator<Item = &str> {
        self.children.iter().map(|c| c.text.as_str())
    }

    pub fn has(&self, line: &str) -> bool {
        self.children.iter().any(|c| c.text.eq_ignore_ascii_case(line))
    }

    /// Text following `prefix` on the first line that starts with it.
    pub fn value(&self, prefix: &str) -> Option<&str> {
        self.lines().find_map(|l| strip_words(l, prefix))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Config {
    pub os: OsFamily,
    pub nodes: Vec<Node>,
}

/// One line that applies to an interface, and where it came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct EffectiveLine {
    pub text: String,
    /// Name of the interface template that supplied the line, if any.
    pub template: Option<String>,
}

// ─────────────────────────────────── sections ────────────────────────────────

/// Commands that open a configuration section from anywhere in config mode.
const GLOBAL_OPENERS: &[&str] = &[
    "interface ",
    "router ",
    "line ",
    "ip access-list ",
    "ipv6 access-list ",
    "mac access-list ",
    "policy-map ",
    "class-map ",
    "route-map ",
    "template ",
    "aaa group server ",
    "aaa server radius ",
    "tacacs server ",
    "radius server ",
    "vrf definition ",
    "vrf context ",
    "ip vrf ",
    "flow record ",
    "flow exporter ",
    "flow monitor ",
    "sampler ",
    "key chain ",
    "object-group ",
    "service-template ",
    "parameter-map type ",
    "device-tracking policy ",
    "ipv6 nd raguard policy ",
    "ipv6 dhcp guard policy ",
    "ipv6 snooping policy ",
    "time-range ",
    "crypto pki trustpoint ",
    "crypto isakmp policy ",
    "crypto ikev2 proposal ",
    "crypto ikev2 policy ",
    "crypto ikev2 keyring ",
    "crypto ikev2 profile ",
    "crypto ipsec profile ",
    "mka policy ",
    "eap profile ",
    "dot1x credentials ",
    "event manager applet ",
    "vpc domain ",
    "ip dhcp pool ",
    "vlan access-map ",
    "vlan configuration ",
];
const GLOBAL_OPENERS_EXACT: &[&str] = &[
    "archive",
    "call-home",
    "control-plane",
    "redundancy",
    "spanning-tree mst configuration",
    "stackwise-virtual",
];

/// These open a section only when the word at this position is a number. `vlan internal
/// allocation policy`, `ip sla responder` and `crypto map VPN` on an interface do not.
const NUMBERED_OPENERS: &[(&str, usize)] =
    &[("vlan ", 1), ("track ", 1), ("ip sla ", 2), ("crypto map ", 3)];

/// Single lines that begin like a section.
const NOT_OPENERS: &[&str] = &[
    "ip vrf forwarding",
    "ip vrf receive",
    "ip vrf select",
    "ip vrf sitemap",
    "ip access-list log-update",
    "ip access-list logging",
    "ip access-list persistent",
    "ip access-list resequence",
];

/// Sections where the order of lines changes behavior.
const ORDER_SENSITIVE: &[&str] = &[
    "ip access-list ",
    "ipv6 access-list ",
    "mac access-list ",
    "route-map ",
    "policy-map ",
    "class-map ",
    "event manager ",
    "object-group ",
    "banner ",
    "crypto pki certificate",
];

pub(crate) fn starts_ci(text: &str, prefix: &str) -> bool {
    text.get(..prefix.len()).is_some_and(|t| t.eq_ignore_ascii_case(prefix))
}

/// `strip_words("speed 100", "speed")` → `100`; never matches inside a word.
pub(crate) fn strip_words<'a>(line: &'a str, prefix: &str) -> Option<&'a str> {
    if !starts_ci(line, prefix) {
        return None;
    }
    let rest = &line[prefix.len()..];
    if rest.is_empty() { Some("") } else { rest.starts_with(' ').then(|| rest.trim()) }
}

/// Every command PRISM knows the meaning of, for reading short forms.
pub(crate) fn phrases() -> impl Iterator<Item = &'static str> {
    let openers = GLOBAL_OPENERS.iter().chain(GLOBAL_OPENERS_EXACT).map(|o| o.trim_end());
    meaning::phrases().chain(openers)
}

/// Whether entering `line` in global configuration opens a section.
pub fn opens_section(line: &str) -> bool {
    is_opener(line)
}

/// Whether `line` only restates a default, so a device may not display it.
pub fn restates_default(line: &str, os: OsFamily) -> bool {
    is_neutral(line, os)
}

fn is_opener(line: &str) -> bool {
    let numbered = |n: usize| {
        line.split_whitespace().nth(n).is_some_and(|w| w.starts_with(|c: char| c.is_ascii_digit()))
    };
    GLOBAL_OPENERS_EXACT.iter().any(|o| line.eq_ignore_ascii_case(o))
        || NUMBERED_OPENERS.iter().any(|(o, n)| starts_ci(line, o) && numbered(*n))
        || GLOBAL_OPENERS.iter().any(|o| starts_ci(line, o))
            && !NOT_OPENERS.iter().any(|o| strip_words(line, o).is_some())
}

/// Whether `line`, typed inside the section `parent`, opens a section within it.
pub(crate) fn opens_inside(parent: &str, line: &str) -> bool {
    // `10 class always do-until-failure`
    let numbered = line
        .split_once(' ')
        .filter(|(n, _)| n.bytes().all(|b| b.is_ascii_digit()))
        .map_or("", |(_, rest)| rest);
    [
        ("router ", "address-family "),
        ("vrf definition ", "address-family "),
        ("vrf context ", "address-family "),
        ("policy-map ", "class "),
        ("policy-map ", "event "),
        ("key chain ", "key "),
        ("interface ", "service instance "),
        ("archive", "log config"),
    ]
    .iter()
    .any(|(p, l)| starts_ci(parent, p) && starts_ci(line, l))
        || (starts_ci(parent, "event ") && starts_ci(numbered, "class "))
}

/// Whether `line` leaves the section it is typed in. `exit-address-family` and its kind are
/// also shown in a configuration, where they mean nothing.
pub(crate) fn is_exit(line: &str) -> bool {
    line.eq_ignore_ascii_case("exit") || starts_ci(line, "exit-")
}

pub fn is_order_sensitive(header: &str) -> bool {
    ORDER_SENSITIVE.iter().any(|p| starts_ci(header, p))
}

/// Lines a device rewrites on its own; they are never a change by a person.
fn is_volatile(line: &str) -> bool {
    starts_ci(line, "ntp clock-period")
        || starts_ci(line, "Building configuration")
        || starts_ci(line, "Current configuration")
        || starts_ci(line, "Last configuration change")
        || starts_ci(line, "NVRAM config last updated")
}

/// Compare lines by meaning: `interface Gi1/0/1` is `interface GigabitEthernet1/0/1`.
fn same_header(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    match (strip_words(a, "interface"), strip_words(b, "interface")) {
        (Some(x), Some(y)) => match (IfName::parse(x), IfName::parse(y)) {
            (Some(x), Some(y)) => x == y,
            _ => false,
        },
        (None, None) => {
            let named = spans(a);
            if named.is_empty() { plain(a) == plain(b) } else { named == spans(b) }
        }
        _ => false,
    }
}

/// What [`same_header`] compares, for looking many headers up.
fn key(text: &str) -> String {
    match strip_words(text, "interface").and_then(IfName::parse) {
        Some(name) => format!("interface {name}"),
        None => match spans(text)[..] {
            [span] => span.header(),
            _ => plain(text).into_owned(),
        },
    }
}

/// Where each header is. A 10,000-line configuration is compared in linear time.
fn index(nodes: &[Node]) -> BTreeMap<String, usize> {
    let mut out = BTreeMap::new();
    for (i, node) in nodes.iter().enumerate() {
        out.entry(key(&node.text)).or_insert(i);
    }
    out
}

/// The line that means the same as `text`, among lines of one level.
pub(crate) fn lookup<'a>(nodes: &'a [Node], text: &str) -> Option<&'a Node> {
    nodes.iter().find(|n| same_header(n.text.trim(), text))
}

// ─────────────────────────────────── parsing ─────────────────────────────────

impl Config {
    pub fn parse(text: &str, os: OsFamily) -> Self {
        let mut root = Node::default();
        // (indent, child indexes from root)
        let mut stack: Vec<(usize, Vec<usize>)> = Vec::new();
        let mut lines = text.lines().peekable();

        while let Some(raw) = lines.next() {
            let raw = raw.trim_end_matches(['\r', ' ', '\t']);
            let line = raw.trim_start();
            if line.is_empty() || line.starts_with('!') || is_volatile(line) || is_exit(line) {
                continue;
            }
            if line == "end" {
                break;
            }
            let indent = raw.len() - line.len();

            if indent == 0 && starts_ci(line, "banner ") {
                root.children.push(parse_banner(line, &mut lines));
                stack.clear();
                continue;
            }

            while stack.last().is_some_and(|(i, _)| *i >= indent) {
                stack.pop();
            }
            // A line indented under nothing (truncated output) is kept at top level.
            let mut path = stack.last().map(|(_, p)| p.clone()).unwrap_or_default();
            let parent = node_at(&mut root, &path);
            if continues(line) {
                set_line(parent, line, os);
                continue;
            }
            parent.children.extend(each(line).into_iter().map(Node::new));
            path.push(parent.children.len() - 1);
            stack.push((indent, path));
        }

        root.children.iter_mut().for_each(fold);
        Self { os, nodes: root.children }
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn render(&self) -> String {
        let mut out = String::new();
        for node in &self.nodes {
            render_node(node, 0, self.indent_width(), &mut out);
        }
        out
    }

    fn indent_width(&self) -> usize {
        if self.os == OsFamily::NxOs { 2 } else { 1 }
    }

    /// Stable fingerprint of meaning: comments, timestamps and volatile lines never move it.
    pub fn fingerprint(&self) -> String {
        hex::encode(Sha256::digest(self.render().as_bytes()))
    }

    pub fn line_count(&self) -> usize {
        fn count(n: &Node) -> usize {
            1 + n.children.iter().map(count).sum::<usize>()
        }
        self.nodes.iter().map(count).sum()
    }

    pub fn hostname(&self) -> Option<&str> {
        self.global_value("hostname").or_else(|| self.global_value("switchname"))
    }

    pub fn global_value(&self, prefix: &str) -> Option<&str> {
        self.nodes.iter().find_map(|n| strip_words(&n.text, prefix))
    }

    pub fn has_global(&self, line: &str) -> bool {
        self.nodes.iter().any(|n| n.text.eq_ignore_ascii_case(line))
    }

    pub fn section(&self, header: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| same_header(&n.text, header))
    }

    pub fn sections<'a>(&'a self, prefix: &'a str) -> impl Iterator<Item = &'a Node> {
        self.nodes.iter().filter(move |n| strip_words(&n.text, prefix).is_some())
    }

    pub fn interfaces(&self) -> impl Iterator<Item = (IfName, &Node)> {
        self.nodes.iter().filter_map(|n| {
            strip_words(&n.text, "interface").and_then(IfName::parse).map(|name| (name, n))
        })
    }

    pub fn interface(&self, name: &IfName) -> Option<&Node> {
        // Devices print canonical names, so a plain comparison almost always settles
        // it. Parsing every header on every lookup is what made large stacks slow.
        let header = name.for_os(self.os);
        let exact = |n: &&Node| n.text.strip_prefix("interface ") == Some(header.as_str());
        self.nodes
            .iter()
            .find(exact)
            .or_else(|| self.interfaces().find_map(|(n, node)| (&n == name).then_some(node)))
    }

    /// Every line governing an interface, with `source template` expanded. A line
    /// set directly on the interface overrides the template's value for it.
    pub fn effective_interface(&self, name: &IfName) -> Vec<EffectiveLine> {
        self.interface(name).map_or_else(Vec::new, |node| self.effective_lines(node))
    }

    /// As [`Self::effective_interface`], for a node already in hand.
    pub fn effective_lines(&self, node: &Node) -> Vec<EffectiveLine> {
        let mut out: Vec<EffectiveLine> =
            node.lines().map(|l| EffectiveLine { text: l.to_string(), template: None }).collect();

        for template in node.lines().filter_map(|l| strip_words(l, "source template")) {
            let template = template.split_whitespace().next().unwrap_or(template);
            let Some(body) = self.section(&format!("template {template}")) else { continue };
            for line in body.lines() {
                let overridden = node.lines().any(|own| {
                    let set = |l| setting(l, self.os).map(|s| s.name);
                    plain(own) == plain(line)
                        || strip_words(own, "no").is_some_and(|p| plain(line) == plain(p))
                        || set(own).is_some_and(|k| set(line) == Some(k))
                });
                if !overridden {
                    out.push(EffectiveLine {
                        text: line.to_string(),
                        template: Some(template.to_string()),
                    });
                }
            }
        }
        out
    }
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

fn node_at<'a>(root: &'a mut Node, path: &[usize]) -> &'a mut Node {
    path.iter().fold(root, |node, &i| &mut node.children[i])
}

const BANNERS: &[&str] = &["motd", "login", "exec", "incoming", "prompt-timeout", "slip-ppp"];

/// Split `banner motd ^Ctext^C` into its kind, its delimiter and what follows that.
fn banner_parts(line: &str) -> (String, &str, &str) {
    let mut words = line.splitn(3, ' ');
    let kind = words.nth(1).unwrap_or("").to_ascii_lowercase();
    let rest = words.next().unwrap_or("").trim_start();
    // `show running-config` prints the ETX delimiter as the two characters `^C`.
    let delim =
        if rest.starts_with("^C") { 2 } else { rest.chars().next().map_or(0, char::len_utf8) };
    (kind, &rest[..delim], &rest[delim..])
}

/// Whether a banner command is whole: a kind the device knows, and text that ends on the
/// same line. Without the second, a device takes every line that follows as banner text.
pub fn is_whole_banner(line: &str) -> bool {
    let line = line.trim();
    let (kind, delim, body) = banner_parts(line);
    starts_ci(line, "banner ")
        && BANNERS.contains(&kind.as_str())
        && !delim.is_empty()
        && body.find(delim).is_some_and(|end| end > 0 && end + delim.len() == body.len())
}

fn parse_banner<'a>(line: &str, lines: &mut impl Iterator<Item = &'a str>) -> Node {
    let (kind, delim, body) = banner_parts(line);
    let mut node = Node::new(format!("banner {kind}"));
    node.verbatim = true;
    if delim.is_empty() {
        return node;
    }
    if let Some(end) = body.find(delim) {
        node.children.push(Node::new(&body[..end]));
        return node;
    }
    if !body.is_empty() {
        node.children.push(Node::new(body));
    }
    for raw in lines {
        let raw = raw.trim_end_matches('\r');
        if let Some(end) = raw.find(delim) {
            if end > 0 {
                node.children.push(Node::new(&raw[..end]));
            }
            break;
        }
        node.children.push(Node::new(raw));
    }
    node
}

/// The command that sets a banner, when it fits on one line.
fn banner_command(banner: &Node) -> Option<String> {
    let [only] = banner.children.as_slice() else { return None };
    let delim = ['~', '#', '%', '|', '^'].into_iter().find(|d| !only.text.contains(*d))?;
    Some(format!("{} {delim}{}{delim}", banner.text, only.text)).filter(|c| is_whole_banner(c))
}

fn render_node(node: &Node, depth: usize, width: usize, out: &mut String) {
    if node.verbatim {
        out.push_str(&node.text);
        out.push_str(" ^C\n");
        for child in &node.children {
            out.push_str(&child.text);
            out.push('\n');
        }
        out.push_str("^C\n");
        return;
    }
    out.extend(std::iter::repeat_n(' ', depth * width));
    out.push_str(&node.text);
    out.push('\n');
    for child in &node.children {
        render_node(child, depth + 1, width, out);
    }
}

// ────────────────────────────────── predicting ───────────────────────────────

impl Config {
    /// The configuration that results from entering `commands` in config mode. Lines that
    /// are indented below another belong to it, even where PRISM does not know the section.
    pub fn apply<S: AsRef<str>>(&self, commands: &[S]) -> Config {
        let global = || vec![Vec::new()];
        let mut next = self.clone();
        // Where a line typed now goes, each as indexes from the root. `line vty 0 15` can
        // stand for several sections. One empty path is global configuration.
        let mut context: Vec<Vec<usize>> = global();

        let mut commands = commands.iter().map(AsRef::as_ref).peekable();
        while let Some(command) = commands.next() {
            let line = command.trim();
            if line.is_empty() || line.starts_with('!') || starts_ci(line, "configure ") {
                continue;
            }
            if starts_ci(line, "banner ") {
                let banner = parse_banner(line, &mut commands);
                next.nodes.retain(|n| n.text != banner.text);
                next.nodes.push(banner);
                context = global();
                continue;
            }
            if starts_ci(line, "no banner ") {
                let header = line[3..].trim().to_ascii_lowercase();
                next.nodes.retain(|n| n.text != header);
                context = global();
                continue;
            }
            if line.eq_ignore_ascii_case("end") {
                context = global();
                continue;
            }
            if is_exit(line) {
                for path in &mut context {
                    path.pop();
                }
                context.dedup();
                continue;
            }
            if let Some(target) = strip_words(line, "default interface") {
                let header = format!("interface {target}");
                if let Some(node) = next.nodes.iter_mut().find(|n| same_header(&n.text, &header)) {
                    node.children.clear();
                }
                context = global();
                continue;
            }
            if let Some(positive) = strip_words(line, "no")
                && is_opener(positive)
            {
                if !next.remove_spans(positive) {
                    next.nodes.retain(|n| !same_header(&n.text, positive));
                }
                context = global();
                continue;
            }
            if is_opener(line) {
                context = match next.enter_spans(line) {
                    Some(sections) => sections.into_iter().map(|i| vec![i]).collect(),
                    None => vec![vec![next.enter(line)]],
                };
                continue;
            }

            let has_lines =
                commands.peek().is_some_and(|c| indent(c) > indent(command) && !is_exit(c.trim()));
            let mut root = Node { children: std::mem::take(&mut next.nodes), ..Node::default() };
            for path in &mut context {
                let section = node_at(&mut root, path);
                if has_lines || opens_inside(&section.text, line) {
                    let found = section.children.iter().position(|c| same_header(&c.text, line));
                    path.push(found.unwrap_or_else(|| {
                        section.children.push(Node::new(line));
                        section.children.len() - 1
                    }));
                } else {
                    set_line(section, line, next.os);
                }
            }
            next.nodes = root.children;
        }
        next.rejoin(self);
        next
    }

    /// Where the section `header` is, created when it is not there yet.
    fn enter(&mut self, header: &str) -> usize {
        let found = self.nodes.iter().position(|n| same_header(&n.text, header));
        found.unwrap_or_else(|| {
            self.nodes.push(Node::new(self.canonical_header(header)));
            self.nodes.len() - 1
        })
    }

    fn canonical_header(&self, line: &str) -> String {
        match strip_words(line, "interface").and_then(IfName::parse) {
            Some(name) => format!("interface {}", name.for_os(self.os)),
            None => line.to_string(),
        }
    }
}

pub fn parse_vlan_list(list: &str) -> BTreeSet<u16> {
    let mut out = BTreeSet::new();
    if list.eq_ignore_ascii_case("all") {
        out.extend(1..=4094);
        return out;
    }
    for part in list.split(',') {
        match part.trim().split_once('-') {
            Some((a, b)) => {
                if let (Ok(a), Ok(b)) = (a.trim().parse::<u16>(), b.trim().parse::<u16>()) {
                    out.extend(a..=b.min(4094));
                }
            }
            None => out.extend(part.trim().parse::<u16>().ok()),
        }
    }
    out
}

pub fn format_vlan_list(vlans: &BTreeSet<u16>) -> String {
    if vlans.is_empty() {
        return "none".into();
    }
    let mut parts: Vec<String> = Vec::new();
    let mut iter = vlans.iter().copied().peekable();
    while let Some(start) = iter.next() {
        let mut end = start;
        while iter.peek() == Some(&(end + 1)) {
            end = iter.next().unwrap_or(end);
        }
        parts.push(match end - start {
            0 => start.to_string(),
            1 => format!("{start},{end}"),
            _ => format!("{start}-{end}"),
        });
    }
    parts.join(",")
}

// ─────────────────────────── reversing and comparing ─────────────────────────

/// A difference PRISM refuses to automate, with the reason an operator needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct UnsafeTransition {
    pub section: String,
    pub reason: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum DiffOp {
    Add,
    Remove,
    Context,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DiffLine {
    pub op: DiffOp,
    pub text: String,
}

/// Changes inside one configuration section. An empty path is global config.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SectionDiff {
    pub path: Vec<String>,
    pub lines: Vec<DiffLine>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ConfigDiff {
    pub sections: Vec<SectionDiff>,
    pub added: u32,
    pub removed: u32,
}

impl ConfigDiff {
    pub fn is_empty(&self) -> bool {
        self.sections.is_empty()
    }
}

impl Config {
    /// Commands that turn `self` into `target`. Refuses, rather than guesses, when a
    /// change depends on line order (ACLs, route maps, policy maps).
    pub fn transition(&self, target: &Config) -> Result<Vec<String>, Vec<UnsafeTransition>> {
        let (from, to) = aligned(self, target);
        let (was, will) = (index(&from.nodes), index(&to.nodes));
        let kept = Kept::new(&to.nodes, self.os);
        let mut commands = Vec::new();
        let mut refused = Vec::new();

        // Remove before adding so a replaced value is never briefly duplicated.
        for old in from.nodes.iter().filter(|n| !will.contains_key(&key(&n.text))) {
            if old.verbatim || starts_ci(&old.text, "banner ") {
                commands.push(format!("no {}", old.text));
            } else if spans(&old.text).iter().any(|s| s.is_permanent()) {
                refused.push(UnsafeTransition {
                    section: old.text.clone(),
                    reason: "A device always keeps these lines, so they cannot be removed.".into(),
                });
            } else if is_opener(&old.text) {
                match strip_words(&old.text, "interface").and_then(IfName::parse) {
                    Some(name) if name.kind.is_physical() => {
                        commands.push(format!("default interface {}", name.for_os(self.os)));
                    }
                    _ => commands.push(format!("no {}", old.text)),
                }
            } else {
                commands.extend(kept.removal(&old.text));
            }
        }

        for new in &to.nodes {
            let old = was.get(&key(&new.text)).map(|&i| &from.nodes[i]);
            if new.verbatim {
                if old.is_none_or(|o| o.children != new.children) {
                    match banner_command(new) {
                        Some(command) => commands.push(command),
                        None => refused.push(UnsafeTransition {
                            section: new.text.clone(),
                            reason: "A banner with several lines has to be entered by a person."
                                .into(),
                        }),
                    }
                }
                continue;
            }
            match old {
                Some(old) if old.children == new.children => {}
                Some(old) if is_order_sensitive(&new.text) => refused.push(UnsafeTransition {
                    section: old.text.clone(),
                    reason: "Line order changes how this section behaves, so PRISM will not \
                             rewrite it automatically."
                        .into(),
                }),
                Some(old) => {
                    let body = section_transition(old, new, self.os, &mut refused);
                    if !body.is_empty() {
                        commands.push(new.text.clone());
                        commands.extend(body);
                        commands.push("exit".into());
                    }
                }
                None if commands.contains(&new.text) => {}
                None => {
                    commands.push(entered(&new.text, &from.nodes, self.os).into_owned());
                    if is_opener(&new.text) || !new.children.is_empty() {
                        emit_children(new, 1, &mut commands);
                        commands.push("exit".into());
                    }
                }
            }
        }

        if refused.is_empty() {
            Ok(commands.iter().flat_map(|c| fitted(c)).collect())
        } else {
            Err(refused)
        }
    }

    /// Section-aware difference. Order only counts where order changes behavior.
    pub fn diff(&self, after: &Config) -> ConfigDiff {
        let (old, new) = aligned(self, after);
        let mut out = ConfigDiff::default();
        diff_children(&old.nodes, &new.nodes, &mut Vec::new(), &mut out);
        out.added = count_ops(&out, DiffOp::Add);
        out.removed = count_ops(&out, DiffOp::Remove);
        out
    }

    /// This configuration without lines that merely restate a default. Used when
    /// checking that a device ended up where a change said it would.
    pub fn normalized(&self) -> Config {
        fn strip(nodes: &[Node], os: OsFamily) -> Vec<Node> {
            nodes
                .iter()
                .filter(|n| n.verbatim || !is_neutral(&n.text, os))
                .map(|n| Node {
                    children: if n.verbatim { n.children.clone() } else { strip(&n.children, os) },
                    ..n.clone()
                })
                .collect()
        }
        Config { os: self.os, nodes: strip(&self.nodes, self.os) }
    }

    /// Top-level lines that do not open a section.
    pub fn globals(&self) -> Config {
        let nodes = self
            .nodes
            .iter()
            .filter(|n| n.verbatim || n.children.is_empty() && !is_opener(&n.text))
            .cloned()
            .collect();
        Config { os: self.os, nodes }
    }

    /// This configuration with the named sections taken from `other`.
    pub fn with_sections_from(&self, other: &Config, headers: &[String]) -> Config {
        let mut out = self.focused(headers).into_owned();
        let other = other.focused(headers);
        for header in headers {
            let mine = |n: &Node| answers_to(n, header);
            let at = out.nodes.iter().position(mine);
            out.nodes.retain(|n| !mine(n));
            let at = at.unwrap_or(out.nodes.len());
            out.nodes.splice(at..at, other.nodes.iter().filter(|n| mine(n)).cloned());
        }
        out
    }

    /// This configuration with everything `diff` touched taken from `other`. What
    /// anyone else changed in the meantime stays as it is.
    pub fn with_scope_from(&self, other: &Config, diff: &ConfigDiff) -> Config {
        let mut headers: Vec<String> = Vec::new();
        let mut globals = false;
        for s in &diff.sections {
            match s.path.first() {
                Some(h) => headers.push(h.clone()),
                None => {
                    globals = true;
                    // Whole sections that came or went are listed with the global lines.
                    let whole = |t: &&String| {
                        opens_section(t)
                            || [self, other]
                                .iter()
                                .any(|c| c.section(t).is_some_and(|n| !n.children.is_empty()))
                    };
                    let top = s.lines.iter().map(|l| &l.text).filter(|t| indent(t) == 0);
                    headers.extend(top.filter(whole).cloned());
                }
            }
        }
        headers.dedup();
        let mut out = self.with_sections_from(other, &headers);
        if globals {
            let single = |n: &Node| n.children.is_empty() && !is_opener(&n.text);
            out.nodes.retain(|n| !single(n));
            out.nodes.extend(other.nodes.iter().filter(|n| single(n)).cloned());
        }
        out
    }

    /// Only the named sections (and their contents), for hashing or verification.
    pub fn slice(&self, headers: &[String]) -> Config {
        let from = self.focused(headers);
        let mut nodes = Vec::new();
        for header in headers {
            nodes.extend(from.nodes.iter().filter(|n| answers_to(n, header)).cloned());
        }
        Config { os: self.os, nodes }
    }
}

fn count_ops(diff: &ConfigDiff, op: DiffOp) -> u32 {
    diff.sections.iter().flat_map(|s| &s.lines).filter(|l| l.op == op).count() as u32
}

fn emit_children(node: &Node, depth: usize, out: &mut Vec<String>) {
    for child in &node.children {
        out.push(format!("{}{}", " ".repeat(depth), child.text));
        if !child.children.is_empty() {
            emit_children(child, depth + 1, out);
            out.push(format!("{}exit", " ".repeat(depth + 1)));
        }
    }
}

/// The lines that are to be there in the end.
struct Kept<'a> {
    nodes: &'a [Node],
    /// What they set. Whatever has a new value need not be removed first.
    settings: BTreeSet<String>,
    os: OsFamily,
}

impl<'a> Kept<'a> {
    fn new(nodes: &'a [Node], os: OsFamily) -> Self {
        let settings = nodes.iter().filter_map(|n| setting(&n.text, os)).map(|s| s.name).collect();
        Self { nodes, settings, os }
    }

    /// The command that takes `line` away, unless one of these replaces it.
    fn removal(&self, line: &str) -> Option<String> {
        if let Some(v) = PerVlan::of(line) {
            return v.removal(self.nodes.iter().map(|k| k.text.as_str()));
        }
        let replaced = setting(line, self.os).is_some_and(|s| self.settings.contains(&s.name));
        if replaced { None } else { negate(line, self.os) }
    }
}

fn section_transition(
    old: &Node,
    new: &Node,
    os: OsFamily,
    refused: &mut Vec<UnsafeTransition>,
) -> Vec<String> {
    let nested = |n: &Node| !n.children.is_empty();
    if old.children.iter().any(nested) || new.children.iter().any(nested) {
        refused.push(UnsafeTransition {
            section: new.text.clone(),
            reason: "This section has nested sub-sections; PRISM will not rewrite it \
                     automatically."
                .into(),
        });
        return Vec::new();
    }
    // One command can take other lines along: a new VRF clears the addresses. So each step
    // starts from what the steps before it have left.
    let kept = Kept::new(&new.children, os);
    let mut now = old.clone();
    let mut out: Vec<String> = Vec::new();
    let mut enter = |now: &mut Node, command: &str| {
        set_line(now, command, os);
        out.push(format!(" {command}"));
    };
    for line in old.lines().filter(|l| !new.holds(l)) {
        if now.holds(line)
            && let Some(command) = kept.removal(line)
        {
            enter(&mut now, &command);
        }
    }
    for line in new.lines().filter(|l| !old.holds(l)) {
        if !now.holds(line) {
            enter(&mut now, line);
        }
    }
    for line in new.lines().filter(|l| old.holds(l)) {
        if !now.holds(line) {
            enter(&mut now, line);
        }
    }
    out
}

fn diff_children(old: &[Node], new: &[Node], path: &mut Vec<String>, out: &mut ConfigDiff) {
    let ordered = path.first().is_some_and(|h| is_order_sensitive(h));
    let mut lines = Vec::new();
    let mut nested: Vec<(&Node, &Node)> = Vec::new();

    if ordered {
        let a: Vec<&str> = old.iter().map(|n| n.text.as_str()).collect();
        let b: Vec<&str> = new.iter().map(|n| n.text.as_str()).collect();
        if a != b {
            for change in similar::TextDiff::from_slices(&a, &b).iter_all_changes() {
                lines.push(DiffLine {
                    op: match change.tag() {
                        similar::ChangeTag::Delete => DiffOp::Remove,
                        similar::ChangeTag::Insert => DiffOp::Add,
                        similar::ChangeTag::Equal => DiffOp::Context,
                    },
                    text: change.value().to_string(),
                });
            }
        }
        nested = old
            .iter()
            .filter_map(|o| new.iter().find(|n| n.text == o.text).map(|n| (o, n)))
            .collect();
    } else {
        let (old_index, new_index) = (index(old), index(new));
        for node in old {
            match new_index.get(&key(&node.text)) {
                Some(&i) => nested.push((node, &new[i])),
                None => {
                    lines.push(DiffLine { op: DiffOp::Remove, text: node.text.clone() });
                    push_subtree(node, DiffOp::Remove, 1, &mut lines);
                }
            }
        }
        for node in new {
            if !old_index.contains_key(&key(&node.text)) {
                lines.push(DiffLine { op: DiffOp::Add, text: node.text.clone() });
                push_subtree(node, DiffOp::Add, 1, &mut lines);
            }
        }
    }

    if lines.iter().any(|l| l.op != DiffOp::Context) {
        out.sections.push(SectionDiff { path: path.clone(), lines });
    }
    for (o, n) in nested {
        if o.children != n.children {
            path.push(n.text.clone());
            diff_children(&o.children, &n.children, path, out);
            path.pop();
        }
    }
}

fn push_subtree(node: &Node, op: DiffOp, depth: usize, out: &mut Vec<DiffLine>) {
    for child in &node.children {
        out.push(DiffLine { op, text: format!("{}{}", " ".repeat(depth), child.text) });
        push_subtree(child, op, depth + 1, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const SAMPLE: &str = "\
Building configuration...

Current configuration : 4242 bytes
!
! Last configuration change at 09:14:02 UTC Tue Jul 1 2025 by admin
!
version 17.9
service password-encryption
hostname HQ-ASW01
!
template DOT1X_CLOSED
 dot1x pae authenticator
 mab
 access-session closed
 access-session port-control auto
!
banner motd ^C
Authorized use only.
interface not-a-real-interface
^C
!
interface GigabitEthernet1/0/1
 description USER PORT
 switchport access vlan 20
 switchport mode access
 source template DOT1X_CLOSED
!
interface GigabitEthernet1/0/2
 switchport mode access
!
router ospf 1
 network 10.0.0.0 0.255.255.255 area 0
!
line vty 0 4
 transport input ssh
line vty 5 15
 transport input ssh
!
end
";

    fn cfg(text: &str) -> Config {
        Config::parse(text, OsFamily::IosXe)
    }
    fn port(s: &str) -> IfName {
        IfName::parse(s).unwrap()
    }

    #[test]
    fn interface_blocks_end_where_the_device_says_they_end() {
        // v1 let every global line after the last interface leak into that interface.
        let c = cfg(SAMPLE);
        let last = c.interface(&port("Gi1/0/2")).unwrap();
        assert_eq!(last.lines().collect::<Vec<_>>(), ["switchport mode access"]);
        assert_eq!(c.interfaces().count(), 2, "banner text is not configuration");
    }

    #[test]
    fn a_banner_means_the_same_however_it_is_written() {
        let typed = cfg("").apply(&["banner motd #Authorized use only#"]);
        for shown in [
            "banner motd ^CAuthorized use only^C\n",
            "banner motd ^C\nAuthorized use only\n^C\n",
            "banner motd ~Authorized use only~\n",
        ] {
            assert_eq!(cfg(shown), typed, "{shown}");
        }
        assert_eq!(cfg(&typed.render()), typed);

        // One line can be put back as it was. Several lines need a person.
        let before = cfg("banner motd ^CKeep ~out~^C\n");
        let back = typed.transition(&before).unwrap();
        assert_eq!(back, ["banner motd #Keep ~out~#"]);
        assert_eq!(typed.apply(&back), before);
        assert_eq!(typed.transition(&cfg("")).unwrap(), ["no banner motd"]);
        assert!(cfg("").apply(&["no banner motd"]).is_empty());
        assert!(typed.transition(&cfg("banner motd ^C\none\ntwo\n^C\n")).is_err());
    }

    #[test]
    fn a_banner_that_does_not_end_swallows_what_follows() {
        let c = cfg("").apply(&[
            "banner login ^",
            "interface Gi1/0/1",
            "shutdown",
            "^",
            "hostname SW1",
        ]);
        assert_eq!(c.interfaces().count(), 0);
        assert_eq!(c.hostname(), Some("SW1"));
        for whole in ["banner motd #Hi#", "banner login ^CHi^C", "banner exec ~a, b.~"] {
            assert!(is_whole_banner(whole), "{whole}");
        }
        for broken in [
            "banner motd ^",
            "banner motd #Hi",
            "banner motd #Hi# there#",
            "banner motd",
            "banner motd ##",
            "banner nope #Hi#",
        ] {
            assert!(!is_whole_banner(broken), "{broken}");
        }
    }

    #[test]
    fn any_spelling_finds_the_port() {
        let c = cfg(SAMPLE);
        for s in ["Gi1/0/1", "GigabitEthernet1/0/1", "gigabitethernet1/0/1"] {
            assert_eq!(c.interface(&port(s)).unwrap().value("description"), Some("USER PORT"));
        }
    }

    #[test]
    fn templates_are_expanded_with_provenance_and_overrides() {
        let mut c = cfg(SAMPLE);
        let lines = c.effective_interface(&port("Gi1/0/1"));
        let mab = lines.iter().find(|l| l.text == "mab").expect("mab comes from the template");
        assert_eq!(mab.template.as_deref(), Some("DOT1X_CLOSED"));

        c = c.apply(&["interface Gi1/0/1", "access-session port-control force-authorized"]);
        let lines = c.effective_interface(&port("Gi1/0/1"));
        let control: Vec<_> =
            lines.iter().filter(|l| l.text.starts_with("access-session port-control")).collect();
        assert_eq!(control.len(), 1, "the interface wins over its template");
        assert!(control[0].text.ends_with("force-authorized"));
    }

    #[test]
    fn fingerprint_ignores_what_the_device_rewrites_by_itself() {
        let later = SAMPLE
            .replace("4242 bytes", "9999 bytes")
            .replace("09:14:02 UTC Tue Jul 1 2025", "23:59:59 UTC Wed Dec 31 2025");
        assert_eq!(cfg(SAMPLE).fingerprint(), cfg(&later).fingerprint());
        let changed = SAMPLE.replace("vlan 20", "vlan 30");
        assert_ne!(cfg(SAMPLE).fingerprint(), cfg(&changed).fingerprint());
    }

    #[test]
    fn apply_replaces_single_values_and_honors_no() {
        let c = cfg(SAMPLE).apply(&[
            "interface GigabitEthernet1/0/1",
            " switchport access vlan 30",
            " no description",
            " shutdown",
            "exit",
            "no ip http server",
            "ip ssh version 2",
        ]);
        let p = c.interface(&port("Gi1/0/1")).unwrap();
        assert_eq!(p.value("switchport access vlan"), Some("30"));
        assert!(p.value("description").is_none());
        assert!(p.has("shutdown"));
        assert!(c.has_global("no ip http server"), "off-by-choice is stored");
        assert!(c.has_global("ip ssh version 2"));

        let c = c.apply(&["interface Gi1/0/1", "no shutdown", "end", "ip http server"]);
        assert!(!c.interface(&port("Gi1/0/1")).unwrap().has("shutdown"));
        assert!(!c.has_global("no ip http server"));
    }

    #[test]
    fn trunk_vlan_add_and_remove_merge() {
        let c = cfg("interface Te1/1/1\n switchport trunk allowed vlan 10,20,30-32\n").apply(&[
            "interface Te1/1/1",
            "switchport trunk allowed vlan add 33,40",
            "switchport trunk allowed vlan remove 20",
        ]);
        let p = c.interface(&port("Te1/1/1")).unwrap();
        assert_eq!(p.value("switchport trunk allowed vlan"), Some("10,30-33,40"));
    }

    #[test]
    fn no_switchport_does_not_leave_stale_layer2_lines() {
        let c = cfg("interface Gi1/0/3\n switchport mode access\n switchport access vlan 5\n")
            .apply(&["interface Gi1/0/3", "no switchport"]);
        let lines: Vec<_> = c.interface(&port("Gi1/0/3")).unwrap().lines().collect();
        assert_eq!(lines, ["no switchport"]);
    }

    #[test]
    fn transition_produces_a_working_rollback() {
        let before = cfg(SAMPLE);
        let after = before.apply(&[
            "interface Gi1/0/1",
            "description PRISM-PARKED",
            "switchport access vlan 666",
            "shutdown",
            "exit",
            "ip ssh version 2",
        ]);
        let rollback = after.transition(&before).unwrap();
        assert!(after.apply(&rollback).diff(&before).is_empty(), "{rollback:#?}");
        assert!(rollback.iter().any(|c| c.trim() == "no shutdown"));
        assert!(rollback.iter().any(|c| c.trim() == "description USER PORT"));
    }

    #[test]
    fn a_half_applied_change_is_taken_back_without_touching_anything_else() {
        let before = cfg(
            "ip http server\ninterface Gi1/0/1\n description A\ninterface Gi1/0/2\n description B\n",
        );
        let planned = before.apply(&[
            "no ip http server",
            "vlan 99",
            "name NEW",
            "exit",
            "interface Gi1/0/1",
            "description X",
            "shutdown",
        ]);
        let diff = before.diff(&planned);
        // Only part of it arrived, and someone else edited another port.
        let now = before.apply(&[
            "vlan 99",
            "exit",
            "interface Gi1/0/1",
            "description X",
            "exit",
            "interface Gi1/0/2",
            "description THEIRS",
        ]);
        let target = now.with_scope_from(&before, &diff);
        let reached = now.apply(&now.transition(&target).unwrap());
        assert!(reached.section("vlan 99").is_none());
        assert_eq!(reached.interface(&port("Gi1/0/1")).unwrap().value("description"), Some("A"));
        assert_eq!(
            reached.interface(&port("Gi1/0/2")).unwrap().value("description"),
            Some("THEIRS")
        );
        assert!(reached.has_global("ip http server"));
    }

    #[test]
    fn undoing_an_explicit_default_never_shuts_a_port_or_opens_a_service() {
        let a =
            cfg("no ip http server\nno ip source-route\ninterface Gi1/0/1\n no shutdown\n mab\n");
        let b = cfg("interface Gi1/0/1\n mab\n");
        let commands = a.transition(&b).unwrap();
        assert_eq!(commands, ["default ip http server", "ip source-route"]);
        assert!(a.apply(&commands).normalized().diff(&b).is_empty());
    }

    #[test]
    fn default_on_features_leave_nothing_behind_when_turned_back_on() {
        let c = cfg("no ip source-route\n").apply(&["ip source-route"]);
        assert!(c.is_empty(), "the device does not display a default");
        let c = cfg("ip http server\n").apply(&["no ip http server"]);
        assert!(c.has_global("no ip http server"));
        assert!(c.apply(&["default ip http server"]).is_empty());
    }

    #[test]
    fn refuses_to_rewrite_order_sensitive_sections() {
        let a =
            cfg("ip access-list extended MGMT\n permit ip host 10.0.0.1 any\n deny ip any any\n");
        let b =
            cfg("ip access-list extended MGMT\n deny ip any any\n permit ip host 10.0.0.1 any\n");
        let refused = a.transition(&b).unwrap_err();
        assert!(refused[0].section.contains("MGMT"));
        assert!(!a.diff(&b).is_empty(), "a reordered ACL is a real change");
    }

    #[test]
    fn diff_is_section_aware_and_order_blind_where_order_is_noise() {
        let a = cfg("interface Gi1/0/1\n description A\n switchport mode access\n");
        let b = cfg("interface Gi1/0/1\n switchport mode access\n description A\n");
        assert!(a.diff(&b).is_empty());
        let c = cfg("interface Gi1/0/1\n switchport mode access\n description B\n");
        let d = a.diff(&c);
        assert_eq!((d.added, d.removed), (1, 1));
        assert_eq!(d.sections[0].path, ["interface Gi1/0/1"]);
    }

    #[test]
    fn nxos_uses_its_own_indentation_and_names() {
        let c = Config::parse(
            "!Command: show running-config\nversion 9.3(11)\nhostname DC-N9K\ninterface port-channel1\n  switchport mode trunk\ninterface Ethernet1/5\n  description db01\n  no shutdown\n",
            OsFamily::NxOs,
        );
        assert_eq!(c.interface(&port("Po1")).unwrap().value("switchport mode"), Some("trunk"));
        assert!(c.render().contains("\n  description db01\n"));
    }

    // ── properties ──

    fn iface_line() -> impl Strategy<Value = String> {
        prop_oneof![
            (1u16..4000).prop_map(|v| format!("switchport access vlan {v}")),
            (1u16..4000).prop_map(|v| format!("switchport voice vlan {v}")),
            "[A-Z]{1,8}".prop_map(|d| format!("description {d}")),
            Just("shutdown".to_string()),
            Just("no shutdown".to_string()),
            Just("no cdp enable".to_string()),
            Just("mab".to_string()),
            Just("switchport mode access".to_string()),
            Just("spanning-tree portfast".to_string()),
            Just("dot1x pae authenticator".to_string()),
            Just("authentication periodic".to_string()),
            (1u32..100).prop_map(|v| format!("storm-control broadcast level {v}.00")),
            vlans().prop_map(|v| format!("switchport trunk allowed vlan {v}")),
            vlans().prop_map(|v| format!("switchport trunk allowed vlan remove {v}")),
            prop::sample::select(vec![
                "no switchport",
                "switchport",
                "vrf forwarding RED",
                "vrf forwarding BLUE",
                "no vrf forwarding",
                "ip address 10.0.0.1 255.255.255.0",
                "ip address 10.0.0.2 255.255.255.0",
                "ip address 10.0.1.1 255.255.255.0 secondary",
                "ip access-group A in",
                "ip access-group B in",
                "ip access-group A out",
                "speed 100",
                "speed auto",
                "no speed",
                "power inline never",
                "power inline port priority high",
                "switchport port-security",
                "switchport port-security maximum 3",
                "no switchport port-security",
                "switchport nonegotiate",
            ])
            .prop_map(String::from),
        ]
    }

    fn vlans() -> impl Strategy<Value = String> {
        prop::collection::btree_set(1u16..12, 1..6).prop_map(|v| format_vlan_list(&v))
    }

    fn arb_config() -> impl Strategy<Value = Config> {
        let global = prop_oneof![
            Just("ip ssh version 2".to_string()),
            Just("service password-encryption".to_string()),
            Just("no ip http server".to_string()),
            Just("ip http server".to_string()),
            Just("no ip source-route".to_string()),
            "[A-Z]{1,8}".prop_map(|h| format!("hostname {h}")),
            (1u8..4, prop::sample::select(vec!["", " prefer", " version 3"]))
                .prop_map(|(h, more)| format!("ntp server 10.0.0.{h}{more}")),
            (0u8..3, prop::sample::select(vec!["", " privilege 1", " privilege 15"]))
                .prop_map(|(u, level)| format!("username u{u}{level} secret 9 $9${u}")),
            (0u8..3, prop::sample::select(vec!["RO", "RW 10", "ro 20"]))
                .prop_map(|(c, may)| format!("snmp-server community c{c} {may}")),
            (vlans(), 0u16..3)
                .prop_map(|(v, p)| format!("spanning-tree vlan {v} priority {}", p * 4096)),
            vlans().prop_map(|v| format!("ip dhcp snooping vlan {v}")),
            vlans().prop_map(|v| format!("no ip dhcp snooping vlan {v}")),
            (0u8..2, 1u8..3, prop::sample::select(vec!["", " 250", " name X"])).prop_map(
                |(net, hop, more)| format!("ip route 10.{net}.0.0 255.255.0.0 10.9.9.{hop}{more}")
            ),
            prop::sample::select(vec![
                "ip dhcp snooping",
                "no ip dhcp snooping",
                "ip name-server 10.0.0.1 10.0.0.2",
                "ip name-server 10.0.0.2 10.0.0.3",
                "no ip name-server 10.0.0.2",
                "aaa authentication login default local",
                "aaa authentication login default group tacacs+ local",
                "no aaa authentication login default",
                "logging trap informational",
                "logging trap warnings",
                "spanning-tree portfast default",
                "spanning-tree portfast bpduguard default",
                "snmp-server host 10.0.0.1 version 2c c1",
                "snmp-server host 10.0.0.2 traps version 2c c1",
            ])
            .prop_map(String::from),
        ];
        (
            proptest::collection::vec(global, 0..6),
            proptest::collection::vec(
                (1u8..12, proptest::collection::vec(iface_line(), 0..7)),
                0..8,
            ),
        )
            .prop_map(|(globals, ifaces)| {
                let mut commands = globals;
                for (n, lines) in ifaces {
                    commands.push(format!("interface GigabitEthernet1/0/{n}"));
                    commands.extend(lines);
                    commands.push("exit".into());
                }
                Config { os: OsFamily::IosXe, nodes: vec![] }.apply(&commands)
            })
    }

    proptest! {
        /// Rollback correctness: for any two states, the generated commands get there.
        #[test]
        fn transition_always_reaches_the_target(a in arb_config(), b in arb_config()) {
            let commands = a.transition(&b).unwrap();
            let reached = a.apply(&commands);
            // `default interface` keeps an empty stanza, exactly as a switch does.
            let strip = |c: &Config| Config {
                os: c.os,
                nodes: c.nodes.iter()
                    .filter(|n| !(n.text.starts_with("interface") && n.children.is_empty()))
                    .cloned().collect(),
            };
            let d = strip(&reached.normalized()).diff(&strip(&b.normalized()));
            prop_assert!(d.is_empty(), "commands {commands:#?}\ndiff {d:#?}");
        }

        /// Applying the same change twice is the same as applying it once.
        #[test]
        fn apply_is_idempotent(a in arb_config(), b in arb_config()) {
            let commands = a.transition(&b).unwrap();
            let once = a.apply(&commands);
            prop_assert!(once.apply(&commands).diff(&once).is_empty());
        }

        #[test]
        fn render_then_parse_is_lossless(a in arb_config()) {
            prop_assert_eq!(cfg(&a.render()).nodes, a.nodes);
        }

        #[test]
        fn parser_never_panics(text in "(?s).{0,400}") {
            let _ = cfg(&text).render();
        }

        #[test]
        fn vlan_lists_round_trip(v in proptest::collection::btree_set(1u16..4094, 1..40)) {
            prop_assert_eq!(parse_vlan_list(&format_vlan_list(&v)), v);
        }
    }
}
