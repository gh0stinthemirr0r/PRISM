//! One simulated switch: configuration, link state and a command line.

use prism_core::config::{self, Config};
use prism_core::ifname::{IfKind, IfName};
use prism_core::model::{OsFamily, PortStatus, Probe};
use prism_core::snapshot::{Capture, ProbeOutput};
use prism_core::time::Moment;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::atomic::AtomicUsize;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use crate::estate::{Endpoint, Fault, Link, Spec, bundle_of};
use crate::grammar::Place;
use crate::{grammar, show};

const INVALID: &str = "                 ^\n% Invalid input detected at '^' marker.\n";
const LOG_LINES: usize = 200;

pub struct State {
    pub running: Config,
    pub startup: Config,
    /// When the running configuration last changed, the way the device writes it.
    pub(crate) changed: String,
    log: VecDeque<String>,
    /// Ports whose err-disable was cleared by bouncing them.
    cleared: BTreeSet<IfName>,
    /// Ports that a command err-disabled while the lab was running.
    tripped: BTreeSet<IfName>,
    /// When a port was shut while the lab was running.
    downed: BTreeMap<IfName, Instant>,
}

pub struct Device {
    pub spec: Spec,
    state: Mutex<State>,
    started: Instant,
    /// Logins refused so far. A directory would count them, too.
    pub rejected: AtomicUsize,
}

#[derive(Default)]
pub struct Counters {
    pub in_packets: u64,
    pub out_packets: u64,
    pub in_bps: u64,
    pub out_bps: u64,
    pub bad: u64,
    pub drops: u64,
}

/// Where a command-line session is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    User,
    Exec,
    /// Section headers entered so far. Empty means global configuration.
    Config(Vec<String>),
}

#[derive(Debug, Clone)]
pub struct Session {
    pub mode: Mode,
    /// Lines per page; 0 turns paging off.
    pub page: usize,
    /// The question that the next command asks has been answered with yes.
    pub sure: bool,
}

/// How a device wants a question answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    /// `[confirm]`: Enter or `y` goes on, any other key does not.
    Key,
    /// `[yes/no]:` wants the word.
    Word,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Reply {
    pub text: String,
    pub close: bool,
    /// The next line typed is the enable password.
    pub password: bool,
    /// The text is a question, and nothing happens before it is answered.
    pub ask: Option<Ask>,
}

impl Reply {
    fn text(text: impl Into<String>) -> Self {
        Self { text: text.into(), ..Self::default() }
    }
}

/// The time of day, as every simulated device has it.
pub(crate) fn clock() -> String {
    Moment::now().utc("%H:%M:%S UTC %a %b %-d %Y")
}

impl Device {
    pub fn new(spec: Spec) -> Self {
        let running = Config::parse(&spec.config, spec.os);
        let state = State {
            startup: running.clone(),
            running,
            changed: clock(),
            log: VecDeque::new(),
            cleared: BTreeSet::new(),
            tripped: BTreeSet::new(),
            downed: BTreeMap::new(),
        };
        Self {
            spec,
            state: Mutex::new(state),
            started: Instant::now(),
            rejected: AtomicUsize::new(0),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A copy of the running configuration, for tests and the controller.
    pub fn running(&self) -> Config {
        self.state().running.clone()
    }

    pub fn startup(&self) -> Config {
        self.state().startup.clone()
    }

    /// Change the device behind PRISM's back, to exercise drift detection.
    pub fn tamper(&self, commands: &[&str]) {
        let mut st = self.state();
        st.running = st.running.apply(commands);
        st.changed = clock();
    }

    pub fn uptime(&self) -> u64 {
        self.spec.uptime + self.started.elapsed().as_secs()
    }

    pub(crate) fn link(&self, name: &IfName) -> Option<&Link> {
        self.spec.links.iter().find(|l| l.name == *name)
    }

    pub(crate) fn port_mac(&self, name: &IfName) -> String {
        let n = name
            .path
            .iter()
            .fold(name.kind as u32, |a, p| a.wrapping_mul(131).wrapping_add(u32::from(*p)));
        let h = self
            .spec
            .hostname
            .bytes()
            .fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(u32::from(b)));
        format!("00de.{:04x}.{:04x}", h & 0xffff, n & 0xffff)
    }

    pub fn port_status(&self, name: &IfName) -> PortStatus {
        self.status(&self.state(), name)
    }

    pub(crate) fn status(&self, st: &State, name: &IfName) -> PortStatus {
        let node = st.running.interface(name);
        if node.is_some_and(|n| n.has("shutdown")) {
            return PortStatus::AdminDown;
        }
        if name.kind == IfKind::PortChannel {
            let up = self.spec.links.iter().any(|l| {
                bundle_of(&self.spec.hostname, &l.name) == name.port_number()
                    && self.status(st, &l.name) == PortStatus::Connected
            });
            return if up { PortStatus::Connected } else { PortStatus::NotConnected };
        }
        if !name.kind.is_physical() {
            return PortStatus::Connected;
        }
        if st.tripped.contains(name) {
            return PortStatus::ErrDisabled;
        }
        match self.link(name) {
            Some(l) if l.err_disabled.is_some() && !st.cleared.contains(name) => {
                PortStatus::ErrDisabled
            }
            Some(l) if l.endpoint.is_some() => PortStatus::Connected,
            _ => PortStatus::NotConnected,
        }
    }

    /// Why a port is err-disabled, in the switch's own word for it.
    pub(crate) fn err_reason(&self, st: &State, name: &IfName) -> &'static str {
        if st.tripped.contains(name) {
            return "udld";
        }
        self.link(name).and_then(|l| l.err_disabled).unwrap_or("unknown")
    }

