//! Reading commands that a person typed or pasted.
//!
//! A device takes lines one at a time, and its current mode decides what each one means. PRISM
//! has to know that before anything is sent. Otherwise its prediction, its difference and its
//! way back describe something else than what the device then does. So typed text becomes a
//! script that leaves nothing open: every word is spelled out, every section is entered and
//! left on purpose, and every port is named. What could mean two things is asked about.
//!
//! What PRISM shows is what it sends, so spelling a word out can never surprise anyone.

use regex::Regex;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use crate::config::{self, starts_ci, strip_words};
use crate::ifname::IfName;
use crate::model::OsFamily;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Script {
    /// One space deeper for each level, and `exit` after every section.
    pub commands: Vec<String>,
    /// What has to be rewritten before the script can be used.
    pub problems: Vec<String>,
    /// Commands PRISM has never heard of. The device may know them.
    pub unknown: BTreeSet<String>,
}

/// Read commands for a whole device.
pub fn read<S: AsRef<str>>(lines: &[S], os: OsFamily) -> Script {
    Reader { os, per_port: false, done: Vec::new(), open: Vec::new(), out: Script::default() }
        .read(lines)
}

/// Read commands that are meant for each of several ports. They come back indented, ready to
/// follow the name of a port.
pub fn read_for_port<S: AsRef<str>>(lines: &[S], os: OsFamily) -> Script {
    let port = Open {
        entry: Entry { texts: vec!["interface".into()], opens: true, lines: Vec::new() },
        indent: -1,
        layout: Layout::Indented,
        guessed: false,
    };
    Reader { os, per_port: true, done: Vec::new(), open: vec![port], out: Script::default() }
        .read(lines)
}

// ─────────────────────────────────── layout ──────────────────────────────────

/// A command, with the lines inside it when it opens a section.
struct Entry {
    /// The same command for each thing it names: `interface range` is one section per port.
    texts: Vec<String>,
    opens: bool,
    lines: Vec<Entry>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Layout {
    /// No line seen yet.
    Open,
    /// Its lines are as far left as its header, as people type them.
    Flat,
    /// Its lines are indented, as a configuration is displayed.
    Indented,
}

struct Open {
    entry: Entry,
    indent: i32,
    layout: Layout,
    /// Only the layout says that this is a section.
    guessed: bool,
}

impl Open {
    fn header(&self) -> &str {
        &self.entry.texts[0]
    }
}

struct Reader {
    os: OsFamily,
    per_port: bool,
    done: Vec<Entry>,
    open: Vec<Open>,
    out: Script,
}

/// `HQ-ASW01(config-if)#` in front of a line that was copied from a terminal.
static PROMPT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[A-Za-z][\w.\-]*(\([\w\-]+\))?[#>]\s*").expect("static pattern is valid")
});

/// How far a line is indented, and what it says.
fn measure(raw: &str) -> (i32, &str) {
    let mut text = raw.trim();
    let mut prompted = false;
    while let Some(prompt) = PROMPT.find(text) {
        text = &text[prompt.end()..];
        prompted = true;
    }
    if prompted {
        return (0, text);
    }
    let lead = &raw[..raw.len() - raw.trim_start().len()];
    (lead.chars().map(|c| if c == '\t' { 8 } else { 1 }).sum(), text)
}

impl Reader {
    fn read<S: AsRef<str>>(mut self, lines: &[S]) -> Script {
        let lines: Vec<(i32, &str)> =
            lines.iter().map(|l| measure(l.as_ref())).filter(|(_, t)| !t.is_empty()).collect();
        // Getting into configuration mode, out of it and saving are PRISM's part.
        let ends = |t: &str| t.starts_with('!') || config::is_exit(t) || leaves_config(t);
        let last = lines.iter().rposition(|(_, t)| !ends(t)).map_or(0, |i| i + 1);
        for (i, &(indent, text)) in lines[..last].iter().enumerate() {
            let next = lines[i + 1..last].iter().find(|(_, t)| !t.starts_with('!'));
            if i < 2 && enters_config(text) {
                continue;
            }
            let deeper = next.is_some_and(|(n, t)| *n > indent && !config::is_exit(t));
            if self.line(indent, text, deeper).is_err() {
                // What follows an unfinished banner is text, not commands.
                break;
            }
        }
        while self.close() {}
        let entries = if self.per_port {
            self.open.pop().map(|port| port.entry.lines).unwrap_or_default()
        } else {
            self.done
        };
        write(&entries, usize::from(self.per_port), &mut self.out.commands);
        self.out
    }

    /// Leave the innermost section. The port that per-port commands are for stays open.
    fn close(&mut self) -> bool {
        if self.open.len() <= usize::from(self.per_port) {
            return false;
        }
        if let Some(mut done) = self.open.pop() {
            // What followed turned out to belong elsewhere.
            done.entry.opens = !done.guessed || !done.entry.lines.is_empty();
            self.push(done.entry);
        }
        true
    }

    fn push(&mut self, entry: Entry) {
        match self.open.last_mut() {
            Some(section) => section.entry.lines.push(entry),
            None => self.done.push(entry),
        }
    }

    /// Whether indentation says that a line this far left is outside the innermost section.
    fn is_left_of(&self, indent: i32) -> bool {
        let Some(top) = self.open.last() else { return false };
        let parent = self.open.iter().rev().nth(1).map_or(Layout::Open, |p| p.layout);
        indent <= top.indent
            && match top.layout {
                Layout::Indented => true,
                Layout::Flat => false,
                Layout::Open => parent == Layout::Indented,
            }
    }

    fn problem(&mut self, text: String) {
        if !self.out.problems.contains(&text) {
            self.out.problems.push(text);
        }
    }

    /// `Err` when nothing after this line can be read.
    fn line(&mut self, indent: i32, text: &str, deeper: bool) -> Result<(), ()> {
        if text.starts_with('!') {
            // A comment is how people and devices separate sections.
            while self.open.last().is_some_and(|o| o.indent >= indent) && self.close() {}
            return Ok(());
        }
        // Right below `class C` and just as far left, a line can be the first one in it, which
        // is how a device takes it, or the next one after an empty class.
        let doubtful = match &self.open[..] {
            [.., outer, top] => {
                outer.layout == Layout::Indented
                    && top.layout == Layout::Open
                    && top.indent == indent
            }
            _ => false,
        };
        let doubtful = self.open.last().filter(|_| doubtful).map(|top| top.header().to_string());
        let mut left = false;
        while self.is_left_of(indent) && self.close() {
            left = true;
        }
        if config::is_exit(text) {
            // With indentation the section has ended already, and `exit` only confirms it.
            if !left {
                self.close();
            }
            return Ok(());
        }
        // Whatever the line turns out to be, its indentation shows how the section is laid out.
        if self.open.last().is_some_and(|top| indent > top.indent) {
            self.settle(indent);
        }

        let words = match self.spell(text) {
            Ok(words) => words,
            Err(problem) => {
                self.problem(problem);
                return Ok(());
            }
        };
        let line = words.texts[0].clone();
        if starts_ci(&line, "banner ") && !config::is_whole_banner(&line) {
            self.problem(
                "A banner needs its whole text on one line, as in “banner login ~text~”".into(),
            );
            return Err(());
        }
        if !words.known {
            self.out.unknown.insert(line.clone());
        }

        let within = self.open.iter().rposition(|o| config::opens_inside(o.header(), &line));
        if let Some(level) = within {
            while self.open.len() > level + 1 && self.close() {}
            self.enter(words.texts, indent, false);
            return Ok(());
        }
        if config::opens_section(&line) {
            if self.per_port {
                self.problem(format!(
                    "“{line}” opens a section of its own. These commands are used for every port \
                     you chose, so they must not name one"
                ));
                return Ok(());
            }
            while self.close() {}
            self.enter(words.texts, indent, false);
            return Ok(());
        }

        let first = split_word(strip_words(&line, "no").unwrap_or(&line)).0.to_string();
        if let Some(header) = doubtful.filter(|h| !words.known || takes(h, &first)) {
            self.problem(format!(
                "“{line}” could be part of “{header}” or come after it. Indent it by one more \
                 space, or put “exit” before it"
            ));
            return Ok(());
        }
        // A line that only the section around this one takes leaves this one.
        if let [outer @ .., top] = &self.open[..]
            && !takes(top.header(), &first)
            && let Some(level) = outer.iter().rposition(|o| takes(o.header(), &first))
        {
            if indent > top.indent && top.layout != Layout::Flat {
                let (outer, inner) = (outer[level].header(), top.header());
                let text = format!("“{line}” is part of “{outer}”. Move it out of “{inner}”");
                self.problem(text);
                return Ok(());
            }
            while self.open.len() > level + 1 && self.close() {}
        }
        if let Some(top) = self.open.last()
            && is_device_wide(top.header(), &line)
        {
            if self.per_port {
                self.problem(format!(
                    "“{line}” is for the whole device, so it cannot be used for each port"
                ));
                return Ok(());
            }
            if indent > top.indent && top.layout != Layout::Flat {
                let header = top.header().to_string();
                self.problem(format!(
                    "“{line}” is for the whole device. Move it out of “{header}”"
                ));
                return Ok(());
            }
            while self.close() {}
        }
        if self.open.is_empty() && belongs_inside(&line) {
            let first = strip_words(&line, "no").unwrap_or(&line);
            let example = if INTERFACE.contains(&split_word(first).0) {
                ", such as below an interface"
            } else {
                ""
            };
            self.problem(format!(
                "“{line}” only works inside a section{example}. Put it there, indented by one space"
            ));
            return Ok(());
        }
        if deeper && !words.complete {
            // A section PRISM does not know. The layout says what is in it.
            self.enter(words.texts, indent, true);
        } else {
            self.settle(indent);
            self.push(Entry { texts: words.texts, opens: false, lines: Vec::new() });
        }
        Ok(())
    }