    /// Seconds since the port last had a link; `None` if not since the last reload.
    pub(crate) fn quiet(&self, st: &State, link: &Link, status: PortStatus) -> Option<u64> {
        if status == PortStatus::Connected {
            return Some(self.uptime() / 3);
        }
        if let Some(at) = st.downed.get(&link.name) {
            return Some(at.elapsed().as_secs());
        }
        link.quiet.map(|q| q + self.started.elapsed().as_secs())
    }

    /// `(last input, last output)` as `show interfaces` prints them. Switches count
    /// only their own control traffic, so input is usually "never" on a desk port.
    pub(crate) fn ages(
        &self,
        st: &State,
        link: Option<&Link>,
        status: PortStatus,
    ) -> (String, String) {
        let never = || "never".to_string();
        let Some(link) = link else { return (never(), never()) };
        if status == PortStatus::Connected {
            let chatty =
                matches!(link.endpoint, Some(Endpoint::Network { .. } | Endpoint::Phone { .. }));
            return (if chatty { "00:00:12".into() } else { never() }, "00:00:01".into());
        }
        match self.quiet(st, link, status) {
            Some(q) => (never(), show::age(q)),
            None => (never(), never()),
        }
    }

    pub(crate) fn counters(&self, link: Option<&Link>, status: PortStatus) -> Counters {
        let Some(link) = link else { return Counters::default() };
        if status != PortStatus::Connected {
            // Counters survive a link going down.
            let packets = if link.quiet.is_some() { 48_211 } else { 0 };
            return Counters {
                in_packets: packets,
                out_packets: packets * 3,
                ..Counters::default()
            };
        }
        let secs = self.uptime().min(60 * 86_400);
        let (input, output) = link.load;
        let in_packets = (input / 8 / 612).max(1) * secs / 4;
        let out_packets = (output / 8 / 730).max(1) * secs / 4;
        // Rates breathe a little, so repeated collections do not look frozen.
        let wobble = 90
            + (self.started.elapsed().as_secs() / 7
                + u64::from(link.name.port_number().unwrap_or(0)))
                % 21;
        Counters {
            in_packets,
            out_packets,
            in_bps: input / 100 * wobble,
            out_bps: output / 100 * wobble,
            bad: in_packets / 1_000_000 * u64::from(link.bad_ppm)
                + in_packets % 1_000_000 * u64::from(link.bad_ppm) / 1_000_000,
            drops: if link.half_duplex { out_packets / 400 } else { 0 },
        }
    }

    // ─────────────────────────────── command line ───────────────────────────

    pub fn login(&self) -> Session {
        let mode = if self.spec.fault == Fault::NeedsEnable { Mode::User } else { Mode::Exec };
        Session { mode, page: 24, sure: false }
    }

    /// How many people can be signed in with SSH at once.
    pub fn vty_lines(&self) -> usize {
        const USUAL: usize = 16;
        let st = self.state();
        let mut numbered = st
            .running
            .sections("line vty")
            .filter_map(|n| {
                let mut words = n.text.split(' ').skip(2).map(str::parse::<usize>);
                let first = words.next()?.ok()?;
                let last = words.next().map_or(Some(first), Result::ok)?;
                let open = n
                    .value("transport input")
                    .is_none_or(|v| v.split(' ').any(|w| w == "ssh" || w == "all"));
                Some(if open { last + 1 - first } else { 0 })
            })
            .peekable();
        if numbered.peek().is_none() { USUAL } else { numbered.sum() }
    }