    /// The first line in a section shows how the section is laid out.
    fn settle(&mut self, indent: i32) {
        if let Some(top) = self.open.last_mut()
            && top.layout == Layout::Open
        {
            top.layout = if indent > top.indent { Layout::Indented } else { Layout::Flat };
        }
    }

    fn enter(&mut self, texts: Vec<String>, indent: i32, guessed: bool) {
        self.settle(indent);
        let entry = Entry { texts, opens: true, lines: Vec::new() };
        self.open.push(Open { entry, indent, layout: Layout::Open, guessed });
    }
}

fn enters_config(text: &str) -> bool {
    let words: Vec<String> = text.split_whitespace().map(str::to_ascii_lowercase).collect();
    match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["en" | "ena" | "enable"] => true,
        [c] => c.len() >= 4 && "configure".starts_with(c),
        [c, t] => c.len() >= 4 && "configure".starts_with(c) && "terminal".starts_with(t),
        _ => false,
    }
}

/// `end`, and the ways to save.
fn leaves_config(text: &str) -> bool {
    let words: Vec<String> = text.split_whitespace().map(str::to_ascii_lowercase).collect();
    let short =
        |typed: &str, word: &str, least: usize| typed.len() >= least && word.starts_with(typed);
    match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["end"] => true,
        [w] => short(w, "write", 2),
        [w, m] => short(w, "write", 2) && short(m, "memory", 3),
        [c, r, s] => {
            short(c, "copy", 3) && short(r, "running-config", 3) && short(s, "startup-config", 5)
        }
        _ => false,
    }
}

fn write(entries: &[Entry], depth: usize, out: &mut Vec<String>) {
    for entry in entries {
        for text in &entry.texts {
            out.push(format!("{}{text}", " ".repeat(depth)));
            if entry.opens {
                write(&entry.lines, depth + 1, out);
                let depth = if depth == 0 { 0 } else { depth + 1 };
                out.push(format!("{}exit", " ".repeat(depth)));
            }
        }
    }
}

// ────────────────────────────────── spelling ─────────────────────────────────

struct Spelled {
    texts: Vec<String>,
    /// The first word is a command PRISM knows.
    known: bool,
    /// Every keyword is known, and nothing can be inside it.
    complete: bool,
}

/// What can follow the words typed so far.
#[derive(Default)]
struct Keyword {
    next: BTreeMap<&'static str, Keyword>,
    /// The command may end here, or go on with values.
    whole: bool,
}

/// Stands for one word that is a value. The settings in [`config`] write it as `*` or `_`.
const VALUE: &str = "<>";

/// Commands people shorten. `a|b` are alternatives.
const PHRASES: &[&str] = &[
    // interfaces
    "access-session closed|control-direction|host-mode|port-control",
    "authentication open|periodic",
    "authentication event fail action authorize|next-method",
    "authentication event server alive action reinitialize",
    "authentication event server dead action authorize voice|vlan",
    "authentication event no-response action authorize",
    "auto qos",
    "channel-group <> mode active|auto|desirable|on|passive",
    "channel-protocol lacp|pagp",
    "device-tracking",
    "dot1x pae authenticator|both|supplicant",
    "ip access-group <> in|out",
    "ip address dhcp",
    "ip arp inspection trust",
    "ip dhcp snooping trust",
    "ip helper-address",
    "ip verify source",
    "ip vrf forwarding",
    "ipv6 address|enable|traffic-filter",
    "lacp port-priority",
    "lacp rate fast|normal",
    "logging event link-status|trunk-status",
    "mab eap",
    "macro apply|description|trace",
    "negotiation auto",
    "power inline auto|never|port|static",
    "shutdown",
    "spanning-tree bpdufilter disable|enable",
    "spanning-tree bpduguard disable|enable",
    "spanning-tree cost|port-priority",
    "spanning-tree guard loop|none|root",
    "spanning-tree link-type point-to-point|shared",
    "spanning-tree portfast disable|edge|network|trunk",
    "speed auto|nonegotiate",
    "switchport block multicast|unicast",
    "switchport mode access|dot1q-tunnel|trunk",
    "switchport mode dynamic auto|desirable",
    "switchport nonegotiate",
    "switchport port-security",
    "switchport port-security aging static|time|type",
    "switchport port-security mac-address sticky",
    "switchport port-security violation protect|restrict|shutdown",
    "switchport protected",
    "switchport trunk allowed vlan add|all|except|none|remove",
    "switchport trunk encapsulation dot1q|negotiate",
    "udld port aggressive|disable",
    "vrf forwarding",
    // lines
    "access-class <> in|out",
    "accounting commands|exec",
    "authorization commands|exec",
    "exec",
    "history size",
    "length",
    "line aux|con|vty",
    "logging synchronous",
    "login authentication|local|tacacs",
    "stopbits",
    "transport input all|none|ssh|telnet",
    "transport output all|none|ssh|telnet",
    "transport preferred none|ssh|telnet",
    // the whole device
    "aaa accounting commands|dot1x|exec|identity|network|system|update",
    "aaa authentication dot1x|enable|login",
    "aaa authorization auth-proxy|commands|config-commands|console|exec|network",
    "aaa new-model",
    "aaa session-id common|unique",
    "banner exec|incoming|login|motd",
    "cdp holdtime|run|timer",
    "clock timezone",
    "crypto key generate|zeroize",
    "default interface",
    "dot1x critical|logging|system-auth-control",
    "enable password|secret",
    "errdisable detect|recovery cause",
    "errdisable recovery interval",
    "hostname <>",
    "ip arp inspection validate|vlan",
    "ip default-gateway",
    "ip dhcp excluded-address",
    "ip dhcp snooping",
    "ip dhcp snooping database|information|verify|vlan",
    "ip domain lookup|name",
    "ip domain-lookup",
    "ip domain-name",
    "ip http access-class|authentication|secure-server|server",
    "ip name-server",
    "ip radius source-interface",
    "ip route",
    "ip routing",
    "ip scp server enable",
    "ip ssh authentication-retries|logging|server|source-interface|time-out|version",
    "ip tacacs source-interface",
    "ip tftp source-interface",
    "lldp holdtime|run|timer",
    "logging buffered|console|facility|host|monitor|on|origin-id|source-interface|trap",
    "login block-for|delay|on-failure|on-success|quiet-mode",
    "mac address-table aging-time|learning|notification|static",
    "monitor session",
    "ntp access-group|authenticate|authentication-key|logging|master|peer|server|source",
    "ntp trusted-key|update-calendar",
    "port-channel load-balance",
    "service config|pad|password-encryption|sequence-numbers|unsupported-transceiver",
    "service tcp-keepalives-in|tcp-keepalives-out",
    "service timestamps debug|log datetime|uptime",
    "service timestamps debug|log datetime localtime|msec|show-timezone|year",
    "snmp-server community|contact|enable|engineID|group|host|ifindex|location|trap-source",
    "snmp-server enable traps",
    "snmp-server user|view",
    "spanning-tree extend system-id",
    "spanning-tree logging|vlan",
    "spanning-tree loopguard default",
    "spanning-tree mode mst|pvst|rapid-pvst",
    "spanning-tree mst configuration",
    "spanning-tree pathcost method long|short",
    "spanning-tree portfast bpdufilter|bpduguard|default",
    "spanning-tree portfast edge bpdufilter|bpduguard|default",
    "system mtu",
    "udld aggressive|enable|message",
    "username <>",
];