    pub fn prompt(&self, s: &Session) -> String {
        let st = self.state();
        let host = st.running.hostname().unwrap_or("Switch").to_string();
        match &s.mode {
            Mode::User => format!("{host}>"),
            Mode::Exec => format!("{host}#"),
            Mode::Config(path) => {
                let sub = match path.first().map(String::as_str) {
                    None => "",
                    Some(p) if p.starts_with("interface range") => "-if-range",
                    Some(p) if p.starts_with("interface") => "-if",
                    Some(p) if p.starts_with("vlan") => "-vlan",
                    Some(p) if p.starts_with("line") => "-line",
                    Some(p) if p.starts_with("template") => "-template",
                    Some(_) => "-sub",
                };
                if self.spec.os == OsFamily::NxOs {
                    return format!("{host}(config{sub})#");
                }
                // IOS has 30 characters for all of it, 20 of them for the name.
                let host: String = host.chars().take(20).collect();
                let rest = 30 - "()#".len() - host.chars().count();
                let mode: String = format!("config{sub}").chars().take(rest).collect();
                format!("{host}({mode})#")
            }
        }
    }

    /// Run one line. Anything a real switch would refuse, this one refuses too.
    pub fn run(&self, s: &mut Session, line: &str) -> Reply {
        let line = line.trim();
        if line.is_empty() || line.starts_with('!') {
            return Reply::default();
        }
        if matches!(s.mode, Mode::Config(_)) {
            return self.configure(s, line);
        }
        let (command, filter) = match line.split_once('|') {
            Some((c, f)) => (c.trim(), Some(f.trim())),
            None => (line, None),
        };
        let Some(full) = grammar::exec(command, self.spec.os) else { return Reply::text(INVALID) };
        let reply = self.exec(s, &full);
        match filter {
            Some(f) => match pipe(&reply.text, f) {
                Some(text) => Reply { text, ..reply },
                None => Reply::text(INVALID),
            },
            None => reply,
        }
    }

    pub fn enable(&self, s: &mut Session, password: &str) -> Reply {
        if password == crate::estate::ENABLE {
            s.mode = Mode::Exec;
            return Reply::default();
        }
        Reply::text("% Access denied\n")
    }

    fn exec(&self, s: &mut Session, full: &str) -> Reply {
        let words: Vec<&str> = full.split(' ').collect();
        let user = s.mode == Mode::User;
        let interface = words.iter().skip(1).find_map(|w| IfName::parse(w));
        let only = interface.as_ref();
        let st = self.state();
        let text = match (words[0], words.get(1).copied().unwrap_or("")) {
            ("exit" | "logout", _) => return Reply { close: true, ..Reply::default() },
            ("end", _) => String::new(),
            ("enable", _) => {
                if user {
                    return Reply { password: true, ..Reply::default() };
                }
                String::new()
            }
            ("disable", _) => {
                drop(st);
                s.mode = Mode::User;
                return Reply::default();
            }
            ("terminal", "length") => {
                s.page = words[2].parse().unwrap_or(24);
                String::new()
            }
            ("terminal", _) => String::new(),
            ("ping", _) => format!(
                "Type escape sequence to abort.\nSending 5, 100-byte ICMP Echos to {}, timeout is 2 seconds:\n!!!!!\nSuccess rate is 100 percent (5/5), round-trip min/avg/max = 1/1/2 ms\n",
                words[1]
            ),
            ("show", "version") => self.show_version(),
            ("show", "clock") => format!("{}\n", clock()),
            ("show", "privilege") => format!("Current privilege level is {}\n", if user { 1 } else { 15 }),
            ("show", "users") => {
                "    Line       User       Host(s)              Idle       Location\n*  1 vty 0     prism      idle                 00:00:00 127.0.0.1\n".into()
            }
            // Everything below needs privileged mode, as on a real switch.
            ("show", "running-config" | "startup-config" | "logging") | ("configure" | "write" | "copy", _) if user => {
                INVALID.into()
            }
            ("show", "running-config") => match only {
                None => self.show_config(&st.running, &st.changed),
                Some(name) => {
                    self.show_config_interface(&st.running, name).unwrap_or_else(|| INVALID.into())
                }
            },
            ("show", "startup-config") => self.show_config(&st.startup, &st.changed),
            ("show", "interfaces") if full.ends_with("status") => self.show_status(&st, only),
            ("show", "interfaces") if full.ends_with("switchport") => self.show_switchport(&st, only),
            ("show", "interfaces") if full.ends_with("err-disabled") => self.show_err_disabled(&st),
            ("show", "interfaces") => match only {
                Some(name) if st.running.interface(name).is_none() => INVALID.into(),
                _ => self.show_interfaces(&st, only),
            },
            ("show", "ip") => self.show_brief(&st),
            ("show", "vlan") => self.show_vlans(&st),
            ("show", "etherchannel" | "port-channel") => self.show_channels(&st),
            ("show", "cdp") => self.show_cdp(&st, full.ends_with("detail")),
            ("show", "lldp") => self.show_lldp(&st),
            ("show", "mac") => self.show_macs(&st, only),
            ("show", "power") => self.show_power(&st).unwrap_or_else(|| INVALID.into()),
            ("show", "authentication" | "access-session") => self.show_sessions(&st),
            ("show", "spanning-tree") => self.show_stp(&st),
            ("show", "switch") => self.show_stack(),
            ("show", "inventory") => self.show_inventory(),
            ("show", "logging") => st.log.iter().map(|l| format!("{l}\n")).collect(),
            ("write", _) | ("copy", _) => {
                drop(st);
                return self.save();
            }
            ("configure", _) => {
                if self.spec.fault == Fault::ReadOnlyAccount {
                    return Reply::text("Command authorization failed.\n\n");
                }
                drop(st);
                s.mode = Mode::Config(Vec::new());
                return Reply::text("Enter configuration commands, one per line.  End with CNTL/Z.\n");
            }
            _ => INVALID.into(),
        };
        Reply::text(text)
    }

    fn save(&self) -> Reply {
        let mut st = self.state();
        st.startup = st.running.clone();
        Reply::text(if self.spec.os == OsFamily::NxOs {
            "[########################################] 100%\nCopy complete, now saving to disk (please wait)...\nCopy complete.\n"
        } else {
            "Building configuration...\n[OK]\n"
        })
    }

    fn configure(&self, s: &mut Session, line: &str) -> Reply {
        let Mode::Config(path) = &mut s.mode else { return Reply::text(INVALID) };
        if let Some(rest) = line.strip_prefix("do ") {
            let mut exec = Session { mode: Mode::Exec, page: s.page, sure: false };
            return self.run(&mut exec, rest);
        }
        // The current mode has the first say, then those around it, then the whole device.
        let taken = [false, true].into_iter().find_map(|loosely| {
            (0..=path.len()).rev().find_map(|depth| {
                let place = Place::of(depth.checked_sub(1).map(|i| path[i].as_str()));
                Some((depth, grammar::config(line, self.spec.os, place, loosely)?))
            })
        });
        let Some((depth, full)) = taken else { return Reply::text(INVALID) };
        match full.as_str() {
            "end" => {
                s.mode = Mode::Exec;
                self.note("%SYS-5-CONFIG_I: Configured from console by prism on vty0");
                return Reply::default();
            }
            "exit" => {
                if path.pop().is_none() {
                    s.mode = Mode::Exec;
                }
                return Reply::default();
            }
            _ => {}
        }
        let sure = std::mem::take(&mut s.sure);
        if let Some((text, ask)) = question(&full).filter(|_| self.spec.os != OsFamily::NxOs)
            && !sure
        {
            return Reply { ask: Some(ask), ..Reply::text(text) };
        }
        let mut st = self.state();
        let named = expand_range(std::slice::from_ref(&full));
        for name in named.iter().filter_map(|p| p[0].strip_prefix("interface ")) {
            if IfName::parse(name).is_some_and(|n| {
                n.kind.is_physical() && n.sub.is_none() && st.running.interface(&n).is_none()
            }) {
                return Reply::text(INVALID);
            }
        }
        if let Some(name) = full.strip_prefix("no interface ").and_then(IfName::parse)
            && name.kind.is_physical()
        {
            return Reply::text("% Removal of physical interfaces is not permitted\n");
        }
        path.truncate(depth);
        if grammar::enters(path.last().map(String::as_str), &full) {
            path.push(full.clone());
        }
        let targets = expand_range(path);
        let mut text = String::new();
        if let Some(vlan) =
            full.strip_prefix("switchport access vlan ").and_then(|v| v.parse::<u16>().ok())
        {
            let known = st.running.sections("vlan").any(|n| {
                config::parse_vlan_list(n.text.trim_start_matches("vlan ").trim()).contains(&vlan)
            });
            if !known && vlan != 1 {
                text = format!("% Access VLAN does not exist. Creating vlan {vlan}\n");
                st.running = st.running.apply(&[format!("vlan {vlan}")]);
            }
        }
        if full == "spanning-tree portfast" {
            text = "%Warning: portfast should only be enabled on ports connected to a single\n host. Connecting hubs, concentrators, switches, bridges, etc... to this\n interface  when portfast is enabled, can cause temporary bridging loops.\n Use with CAUTION\n".into();
        }
        let dropped = full == "shutdown" || full.starts_with("ntp server ");
        if dropped && self.spec.fault == Fault::IgnoresSome {
            return Reply::text(text);
        }
        st.changed = clock();
        for target in targets {
            let mut commands = target.clone();
            if !grammar::enters(path.iter().rev().nth(1).map(String::as_str), &full) {
                commands.push(full.clone());
            }
            for (depth, c) in commands.iter_mut().enumerate() {
                c.insert_str(0, &" ".repeat(depth));
            }
            st.running = st.running.apply(&commands);
            self.react(&mut st, &target, &full);
        }
        Reply::text(text)
    }