static GRAMMAR: LazyLock<Keyword> = LazyLock::new(|| {
    fn add(at: &mut Keyword, phrase: &'static str) {
        let (word, rest) = phrase.split_once(' ').unwrap_or((phrase, ""));
        for one in word.split('|') {
            let one = if one == "*" || one == "_" { VALUE } else { one };
            let next = at.next.entry(one).or_default();
            if rest.is_empty() {
                next.whole = true;
            } else {
                add(next, rest);
            }
        }
    }
    let mut root = Keyword::default();
    PHRASES.iter().copied().chain(config::phrases()).for_each(|p| add(&mut root, p));
    root
});

enum Found<'a> {
    One(&'static str, &'a Keyword),
    Several(Vec<&'static str>),
    None,
}

impl Keyword {
    fn find(&self, typed: &str) -> Found<'_> {
        let typed = typed.to_ascii_lowercase();
        let full = self.next.keys().find(|k| k.eq_ignore_ascii_case(&typed));
        if let Some((k, next)) = full.and_then(|k| self.next.get_key_value(k)) {
            return Found::One(k, next);
        }
        let mut hits = self
            .next
            .iter()
            .filter(|(k, _)| **k != VALUE && k.to_ascii_lowercase().starts_with(&typed));
        match (hits.next(), hits.next()) {
            (Some((k, next)), None) => Found::One(k, next),
            (Some((a, _)), Some((b, _))) => {
                Found::Several([*a, *b].into_iter().chain(hits.map(|(k, _)| *k)).collect())
            }
            (None, _) => Found::None,
        }
    }
}

fn or(options: &[&str]) -> String {
    match options {
        [] => String::new(),
        [one] => (*one).to_string(),
        [most @ .., last] => format!("{} or {last}", most.join(", ")),
    }
}

fn unclear(typed: &str, options: &[&str]) -> String {
    let shown = &options[..options.len().min(4)];
    format!("“{typed}” could be {}. Write it out", or(shown))
}