    /// Side effects of a configuration line on the port it was entered for.
    fn react(&self, st: &mut State, target: &[String], line: &str) {
        let stamp = clock();
        let Some(name) =
            target.first().and_then(|t| t.strip_prefix("interface ")).and_then(IfName::parse)
        else {
            // One uplink has a neighbor that does not speak UDLD, and aggressive mode
            // takes that for a broken fibre. Removing the command does not bring it back.
            let uplink = self
                .spec
                .links
                .iter()
                .rfind(|l| matches!(l.endpoint, Some(Endpoint::Network { .. })));
            if let Some(l) = uplink.filter(|_| line == "udld aggressive") {
                st.tripped.insert(l.name.clone());
                push(
                    &mut st.log,
                    format!(
                        "{stamp}: %UDLD-4-UDLD_PORT_DISABLED: UDLD disabled interface {}, aggressive mode failure detected",
                        l.name
                    ),
                );
            }
            return;
        };
        match line {
            "shutdown" => {
                st.downed.insert(name.clone(), Instant::now());
                st.cleared.insert(name.clone());
                st.tripped.remove(&name);
                push(
                    &mut st.log,
                    format!(
                        "{stamp}: %LINK-5-CHANGED: Interface {name}, changed state to administratively down"
                    ),
                );
            }
            "no shutdown" => {
                st.downed.remove(&name);
                push(
                    &mut st.log,
                    format!("{stamp}: %LINK-3-UPDOWN: Interface {name}, changed state to up"),
                );
            }
            _ => {}
        }
    }

    fn note(&self, text: &str) {
        let line = format!("{}: {text}", clock());
        push(&mut self.state().log, line);
    }

    /// What PRISM would collect from this device, without a network in between.
    pub fn capture(&self) -> Capture {
        let mut s = Session { mode: Mode::Exec, page: 0, sure: false };
        let mut out = Capture::default();
        for probe in Probe::ALL {
            if let Some(command) = probe.command(self.spec.os) {
                out.insert(probe, ProbeOutput::Text(self.run(&mut s, command).text));
            }
        }
        out
    }
}

/// What IOS wants to be sure about before it takes a configuration line.
fn question(line: &str) -> Option<(&'static str, Ask)> {
    if line.starts_with("no username ") {
        return Some((
            "This operation will remove all username related configurations with same name.Do you want to continue? [confirm]",
            Ask::Key,
        ));
    }
    if line.starts_with("no crypto pki trustpoint ") {
        return Some((
            "% Removing an enrolled trustpoint will destroy all certificates\n received from the related Certificate Authority.\n\nAre you sure you want to do this? [yes/no]: ",
            Ask::Word,
        ));
    }
    None
}

fn push(log: &mut VecDeque<String>, line: String) {
    if log.len() == LOG_LINES {
        log.pop_front();
    }
    log.push_back(line);
}

/// `interface range Gi1/0/1-4, Gi1/0/10` as one path per interface.
fn expand_range(path: &[String]) -> Vec<Vec<String>> {
    let Some(range) = path.first().and_then(|p| p.strip_prefix("interface range ")) else {
        return vec![path.to_vec()];
    };
    let mut out = Vec::new();
    for part in range.split(',') {
        let (first, last) = part
            .rsplit_once('-')
            .filter(|(a, _)| a.trim_end().ends_with(|c: char| c.is_ascii_digit()))
            .unwrap_or((part, ""));
        let Some(name) = IfName::parse(first) else { continue };
        let start = name.port_number().unwrap_or(0);
        let named = || IfName::parse(last).and_then(|n| n.port_number());
        let end = last.trim().parse().ok().or_else(named).unwrap_or(start);
        for n in start..=end.min(start.saturating_add(511)) {
            let mut one = name.clone();
            if let Some(p) = one.path.last_mut() {
                *p = n;
            }
            let mut commands = vec![format!("interface {one}")];
            commands.extend(path.iter().skip(1).cloned());
            out.push(commands);
        }
    }
    out
}

/// Output modifiers: `| include`, `exclude`, `begin`, `section`, `count`.
fn pipe(text: &str, filter: &str) -> Option<String> {
    let (verb, pattern) = filter.split_once(' ').unwrap_or((filter, ""));
    let pattern = pattern.trim();
    let hit = |l: &str| pattern.split('|').any(|p| l.contains(p.trim_start_matches('^')));
    let lines: Vec<&str> = text.lines().collect();
    let keep: Vec<&str> = match verb {
        v if !v.is_empty() && "include".starts_with(v) => {
            lines.into_iter().filter(|l| hit(l)).collect()
        }
        v if !v.is_empty() && "exclude".starts_with(v) => {
            lines.into_iter().filter(|l| !hit(l)).collect()
        }
        v if !v.is_empty() && "begin".starts_with(v) => {
            lines.into_iter().skip_while(|l| !hit(l)).collect()
        }
        v if v.len() >= 3 && "section".starts_with(v) => {
            let mut inside = false;
            lines
                .into_iter()
                .filter(|l| {
                    if !l.starts_with(' ') {
                        inside = hit(l);
                    }
                    inside
                })
                .collect()
        }
        v if v.len() >= 3 && "count".starts_with(v) => {
            let n = lines.into_iter().filter(|l| hit(l)).count();
            return Some(format!("Number of lines which match regexp = {n}\n"));
        }
        _ => return None,
    };
    Some(keep.into_iter().map(|l| format!("{l}\n")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::estate;
    use prism_core::model::{Coverage, ProbeState};
    use prism_core::script;
    use prism_core::snapshot::assemble;
    use proptest::prelude::*;
    use std::sync::LazyLock;

    fn device(host: &str) -> Device {
        static ESTATE: LazyLock<Vec<Spec>> = LazyLock::new(|| estate::build(42, 0));
        Device::new(ESTATE.iter().find(|d| d.hostname == host).unwrap().clone())
    }
    fn run(d: &Device, s: &mut Session, lines: &[&str]) -> String {
        lines.iter().map(|l| d.run(s, l).text).collect()
    }

    #[test]
    fn every_device_can_be_understood_end_to_end() {
        for spec in estate::build(42, 0) {
            let d = Device::new(spec);
            let s = assemble(&d.capture(), Moment::now());
            let host = &d.spec.hostname;
            assert_eq!(&s.facts.hostname, host);
            assert_eq!(s.facts.os, d.spec.os, "{host}");
            assert_eq!(s.facts.model.as_deref(), Some(d.spec.model), "{host}");
            assert_eq!(s.facts.members.len(), usize::from(d.spec.members), "{host}");
            assert!(s.facts.uptime_secs.unwrap().abs_diff(d.spec.uptime) < 120, "{host}");
            for l in &d.spec.links {
                let p = s
                    .ports
                    .iter()
                    .find(|p| p.name == l.name)
                    .unwrap_or_else(|| panic!("{host} {:?}", l.name));
                let expected = d.status(&d.state(), &l.name);
                assert_eq!(p.status, expected, "{host} {}", l.name);
            }
            let missing: Coverage = s
                .coverage
                .iter()
                .filter(|(_, v)| **v == ProbeState::Failed)
                .map(|(k, v)| (*k, *v))
                .collect();
            assert!(missing.is_empty(), "{host}: {missing:?}");
        }
    }

    #[test]
    fn configuration_changes_show_up_everywhere_and_only_persist_when_saved() {
        let d = device("HQ-ASW02");
        let mut s = d.login();
        let live = d
            .spec
            .links
            .iter()
            .find(|l| l.endpoint.is_some() && !l.name.is_uplink_module())
            .unwrap()
            .name
            .short();
        run(&d, &mut s, &["conf t", &format!("int {live}"), "desc MOVED", "shut", "end"]);
        assert!(run(&d, &mut s, &[&format!("sh run int {live}")]).contains(" description MOVED\n"));
        let row = run(&d, &mut s, &["sh int status"]);
        let row = row.lines().find(|l| l.starts_with(&format!("{live} "))).unwrap();
        assert!(row.contains("disabled"), "{row}");
        assert!(run(&d, &mut s, &["show logging"]).contains("administratively down"));
        assert_ne!(d.running(), d.startup());
        assert!(run(&d, &mut s, &["wr"]).contains("[OK]"));
        assert_eq!(d.running(), d.startup());
    }

    #[test]
    fn a_banner_is_kept_the_way_a_device_shows_it() {
        let d = device("HQ-ASW01");
        let mut s = d.login();
        run(&d, &mut s, &["conf t", "banner motd #PRISM test#", "end"]);
        let out = run(&d, &mut s, &["show running-config"]);
        assert!(out.contains("banner motd ^C\nPRISM test\n^C\n"), "{out}");
    }

    #[test]
    fn refusals_look_like_the_real_thing() {
        let old = device("PLT-ASW01");
        let mut s = old.login();
        run(&old, &mut s, &["configure terminal", "interface Gi1/0/1"]);
        assert!(old.run(&mut s, "access-session closed").text.contains("% Invalid input"));
        assert!(old.run(&mut s, "switchport access vlan 5000").text.contains("% Invalid input"));
        assert!(old.run(&mut s, "switchport access vlan 77").text.contains("Creating vlan 77"));

        let locked = device("PLT-ASW04");
        let mut s = locked.login();
        assert!(locked.run(&mut s, "conf t").text.contains("authorization failed"));
        assert_eq!(s.mode, Mode::Exec);

        let gated = device("HQ-ASW08");
        let mut s = gated.login();
        assert!(gated.prompt(&s).ends_with('>'));
        assert!(gated.run(&mut s, "show running-config").text.contains("% Invalid input"));
        assert!(gated.run(&mut s, "enable").password);
        assert!(gated.enable(&mut s, "wrong").text.contains("denied"));
        gated.enable(&mut s, estate::ENABLE);
        assert!(gated.prompt(&s).ends_with('#'));
    }

    #[test]
    fn ranges_and_pipes_work() {
        let d = device("HQ-ASW02");
        let mut s = d.login();
        run(&d, &mut s, &["conf t", "interface range gi1/0/1-3", "description BLOCK", "end"]);
        let out = run(&d, &mut s, &["show running-config | include description BLOCK"]);
        assert_eq!(out.lines().count(), 3);
        assert!(run(&d, &mut s, &["show run | section vty"]).starts_with("line vty 0 4"));
        assert!(run(&d, &mut s, &["show run | count interface Gig"]).contains("= 49"));
    }

    #[test]
    fn a_line_goes_where_a_real_switch_would_take_it() {
        let d = device("HQ-ASW02");
        let mut s = d.login();
        let invalid = |r: String| r.contains("% Invalid input");
        // Only a port or a terminal line knows these.
        assert!(invalid(run(&d, &mut s, &["conf t", "shutdown"])));
        assert!(invalid(run(&d, &mut s, &["transport input ssh"])));
        // The device takes this for itself, and leaves the port.
        run(&d, &mut s, &["int gi1/0/1", "desc X"]);
        assert!(d.prompt(&s).ends_with("(config-if)#"));
        run(&d, &mut s, &["ntp server 10.9.9.9"]);
        assert!(d.prompt(&s).ends_with("(config)#"));
        assert!(d.running().section("ntp server 10.9.9.9").is_some());
        assert!(invalid(run(&d, &mut s, &["shutdown"])), "the port has been left");
        // Sections in sections, and back to the outer one.
        run(&d, &mut s, &["router bgp 1", "address-family ipv4", "network 10.0.0.0"]);
        run(&d, &mut s, &["neighbor 10.0.0.1 remote-as 2"]);
        let bgp = d.running().section("router bgp 1").unwrap().clone();
        assert_eq!(bgp.children[0].children.len(), 2, "{bgp:?}");
        run(&d, &mut s, &["exit", "router-id 10.0.0.9", "end"]);
        assert!(d.running().section("router bgp 1").unwrap().has("router-id 10.0.0.9"));
        assert_eq!(s.mode, Mode::Exec);
        // There is no second member in this stack, and no way to remove a port.
        assert!(invalid(run(&d, &mut s, &["conf t", "interface Gi9/0/1"])));
        assert!(run(&d, &mut s, &["no interface Gi1/0/1"]).contains("not permitted"));
    }

    #[test]
    fn only_lines_that_take_ssh_let_people_in() {
        let d = device("HQ-ASW02");
        let mut s = d.login();
        assert_eq!(d.vty_lines(), 16);
        run(&d, &mut s, &["conf t", "line vty 0 4", "transport input telnet"]);
        assert_eq!(d.vty_lines(), 11);
        run(&d, &mut s, &["line vty 0 15", "transport input none"]);
        assert_eq!(d.vty_lines(), 0);
        run(&d, &mut s, &["line vty 3", "transport input telnet ssh"]);
        assert_eq!(d.vty_lines(), 1);
        assert_eq!(device("DC-NSW01").vty_lines(), 16);
    }

    #[test]
    fn unnamed_vlans_share_a_line() {
        let d = device("HQ-ASW02");
        let mut s = d.login();
        run(&d, &mut s, &["conf t", "vlan 701-703,710", "exit", "vlan 702", "name X", "end"]);
        let out = run(&d, &mut s, &["show run | section vlan 7"]);
        assert_eq!(out, "vlan 701,703,710\nvlan 702\n name X\n");
    }

    /// Text the way people paste it: short and full forms, with and without indentation.
    fn any_text() -> impl Strategy<Value = Vec<String>> {
        const PORT: &[&str] = &[
            "shut",
            "no shut",
            "description A  B",
            "desc X",
            "sw mo acc",
            "switchport mode trunk",
            "switchport access vlan 20",
            "sw acc vl 40",
            "switchport trunk allowed vlan 10,20",
            "sw tr all vl add 40",
            "switchport trunk allowed vlan remove 20",
            "no switchport trunk allowed vlan",
            "spanning-tree portfast",
            "no spanning-tree portfast",
            "storm-control broadcast level 1.00",
            "ip dhcp snooping trust",
        ];
        const LINE: &[&str] = &[
            "transport input ssh",
            "tr in telnet ssh",
            "transport input none",
            "exec-timeout 5 0",
            "logging synchronous",
            "no logging synchronous",
        ];
        const SECTIONS: &[(&str, &[&str])] = &[
            ("int gi1/0/1", PORT),
            ("interface GigabitEthernet1/0/2", PORT),
            ("interface range gi1/0/1 - 3 , gi1/0/7", PORT),
            ("int ra gi1/0/5-gi1/0/6", PORT),
            ("interface Te1/1/1", PORT),
            ("interface Vlan77", &["description V", "no ip redirects", "shutdown"]),
            ("line vty 0 15", LINE),
            ("li vty 3", LINE),
            ("line vty 2 7", LINE),
            ("line con 0", LINE),
            ("vlan 30-32,40", &["name X", "no name"]),
            ("vlan 31", &["name Y"]),
            ("ip access-list standard A", &["10 permit 10.0.0.0", "20 deny any"]),
            ("router bgp 65000", &["neighbor 10.0.0.1 remote-as 1", "router-id 10.0.0.9"]),
            ("policy-map P", &["class C", "bandwidth 10", "class D", "description Z"]),
        ];
        const GLOBAL: &[&str] = &[
            "ntp server 10.0.0.1",
            "no ntp server 10.10.5.1",
            "hostname NEW",
            "ip http server",
            "no ip http server",
            "no vlan 31",
            "logging host 10.1.1.1",
            "spanning-tree portfast default",
            "ip ssh version 2",
            "banner login ~Hello~",
            "default int gi1/0/2",
            "no interface Vlan77",
        ];
        // Lines of a section, and now and then one for the whole device among them. That one
        // ends the section, unless it is indented: then PRISM asks, and nothing is compared.
        let block = prop::sample::select(SECTIONS).prop_flat_map(|(header, inside)| {
            let line = prop_oneof![
                12 => prop::sample::select(inside),
                1 => prop::sample::select(GLOBAL),
            ];
            let layout = prop::sample::select(vec!["", " ", "  "]);
            let end = prop::sample::select(vec!["", "!", "exit"]);
            (Just(header), prop::collection::vec(line, 0..5), layout, end)
        });
        let block = block.prop_map(|(header, lines, indent, end)| {
            let mut out = vec![header.to_string()];
            out.extend(lines.iter().map(|l| format!("{indent}{l}")));
            out.extend((!end.is_empty()).then(|| end.to_string()));
            out
        });
        let single = prop::sample::select(GLOBAL).prop_map(|l| vec![l.to_string()]);
        prop::collection::vec(prop_oneof![3 => block, 1 => single], 1..5).prop_map(|b| b.concat())
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]

        #[test]
        fn prism_reads_typed_text_the_way_the_device_does(text in any_text()) {
            static SWITCH: LazyLock<(Device, Config)> = LazyLock::new(|| {
                let d = device("HQ-ASW02");
                let start = d.running();
                (d, start)
            });
            let (d, start) = &*SWITCH;
            let script = script::read(&text, OsFamily::IosXe);
            prop_assume!(script.problems.is_empty(), "{:?}", script.problems);
            let type_in = |lines: &[String]| {
                d.state().running = start.clone();
                let mut s = d.login();
                d.run(&mut s, "conf t");
                let mut refused = Vec::new();
                for line in lines {
                    // One `exit` too many ends the whole session. PRISM leaves it out.
                    if s.mode == Mode::Exec {
                        return None;
                    }
                    if d.run(&mut s, line).text.contains("% ") {
                        refused.push(line.clone());
                    }
                }
                Some((d.running(), refused))
            };
            let predicted = start.apply(&script.commands).normalized();
            let sent = type_in(&script.commands);
            prop_assert!(sent.is_some(), "{:#?}", script.commands);
            for (real, refused) in [type_in(&text), sent].into_iter().flatten() {
                prop_assert_eq!(&refused, &Vec::<String>::new(), "{:#?}", text);
                let left = predicted.diff(&real.normalized());
                prop_assert!(left.is_empty(), "{text:#?}\n{:#?}\n{left:#?}", script.commands);
            }
        }
    }

    #[test]
    fn a_device_can_lie() {
        let d = device("DEN-ASW02");
        let mut s = d.login();
        let reply = run(&d, &mut s, &["conf t", "int gi1/0/5", "shutdown", "end"]);
        assert!(!reply.contains('%'));
        let port = IfName::parse("Gi1/0/5").unwrap();
        assert!(!d.running().interface(&port).unwrap().has("shutdown"));
    }
}