fn split_word(text: &str) -> (&str, &str) {
    let (word, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
    (word, rest.trim_start())
}

impl Reader {
    /// Write a line out in full.
    fn spell(&self, text: &str) -> Result<Spelled, String> {
        let (first, rest) = split_word(text);
        let lower = first.to_ascii_lowercase();
        let turned = match lower.as_str() {
            "no" => Some("no"),
            w if w.len() >= 3 && "default".starts_with(w) => Some("default"),
            _ => None,
        };
        if let Some(turned) = turned
            && !rest.is_empty()
        {
            let inner = self.spell(rest)?;
            let port = strip_words(&inner.texts[0], "interface").and_then(IfName::parse);
            if let Some(name) = port.filter(|n| turned == "no" && n.kind.is_physical()) {
                return Err(format!(
                    "{} is a physical port and cannot be removed. “default interface {0}” clears it",
                    name.short()
                ));
            }
            let texts = inner.texts.iter().map(|t| format!("{turned} {t}")).collect();
            return Ok(Spelled { texts, ..inner });
        }

        // `sh` is `shutdown` on a port, but nobody means that in `sh run`.
        let shows = lower.len() > 1 && "show".starts_with(&lower) && !rest.is_empty();
        if shows || is_exec(&lower) {
            return Err(format!("“{text}” is not a configuration command"));
        }
        let (word, known) = self.first_word(first, rest)?;
        if word == "interface" {
            let names = ports(rest)
                .ok_or_else(|| format!("PRISM does not know the interface “{}”", rest.trim()))?;
            let texts = names.iter().map(|n| format!("interface {}", n.for_os(self.os))).collect();
            return Ok(Spelled { texts, known, complete: false });
        }

        let mut out = word.clone();
        let mut at = GRAMMAR.next.get(word.as_str());
        let mut rest = rest;
        const NAMES_PORT: [&str; 3] = ["source-interface", "trap-source", "ntp source"];
        let names_port = |out: &str| NAMES_PORT.iter().any(|p| out.ends_with(p));
        while let Some(node) = at {
            let (typed, tail) = split_word(rest);
            if typed.is_empty() || names_port(&out) {
                break;
            }
            let (keyword, next) = match node.find(typed) {
                Found::One(keyword, next) => (keyword, next),
                // Where a value can stand, a short word may well be one.
                Found::Several(options) if !node.whole => return Err(unclear(typed, &options)),
                _ => match node.next.get(VALUE) {
                    Some(next) => (typed, next),
                    None => break,
                },
            };
            out.push(' ');
            out.push_str(keyword);
            (at, rest) = (Some(next), tail);
        }
        if !rest.is_empty() {
            let rest = match names_port(&out) {
                true => self.with_full_name(rest),
                false => rest.to_string(),
            };
            out.push(' ');
            out.push_str(&rest);
        }
        Ok(Spelled { texts: vec![out], known, complete: at.is_some_and(|k| k.whole) })
    }

    /// `vlan 10 vrf MGMT` as the device shows it: `Vlan10 vrf MGMT`.
    fn with_full_name(&self, text: &str) -> String {
        let (first, rest) = split_word(text);
        if let Some(name) = IfName::parse(first) {
            return format!("{} {rest}", name.for_os(self.os)).trim_end().to_string();
        }
        let (second, rest) = split_word(rest);
        match IfName::parse(&format!("{first}{second}")) {
            Some(name) => format!("{} {rest}", name.for_os(self.os)).trim_end().to_string(),
            None => text.to_string(),
        }
    }

    /// The command a line begins with. A device looks in its current mode first, and in
    /// global configuration when that does not know the line. Where both have a word that
    /// starts like this one, what follows decides: `int gi1/0/1` is no `international`.
    fn first_word(&self, typed: &str, rest: &str) -> Result<(String, bool), String> {
        let lower = typed.to_ascii_lowercase();
        let mut here: Vec<&'static str> = Vec::new();
        for section in self.open.iter().rev() {
            here.extend(own_words(section.header()));
        }
        // `10 permit ip any any`
        if lower.starts_with(|c: char| c.is_ascii_digit()) || here.contains(&lower.as_str()) {
            return Ok((lower, true));
        }
        // Saving is no setting, whatever else begins with these letters.
        if lower == "wr" || lower == "write" {
            return Ok(("write".into(), true));
        }
        let starting = |words: &[&'static str]| -> Vec<&'static str> {
            let mut hits: Vec<_> =
                words.iter().copied().filter(|w| w.starts_with(&lower)).collect();
            hits.sort_unstable();
            hits.dedup();
            hits
        };
        let own = starting(&here);
        let exact = GLOBAL.contains(&lower.as_str());
        let mut hits = own.clone();
        hits.extend(starting(GLOBAL).into_iter().filter(|w| !own.contains(w) && !exact));
        let fitting: Vec<&str> = hits.iter().copied().filter(|w| fits(w, rest)).collect();
        match (&hits[..], &fitting[..]) {
            ([], _) if !exact => {}
            (_, [one]) => return Ok((one.to_string(), true)),
            _ if exact => return Ok((lower, true)),
            // `network 10.0.0.0` in the wrong place is not short for `network-policy`.
            _ if own.is_empty() && is_inner_word(&lower) => return Ok((lower, false)),
            ([one], _) => return Ok((one.to_string(), true)),
            (_, []) => return Err(unclear(typed, &hits)),
            _ => match fitting.iter().filter(|w| own.contains(w)).collect::<Vec<_>>()[..] {
                [one] => return Ok((one.to_string(), true)),
                _ => return Err(unclear(typed, &fitting)),
            },
        }
        // Nothing here begins like that. If it belongs into a section, that can be said.
        match starting(&[INTERFACE, LINE].concat())[..] {
            [one] if self.open.is_empty() && belongs_inside(one) => Ok((one.to_string(), true)),
            _ => Ok((typed.to_string(), false)),
        }
    }
}

/// A whole word that begins lines in some kind of section.
fn is_inner_word(word: &str) -> bool {
    [INTERFACE, LINE, VLAN, CLASS, FAMILY, KEY, LOG, INSTANCE, OTHER]
        .iter()
        .any(|words| words.contains(&word))
}

/// Whether PRISM knows that `rest` can follow `word`.
fn fits(word: &str, rest: &str) -> bool {
    if word == "interface" {
        return ports(rest).is_some();
    }
    let Some(node) = GRAMMAR.next.get(word) else { return false };
    match split_word(rest).0 {
        "" => node.whole,
        next => node.next.contains_key(VALUE) || !matches!(node.find(next), Found::None),
    }
}

fn is_exec(word: &str) -> bool {
    ["clear", "dir", "more", "ping", "show", "ssh", "terminal", "traceroute", "who"].contains(&word)
}

/// Every interface that `gi1/0/1`, `range gi1/0/1 - 4, te1/1/1` or `Ethernet1/1-4` names.
fn ports(text: &str) -> Option<Vec<IfName>> {
    const MOST: u16 = 512;
    let (first, rest) = split_word(text);
    let range = first.len() >= 2 && "range".starts_with(&first.to_ascii_lowercase());
    let mut out: Vec<IfName> = Vec::new();
    for part in if range { rest } else { text }.split(',') {
        let span = part
            .rsplit_once('-')
            .filter(|(a, _)| a.trim_end().ends_with(|c: char| c.is_ascii_digit()));
        let Some((from, to)) = span else {
            out.push(IfName::parse(part)?);
            continue;
        };
        let mut name = IfName::parse(from)?;
        let first = name.port_number()?;
        let last = match to.trim().parse() {
            Ok(n) => n,
            Err(_) => {
                // `gi1/0/1 - gi1/0/4`
                let mut last = IfName::parse(to)?;
                let n = last.port_number()?;
                *last.path.last_mut()? = first;
                (last == name).then_some(n)?
            }
        };
        if last < first || last - first >= MOST || name.sub.is_some() {
            return None;
        }
        for n in first..=last {
            *name.path.last_mut()? = n;
            out.push(name.clone());
        }
    }
    let mut seen = BTreeSet::new();
    out.retain(|n| seen.insert(n.to_string()));
    Some(out)
}

// ─────────────────────────────── what goes where ─────────────────────────────

/// Commands that configure the whole device although a section has commands that begin with
/// the same word.
const DEVICE_WIDE: &[&str] = &[
    "access-session attributes",
    "access-session mac-move",
    "access-session monitor",
    "authentication critical",
    "authentication logging",
    "authentication mac-move",
    "cdp advertise-v2",
    "cdp holdtime",
    "cdp run",
    "cdp timer",
    "crypto engine",
    "crypto isakmp",
    "crypto key",
    "crypto pki",
    "device-tracking binding",
    "device-tracking logging",
    "device-tracking tracking",
    "dot1x critical",
    "dot1x guest-vlan",
    "dot1x logging",
    "dot1x system-auth-control",
    "ip arp inspection filter",
    "ip arp inspection log-buffer",
    "ip arp inspection validate",
    "ip arp inspection vlan",
    "ip bootp",
    "ip cef",
    "ip classless",
    "ip default-gateway",
    "ip dhcp excluded-address",
    "ip dhcp snooping database",
    "ip dhcp snooping verify",
    "ip dhcp snooping vlan",
    "ip domain",
    "ip domain-list",
    "ip domain-lookup",
    "ip domain-name",
    "ip forward-protocol",
    "ip ftp",
    "ip host",
    "ip http",
    "ip multicast-routing",
    "ip name-server",
    "ip radius",
    "ip route",
    "ip routing",
    "ip scp",
    "ip source-route",
    "ip ssh",
    "ip tacacs",
    "ip tftp",
    "lacp system-priority",
    "lldp holdtime",
    "lldp reinit",
    "lldp run",
    "lldp timer",
    "logging buffered",
    "logging console",
    "logging facility",
    "logging host",
    "logging monitor",
    "logging on",
    "logging origin-id",
    "logging source-interface",
    "logging trap",
    "login block-for",
    "login delay",
    "login on-failure",
    "login on-success",
    "login quiet-mode",
    "mac address-table",
    "ntp access-group",
    "ntp authenticate",
    "ntp authentication-key",
    "ntp logging",
    "ntp master",
    "ntp peer",
    "ntp server",
    "ntp source",
    "ntp trusted-key",
    "ntp update-calendar",
    "port-channel load-balance",
    "privilege configure",
    "privilege exec",
    "privilege interface",
    "privilege line",
    "service config",
    "service dhcp",
    "service pad",
    "service password-encryption",
    "service sequence-numbers",
    "service tcp-keepalives-in",
    "service tcp-keepalives-out",
    "service timestamps",
    "service unsupported-transceiver",
    "spanning-tree extend",
    "spanning-tree logging",
    "spanning-tree loopguard",
    "spanning-tree mode",
    "spanning-tree mst configuration",
    "spanning-tree pathcost",
    "spanning-tree portfast bpdufilter",
    "spanning-tree portfast bpduguard",
    "spanning-tree portfast default",
    "spanning-tree portfast edge bpdufilter",
    "spanning-tree portfast edge bpduguard",
    "spanning-tree portfast edge default",
    "udld aggressive",
    "udld enable",
    "udld message",
    "vtp domain",
    "vtp mode",
    "vtp password",
    "vtp pruning",
    "vtp version",
];

/// Whether a device takes `line`, typed inside `section`, for the whole device instead.
fn is_device_wide(section: &str, line: &str) -> bool {
    let positive = strip_words(line, "no").or(strip_words(line, "default")).unwrap_or(line);
    if config::opens_section(positive) {
        // `no vlan 20`, `default interface Gi1/0/1`
        return !config::opens_inside(section, positive);
    }
    if ["configure", "do", "end"].contains(&split_word(line).0) {
        // Refused wherever they are, for a better reason than their place.
        return false;
    }
    // NX-OS keeps the routes and name servers of a VRF inside it.
    if starts_ci(section, "vrf context ") {
        return false;
    }
    let (first, rest) = split_word(positive);
    DEVICE_WIDE.iter().any(|p| strip_words(positive, p).is_some())
        || (first == "logging" && rest.starts_with(|c: char| c.is_ascii_digit()))
        || GLOBAL.contains(&first) && !own_words(section).contains(&first)
}

/// Whether `line` means nothing outside a section.
fn belongs_inside(line: &str) -> bool {
    const INSIDE: &[&str] = &[
        "access-session closed",
        "access-session control-direction",
        "access-session host-mode",
        "access-session inherit",
        "access-session interface-template",
        "access-session port-control",
        "arp timeout",
        "authentication control-direction",
        "authentication event",
        "authentication fallback",
        "authentication host-mode",
        "authentication linksec",
        "authentication open",
        "authentication order",
        "authentication periodic",
        "authentication port-control",
        "authentication priority",
        "authentication timer",
        "authentication violation",
        "cdp enable",
        "cdp tlv",
        "device-tracking attach-policy",
        "dot1x max-reauth-req",
        "dot1x max-req",
        "dot1x pae",
        "dot1x port-control",
        "dot1x reauthentication",
        "dot1x timeout",
        "ip access-group",
        "ip address",
        "ip arp inspection limit",
        "ip arp inspection trust",
        "ip dhcp snooping limit",
        "ip dhcp snooping trust",
        "ip directed-broadcast",
        "ip helper-address",
        "ip local-proxy-arp",
        "ip mtu",
        "ip policy",
        "ip proxy-arp",
        "ip redirects",
        "ip tcp adjust-mss",
        "ip unnumbered",
        "ip unreachables",
        "ip verify source",
        "ip verify unicast",
        "ip vrf forwarding",
        "ipv6 address",
        "ipv6 enable",
        "ipv6 traffic-filter",
        "lacp port-priority",
        "lacp rate",
        "lldp receive",
        "lldp transmit",
        "logging synchronous",
        "login authentication",
        "login local",
        "mab",
        "macro apply",
        "macro description",
        "mls qos trust",
        "ntp broadcast",
        "ntp disable",
        "ntp multicast",
        "power inline auto",
        "power inline never",
        "power inline static",
        "privilege level",
        "service instance",
        "snmp trap",
        "spanning-tree bpdufilter",
        "spanning-tree bpduguard",
        "spanning-tree cost",
        "spanning-tree guard",
        "spanning-tree link-type",
        "spanning-tree port type",
        "spanning-tree port-priority",
        "udld port",
        "vrf forwarding",
        "vrf member",
    ];
    let positive = strip_words(line, "no").or(strip_words(line, "default")).unwrap_or(line);
    let first = split_word(positive).0;
    ["login", "spanning-tree portfast"].contains(&positive)
        || INSIDE.iter().any(|p| strip_words(positive, p).is_some())
        || is_inner_word(first) && !GLOBAL.contains(&first)
        || first.starts_with(|c: char| c.is_ascii_digit())
}

/// What can begin a line in this kind of section.
fn own_words(section: &str) -> &'static [&'static str] {
    let (first, rest) = split_word(section);
    match first.to_ascii_lowercase().as_str() {
        "interface" | "template" => INTERFACE,
        "line" => LINE,
        "vlan" if rest.starts_with(|c: char| c.is_ascii_digit()) => VLAN,
        "vlan" if starts_ci(rest, "configuration") => INTERFACE,
        "class" => CLASS,
        "address-family" => FAMILY,
        "key" if !starts_ci(rest, "chain") => KEY,
        "log" => LOG,
        "service" => INSTANCE,
        // `event …` and `10 class …` only have numbered lines.
        "event" => &[],
        n if n.starts_with(|c: char| c.is_ascii_digit()) => &[],
        _ => OTHER,
    }
}

/// Whether a line in this kind of section can begin with `first`.
fn takes(section: &str, first: &str) -> bool {
    let words = own_words(section);
    // `10 permit any`, `10 class always`
    let numbers = words.is_empty() || words.contains(&"permit");
    words.contains(&first) || numbers && first.starts_with(|c: char| c.is_ascii_digit())
}

#[rustfmt::skip]
const INTERFACE: &[&str] = &[
    "access-expression", "access-session", "arp", "authentication", "auto", "autodetect", "backup",
    "bandwidth", "beacon", "bfd", "bridge-group", "carrier-delay", "cdp", "channel-group",
    "channel-protocol", "clns", "crypto", "cts", "dampening", "datalink", "delay", "description",
    "device-tracking", "dot1q", "dot1x", "down-when-looped", "duplex", "encapsulation", "energywise",
    "ethernet", "fabric", "fec", "flowcontrol", "glbp", "hardware", "hold-queue",
    "host-reachability", "hsrp", "ingress-replication", "inherit", "ip", "ipv6", "isis", "keepalive",
    "l2protocol", "l2protocol-tunnel", "lacp", "link", "lldp", "load-interval", "location", "logging",
    "loopback", "mab", "mac", "macro", "macsec", "max-reserved-bandwidth", "mcast-group", "mdix",
    "media-type", "medium", "member", "mka", "mls", "mpls", "mtu", "mvr", "mvrp", "nat",
    "negotiation", "network-policy", "nmsp", "ntp", "ospfv3", "pagp", "peer", "platform",
    "port-channel", "port-type", "power", "priority-flow-control", "priority-queue", "ptp",
    "queue-set", "rate-limit", "rep", "rmon", "routing", "service", "service-policy", "shutdown",
    "small-frame", "snmp", "source", "source-interface", "spanning-tree", "speed", "srr-queue",
    "standby", "storm-control", "subscriber", "switchport", "trust", "tunnel", "tx-ring-limit",
    "udld", "vn-segment", "vpc", "vrf", "vrrp", "vtp", "wrr-queue", "xconnect", "zone-member",
];

#[rustfmt::skip]
const LINE: &[&str] = &[
    "absolute-timeout", "access-class", "accounting", "activation-character", "authorization",
    "autobaud", "autocommand", "autohangup", "autoselect", "callback", "databits",
    "disconnect-character", "editing", "escape-character", "exec", "exec-banner",
    "exec-character-bits", "exec-timeout", "flowcontrol", "full-help", "history", "hold-character",
    "international", "ip", "ipv6", "length", "location", "lockable", "logging", "login",
    "logout-warning", "modem", "motd-banner", "notify", "padding", "parity", "password", "privilege",
    "refuse-message", "rotary", "rxspeed", "script", "session-disconnect-warning", "session-limit",
    "session-timeout", "speed", "start-character", "stop-character", "stopbits", "telnet",
    "terminal-type", "timeout", "transport", "txspeed", "vacant-message", "width",
];

#[rustfmt::skip]
const VLAN: &[&str] = &[
    "are", "bridge", "ip", "media", "mode", "mtu", "name", "parent", "private-vlan", "remote-span",
    "ring", "said", "shutdown", "state", "ste", "stp", "vn-segment",
];

#[rustfmt::skip]
const CLASS: &[&str] = &[
    "admit", "bandwidth", "compression", "conform-action", "dbl", "drop", "estimate",
    "exceed-action", "fair-queue", "netflow-sampler", "police", "priority", "queue-buffers",
    "queue-limit", "random-detect", "service-policy", "set", "shape", "trust", "violate-action",
];

#[rustfmt::skip]
const FAMILY: &[&str] = &[
    "af-interface", "aggregate-address", "auto-summary", "bgp", "default-information",
    "default-metric", "distance", "distribute-list", "eigrp", "export", "import", "inter-as",
    "label", "maximum-paths", "maximum-prefix", "mdt", "metric", "neighbor", "network", "nexthop",
    "nsf", "redistribute", "route-target", "shutdown", "synchronization", "table-map", "timers",
    "topology", "variance",
];

#[rustfmt::skip]
const KEY: &[&str] = &[
    "accept-lifetime", "cryptographic-algorithm", "key-string", "recv-id", "send-id",
    "send-lifetime",
];

const LOG: &[&str] = &["hidekeys", "logging", "notify", "persistent", "record"];

#[rustfmt::skip]
const INSTANCE: &[&str] = &[
    "bridge-domain", "description", "encapsulation", "ethernet", "l2protocol", "mac", "rewrite",
    "service-policy", "shutdown", "snmp",
];

/// Sections PRISM knows less about.
#[rustfmt::skip]
const OTHER: &[&str] = &[
    "absolute", "absolute-timer", "accept-lifetime", "access-group", "accounting", "action",
    "activate", "active", "address", "address-family", "aggregate-address", "allowed-address",
    "area", "arp", "attribute", "authentication", "authorization", "auto-cost", "auto-recovery",
    "auto-summary", "bandwidth", "bfd", "bgp", "bootfile", "cache", "capability", "class", "client",
    "client-identifier", "client-name", "collect", "conform-action", "contact-email-addr",
    "control", "crl", "data-glean", "deadtime", "default-information", "default-metric",
    "default-router", "delay", "deny", "description", "destination", "device-id", "device-role",
    "discard-route", "distance", "distribute-list", "dns-server", "domain", "domain-name", "dscp",
    "eigrp", "encryption", "enrollment", "event", "exceed-action", "export", "export-protocol",
    "exporter", "fair-queue", "fqdn", "frequency", "graceful-restart", "group", "group-object",
    "hardware-address", "hash", "hidekeys", "history", "hop-limit", "host", "icmp-echo", "identity",
    "import", "inactivity-timer", "instance", "integrity", "interface-template", "ip", "ip-address",
    "ipv6", "key", "key-string", "keyring", "lease", "lifetime", "limit", "linksec", "log",
    "log-adjacency-changes", "logging", "mac", "mail-server", "main-cpu", "managed-config-flag",
    "match", "max-metric", "maximum", "maximum-paths", "maximum-prefix", "method", "mode", "mpls",
    "name", "neighbor", "netbios-name-server", "netbios-node-type", "network", "next-server",
    "notify", "nsf", "object", "option", "passive-interface", "path", "peer-gateway",
    "peer-keepalive", "peer-switch", "periodic", "permit", "police", "policy", "port",
    "pre-shared-key", "prf", "primary", "priority", "profile", "proposal", "protocol",
    "queue-buffers", "queue-limit", "random-detect", "range", "rate-limit", "rd", "record",
    "redirect", "redistribute", "remark", "retransmit", "revision", "revocation-check", "role",
    "route-target", "router-id", "router-preference", "rsakeypair", "security-level",
    "send-lifetime", "sender", "serial-number", "server", "server-key", "server-private",
    "service-policy", "service-template", "set", "sgt", "shape", "shutdown", "size", "source",
    "statistics", "subject-alt-name", "subject-name", "summary-address", "synchronization",
    "system-mac", "system-priority", "tag", "template", "threshold", "time-period", "timeout",
    "timers", "tos", "track", "tracking", "transport", "trust", "trusted", "trusted-port", "ttl",
    "tunnel", "type", "udp-echo", "udp-jitter", "usage", "user", "variance", "version",
    "violate-action", "vlan", "voice", "vrf", "write-memory",
];

#[rustfmt::skip]
const GLOBAL: &[&str] = &[
    "aaa", "access-list", "access-session", "alias", "archive", "arp", "authentication",
    "autonomic", "banner", "bfd", "bfd-template", "boot", "bridge", "bridge-domain", "buffers",
    "call-home", "cdp", "class-map", "cli", "clock", "coap", "config-register", "configure",
    "control-plane", "copp", "crypto", "cts", "cwmp", "default", "define", "device-classifier",
    "device-sensor", "device-tracking", "diagnostic", "do", "dot1x", "eap", "enable", "end",
    "energywise", "epm", "errdisable", "ethernet", "event", "exception", "fabric", "facility-alarm",
    "feature", "feature-set", "file", "fips", "flow", "hardware", "hostname", "hw-module",
    "identity", "install", "interface", "iox", "ip", "ipv6", "key", "kron", "l2", "l2vpn", "lacp",
    "ldap", "license", "line", "lldp", "location", "logging", "login", "mab", "mac",
    "mac-address-table", "macro", "memory", "metadata", "mka", "mls", "monitor", "mpls", "mvrp",
    "netconf", "netconf-yang", "network-policy", "nmsp", "ntp", "nv", "object-group",
    "parameter-map", "parser", "password", "performance", "platform", "pnp", "policy-map",
    "port-channel", "power", "privilege", "process", "profile", "ptp", "qos", "radius",
    "radius-server", "redundancy", "resource", "restconf", "rmon", "route-map", "router",
    "sampler", "scheduler", "sdm", "security", "service", "service-template", "setup", "snmp",
    "snmp-server", "spanning-tree", "stack-mac", "stack-power", "stackwise-virtual", "standby",
    "subscriber", "switch", "switchname", "system", "table-map", "tacacs", "tacacs-server",
    "telemetry", "template", "tftp-server", "time-range", "track", "transceiver", "udld",
    "username", "version", "vlan", "vmps", "vpc", "vrf", "vrrp", "vstack", "vtp", "wireless",
    "wsma", "xconnect", "zone", "zone-pair",
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use proptest::prelude::*;

    fn lines(text: &str) -> Vec<&str> {
        text.lines().collect()
    }

    fn typed(text: &str) -> Script {
        read(&lines(text), OsFamily::IosXe)
    }

    /// The commands, after making sure that nothing was wrong with the text.
    fn commands(text: &str) -> Vec<String> {
        let script = typed(text);
        assert_eq!(script.problems, [""; 0], "{text}");
        script.commands
    }

    fn problem(text: &str) -> String {
        let script = typed(text);
        assert_eq!(script.problems.len(), 1, "{text}\n{:?}", script.problems);
        script.problems.into_iter().next().unwrap_or_default()
    }

    #[test]
    fn a_line_ends_the_section_it_is_left_of() {
        let expected = ["line vty 0 15", " transport input none", "exit", "ntp server 10.0.0.50"];
        assert_eq!(
            commands("line vty 0 15\n transport input none\nntp server 10.0.0.50"),
            expected
        );
        // The way people type has no indentation. A device still takes NTP for itself.
        assert_eq!(commands("line vty 0 15\ntransport input none\nntp server 10.0.0.50"), expected);
        assert_eq!(
            commands("  line vty 0 15\n    transport input none\n  ntp server 10.0.0.50"),
            expected
        );
    }

    #[test]
    fn short_forms_are_written_out() {
        for (short, full) in [
            ("int gi1/0/1\nshut", vec!["interface GigabitEthernet1/0/1", " shutdown", "exit"]),
            (
                "int te 1/1/1\ndesc To  core\nsw tr all vl add 30\nno sh",
                vec![
                    "interface TenGigabitEthernet1/1/1",
                    " description To  core",
                    " switchport trunk allowed vlan add 30",
                    " no shutdown",
                    "exit",
                ],
            ),
            (
                "INT GI1/0/1\n SW MO ACC\n sw acc vl 20\n spann portf\n chan 1 mode act",
                vec![
                    "interface GigabitEthernet1/0/1",
                    " switchport mode access",
                    " switchport access vlan 20",
                    " spanning-tree portfast",
                    " channel-group 1 mode active",
                    "exit",
                ],
            ),
            (
                "li vty 0 4\ntr in ssh\nexec-t 10 0",
                vec!["line vty 0 4", " transport input ssh", " exec-timeout 10 0", "exit"],
            ),
            ("host SW1", vec!["hostname SW1"]),
            ("logg ho 10.0.0.1", vec!["logging host 10.0.0.1"]),
            ("logging source vlan 10", vec!["logging source-interface Vlan10"]),
            ("def int gi1/0/1", vec!["default interface GigabitEthernet1/0/1"]),
        ] {
            assert_eq!(commands(short), full, "{short}");
        }
        // Another section has a word that begins the same way. What follows tells them apart.
        assert_eq!(
            commands(
                "line vty 0 4\nlogin local\nint gi1/0/1\nswitch mode acc\nli con 0\nlogin local"
            ),
            [
                "line vty 0 4",
                " login local",
                "exit",
                "interface GigabitEthernet1/0/1",
                " switchport mode access",
                "exit",
                "line con 0",
                " login local",
                "exit",
            ]
        );
        assert_eq!(
            commands("ip access-list standard A\n permit any\nint gi1/0/1\nswitch 1 priority 15"),
            [
                "ip access-list standard A",
                " permit any",
                "exit",
                "interface GigabitEthernet1/0/1",
                "exit",
                "switch 1 priority 15",
            ]
        );
        // Free text is left alone, whatever it looks like.
        assert_eq!(
            commands("vlan 30\n name shut\nusername sh secret Sw"),
            ["vlan 30", " name shut", "exit", "username sh secret Sw"]
        );
    }

    #[test]
    fn what_could_mean_two_things_is_asked_about() {
        assert_eq!(
            problem("int gi1/0/1\nsp 100"),
            "“sp” could be spanning-tree or speed. Write it out"
        );
        assert!(problem("ip d 10.0.0.1").contains("default-gateway"));
        assert_eq!(problem("sh run"), "“sh run” is not a configuration command");
        assert_eq!(problem("show version"), "“show version” is not a configuration command");
        assert_eq!(problem("int fou1/0/99x"), "PRISM does not know the interface “fou1/0/99x”");
    }

    #[test]
    fn every_port_of_a_range_gets_its_own_section() {
        let expected: Vec<String> = [1, 2, 3, 10]
            .iter()
            .flat_map(|n| {
                [format!("interface GigabitEthernet1/0/{n}"), " shutdown".into(), "exit".into()]
            })
            .collect();
        for text in [
            "interface range GigabitEthernet1/0/1 - 3, GigabitEthernet1/0/10\n shutdown",
            "int ra gi1/0/1-3,gi1/0/10\nshut",
            "interface range gi1/0/1 - gi1/0/3 , gi1/0/2, gi 1/0/10\n shutdown",
        ] {
            assert_eq!(commands(text), expected, "{text}");
        }
        let nexus = read(&["interface e1/1-2", "  shutdown"], OsFamily::NxOs);
        assert_eq!(nexus.commands.len(), 6);
        assert_eq!(nexus.commands[3], "interface Ethernet1/2");
        assert_eq!(commands("interface Port-channel1")[0], "interface Port-channel1");
        assert_eq!(
            commands("default interface range gi1/0/1 - 2"),
            ["default interface GigabitEthernet1/0/1", "default interface GigabitEthernet1/0/2"]
        );
        for bad in ["interface range gi1/0/4 - 1", "interface range gi1/0/1 - 9999"] {
            assert!(problem(bad).contains("does not know"), "{bad}");
        }
    }

    #[test]
    fn a_line_in_the_wrong_place_is_not_moved_silently() {
        assert_eq!(
            problem("interface Gi1/0/1\n description A\n ntp server 10.0.0.1"),
            "“ntp server 10.0.0.1” is for the whole device. Move it out of “interface GigabitEthernet1/0/1”"
        );
        assert!(
            problem("interface Gi1/0/1\n description A\nshutdown")
                .starts_with("“shutdown” only works inside a section")
        );
        assert_eq!(
            problem("network 10.0.0.0"),
            "“network 10.0.0.0” only works inside a section. Put it there, indented by one space"
        );
        assert!(problem("no interface Gi1/0/1").contains("“default interface Gi1/0/1” clears it"));
        assert_eq!(commands("no interface Vlan30"), ["no interface Vlan30"]);
        // Nothing after an unfinished banner is a command.
        assert!(
            problem("banner motd ^\nshutdown\nint x\n^").starts_with("A banner needs its whole")
        );
        assert_eq!(commands("bann login ~Go away~"), ["banner login ~Go away~"]);
        // A refused line still shows how its section is laid out.
        let script = typed("int gi1/0/1\n sp 100\nfrobnicate all");
        assert_eq!(
            script.commands,
            ["interface GigabitEthernet1/0/1", "exit", "frobnicate all"],
            "{:?}",
            script.problems
        );
    }

    #[test]
    fn what_a_paste_brings_along_is_dropped() {
        assert_eq!(
            commands(
                "SW1#conf t\nSW1(config)#int gi1/0/1\nSW1(config-if)#shut\nSW1(config-if)#exit\nSW1(config)#exit"
            ),
            ["interface GigabitEthernet1/0/1", " shutdown", "exit"]
        );
        assert_eq!(
            commands("en\nconf t\n!\nvlan 30\nname NEW\n!\nip ssh version 2\n!\nend\n"),
            ["vlan 30", " name NEW", "exit", "ip ssh version 2"]
        );
        assert_eq!(commands("vlan 30\n!\nexit\nend\nwr mem\n"), ["vlan 30", "exit"]);
        assert_eq!(commands("vlan 30\nend\ncopy run start"), ["vlan 30", "exit"]);
        // In the middle they are not harmless, so they stay and are refused later.
        assert_eq!(commands("vlan 30\n end\n wr\nvlan 40")[1..3], [" end", " write"]);
        assert!(commands("wr er\nvlan 30").contains(&"write er".to_string()));
        assert!(commands("").is_empty());
        assert!(commands("conf t\nend").is_empty());
    }

    #[test]
    fn sections_within_sections_keep_their_place() {
        let bgp = [
            "router bgp 65000",
            " neighbor 10.0.0.1 remote-as 65001",
            " address-family ipv4",
            "  network 10.0.0.0",
            "  exit",
            " neighbor 10.0.0.2 remote-as 65002",
            "exit",
            "ip routing",
        ];
        assert_eq!(
            commands(
                "router bgp 65000\n neighbor 10.0.0.1 remote-as 65001\n !\n address-family ipv4\n  network 10.0.0.0\n exit-address-family\n neighbor 10.0.0.2 remote-as 65002\n!\nip routing"
            ),
            bgp
        );
        assert_eq!(commands(&bgp.join("\n")), bgp, "what PRISM writes reads the same");
        assert_eq!(
            commands("policy-map QOS\nclass VOICE\npriority level 1\nclass DATA\nbandwidth 10"),
            [
                "policy-map QOS",
                " class VOICE",
                "  priority level 1",
                "  exit",
                " class DATA",
                "  bandwidth 10",
                "  exit",
                "exit",
            ]
        );
    }

    #[test]
    fn layout_that_a_device_would_read_differently_is_asked_about() {
        assert_eq!(
            problem("policy-map P\n class C\n bandwidth 10"),
            "“bandwidth 10” could be part of “class C” or come after it. Indent it by one more space, or put “exit” before it"
        );
        for clear in [
            "policy-map P\n class C\n  bandwidth 10",
            "policy-map P\n class C\n class D\n  bandwidth 10",
            "vrf definition A\n address-family ipv4\n exit-address-family\n address-family ipv6",
            "archive\n log config\n exit\n path flash:x",
            "archive\n log config\n path flash:x",
        ] {
            commands(clear);
        }
        // Without indentation, a line goes to the innermost section that takes it.
        assert_eq!(
            commands("policy-map P\nclass C\ndescription Z\nclass D\nbandw 10"),
            [
                "policy-map P",
                " class C",
                "  exit",
                " description Z",
                " class D",
                "  bandwidth 10",
                "  exit",
                "exit"
            ]
        );
        assert_eq!(
            problem("policy-map P\n class C\n  description Z"),
            "“description Z” is part of “policy-map P”. Move it out of “class C”"
        );
    }

    #[test]
    fn a_section_prism_does_not_know_is_told_by_its_layout() {
        let script = typed("frobnicate all\n mode fast\n  level 3\n mode slow\nhostname SW1");
        assert_eq!(
            script.commands,
            [
                "frobnicate all",
                " mode fast",
                "  level 3",
                "  exit",
                " mode slow",
                "exit",
                "hostname SW1"
            ]
        );
        assert_eq!(script.unknown.iter().collect::<Vec<_>>(), ["frobnicate all", "level 3"]);
        // A setting cannot hold others, however the text is indented.
        assert_eq!(
            commands("interface Gi1/0/1\n description A\n   shutdown"),
            ["interface GigabitEthernet1/0/1", " description A", " shutdown", "exit"]
        );
    }

    #[test]
    fn port_commands_stay_on_the_port() {
        let script = read_for_port(&["desc Printer", "  shut", "exit"], OsFamily::IosXe);
        assert_eq!(script.commands, [" description Printer", " shutdown"]);
        assert!(script.problems.is_empty());
        for (text, part) in [
            ("ntp server 10.0.0.1", "whole device"),
            ("int gi1/0/2", "must not name one"),
            ("vlan 30", "opens a section"),
            ("no vlan 30", "whole device"),
            ("sp 100", "Write it out"),
        ] {
            let script = read_for_port(&[text], OsFamily::IosXe);
            assert_eq!(script.problems.len(), 1, "{text}");
            assert!(script.problems[0].contains(part), "{text}: {:?}", script.problems);
        }
    }

    #[test]
    fn lists_are_in_order_and_words_are_lower_case() {
        for words in
            [INTERFACE, LINE, VLAN, CLASS, FAMILY, KEY, LOG, INSTANCE, OTHER, GLOBAL, DEVICE_WIDE]
        {
            assert!(words.is_sorted(), "{:?}", words.windows(2).find(|w| w[0] > w[1]));
            assert!(words.iter().all(|w| *w == w.to_ascii_lowercase()));
        }
    }

    // ── properties ──

    /// Configuration as a device displays it.
    const SHOWN: &str = "\
version 17.9
service timestamps log datetime msec
hostname HQ-ASW01
!
aaa new-model
aaa group server tacacs+ ISE
 server name ISE1
!
aaa authentication login default group ISE local
aaa server radius dynamic-author
 client 10.0.0.5 server-key 7 0822455D0A16
!
ip domain name example.net
ip dhcp snooping vlan 10,20
ip dhcp snooping
!
policy-map type control subscriber DOT1X
 event session-started match-all
  10 class always do-until-failure
   10 authenticate using dot1x priority 10
 event agent-found match-all
  10 class always do-until-failure
   10 terminate mab
!
vlan 20
 name USERS
!
vlan 30,40
!
template CLOSED
 dot1x pae authenticator
 mab
 access-session port-control auto
!
interface Port-channel1
 switchport mode trunk
!
interface GigabitEthernet0/0
 vrf forwarding Mgmt-vrf
 no ip address
 shutdown
!
interface GigabitEthernet1/0/1
 description Desk 4  (north)
 switchport access vlan 20
 switchport voice vlan 30
 ip dhcp snooping limit rate 100
 logging event link-status
 spanning-tree portfast
 ip verify source
!
interface TenGigabitEthernet1/1/1
 switchport mode trunk
 channel-group 1 mode active
!
interface Vlan10
 ip address 10.10.0.11 255.255.255.0
!
ip default-gateway 10.10.0.1
ip ssh version 2
logging source-interface Vlan10
logging host 10.0.0.9
!
ip access-list standard MGMT
 10 permit 10.0.0.0 0.255.255.255
 20 deny any log
!
router bgp 65000
 neighbor 10.0.0.1 remote-as 65001
 !
 address-family ipv4
  network 10.0.0.0
 exit-address-family
!
snmp-server community public RO MGMT
ntp source Vlan10
ntp server 10.0.0.50 prefer
!
line con 0
 stopbits 1
line vty 0 4
 access-class MGMT in
 login authentication default
 transport input ssh
line vty 5 15
 transport input none
!
end
";

    #[test]
    fn a_displayed_configuration_reads_as_what_it_is() {
        let shown = Config::parse(SHOWN, OsFamily::IosXe);
        let script = typed(SHOWN);
        assert!(script.problems.is_empty(), "{:?}", script.problems);
        assert!(script.unknown.is_empty(), "{:?}", script.unknown);
        let read = Config::default().apply(&script.commands);
        let diff = shown.normalized().diff(&read.normalized());
        assert!(diff.is_empty(), "{diff:#?}");
        // Without any indentation it still means the same: that is how a device reads it.
        let flat: Vec<&str> = SHOWN.lines().map(str::trim).filter(|l| *l != "!").collect();
        let script = read_flat(&flat);
        let read = Config::default().apply(&script.commands);
        let diff = shown.normalized().diff(&read.normalized());
        assert!(diff.is_empty(), "{diff:#?}");
    }

    fn read_flat(lines: &[&str]) -> Script {
        let script = read(lines, OsFamily::IosXe);
        assert!(script.problems.is_empty(), "{:?}", script.problems);
        script
    }

    fn any_line() -> impl Strategy<Value = String> {
        let word = prop_oneof![
            4 => prop::sample::select(vec![
                "interface Gi1/0/1", "int ra gi1/0/1 - 3", "line vty 0 15", "vlan 20", "vlan 30,40",
                "router bgp 1", "address-family ipv4", "shutdown", "description a b", "exit", "end",
                "ntp server 10.0.0.1", "no ip http server", "transport input ssh", "!", "name X",
                "network 10.0.0.0", "policy-map P", "class C", "frob", "sp", "banner motd #a#",
                "no vlan 20", "default interface Gi1/0/2", "archive", "log config",
            ]).prop_map(str::to_string),
            1 => "[ -~]{0,20}",
        ];
        (0usize..4, word).prop_map(|(n, w)| format!("{}{w}", " ".repeat(n)))
    }

    proptest! {
        #[test]
        fn what_prism_writes_reads_the_same(text in prop::collection::vec(any_line(), 0..14)) {
            let once = read(&text, OsFamily::IosXe);
            // `end` in the middle is refused elsewhere, and gone when it comes last.
            prop_assume!(!once.commands.iter().any(|c| c.trim() == "end"));
            let twice = read(&once.commands, OsFamily::IosXe);
            prop_assert_eq!(&twice.commands, &once.commands, "{:#?}", text);
            prop_assert!(twice.problems.is_empty(), "{:?}", twice.problems);
        }

        #[test]
        fn every_section_is_left_again(text in prop::collection::vec(any_line(), 0..14)) {
            let commands = read(&text, OsFamily::IosXe).commands;
            let indent = |c: &String| c.len() - c.trim_start().len();
            let mut open: Vec<&str> = Vec::new();
            for (i, c) in commands.iter().enumerate() {
                let line = c.trim();
                if line == "exit" {
                    let expected = if open.len() == 1 { 0 } else { open.len() };
                    prop_assert!(!open.is_empty() && indent(c) == expected, "{commands:#?}");
                    open.pop();
                    continue;
                }
                prop_assert_eq!(indent(c), open.len(), "{:#?}", commands);
                let opens = match open.last() {
                    Some(parent) => config::opens_inside(parent, line),
                    None => config::opens_section(line),
                };
                let next = commands.get(i + 1).filter(|n| n.trim() != "exit");
                if opens || next.is_some_and(|n| indent(n) > indent(c)) {
                    open.push(line);
                }
            }
            prop_assert!(open.is_empty(), "{commands:#?}");
        }
    }
}
