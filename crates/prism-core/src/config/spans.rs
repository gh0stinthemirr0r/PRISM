//! Sections whose header names several things at once.
//!
//! `line vty 0 15` addresses sixteen terminal lines, `vlan 30,40` two VLANs, and a device
//! groups them as it likes: typed as `line vty 0 15`, shown as `line vty 0 4` and
//! `line vty 5 15`. Two configurations can therefore say the same with different headers.
//! Whatever compares, enters or replaces such a section goes through here first, so that a
//! header always means the numbers in it and never just its text.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use super::{Config, Node, same_header};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Console,
    Aux,
    Vty,
    Vlan,
}

/// Neighboring numbers of one kind, both ends included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Span {
    kind: Kind,
    first: u16,
    last: u16,
}

/// Numbers at which a new section has to begin.
type Cuts = BTreeSet<(Kind, u16)>;

/// Far more than any device has, and small enough that a boundary never overflows.
const HIGHEST: u16 = 4095;

/// What a header addresses. Empty for every other kind of section.
pub(crate) fn spans(header: &str) -> Vec<Span> {
    let mut words = header.split_whitespace();
    let Some(first) = words.next() else { return Vec::new() };
    if first.eq_ignore_ascii_case("vlan") {
        // `vlan 10,20-25`, and never `vlan internal allocation policy`.
        let list: String = words.collect();
        return list
            .split(',')
            .map(|part| {
                let (a, b) = part.split_once('-').unwrap_or((part, part));
                Span::new(Kind::Vlan, a.parse().ok()?, b.parse().ok()?)
            })
            .collect::<Option<_>>()
            .unwrap_or_default();
    }
    if first.eq_ignore_ascii_case("line") { lines(words).into_iter().collect() } else { Vec::new() }
}

/// `vty 0 4`, `con 0`. NX-OS has `line vty` without numbers, a section like any other.
fn lines<'a>(mut words: impl Iterator<Item = &'a str>) -> Option<Span> {
    let word = words.next()?.to_ascii_lowercase();
    let kind = [("vty", Kind::Vty), ("console", Kind::Console), ("aux", Kind::Aux)]
        .into_iter()
        .find_map(|(name, kind)| name.starts_with(&word).then_some(kind))?;
    let first = words.next()?.parse().ok()?;
    let last = words.next().map_or(Some(first), |w| w.parse().ok())?;
    if words.next().is_some() { None } else { Span::new(kind, first, last) }
}

impl Span {
    fn new(kind: Kind, first: u16, last: u16) -> Option<Self> {
        (first <= last && last <= HIGHEST).then_some(Self { kind, first, last })
    }

    /// Spelled the way IOS shows it.
    pub(super) fn header(self) -> String {
        let word = match self.kind {
            Kind::Console => "line con",
            Kind::Aux => "line aux",
            Kind::Vty => "line vty",
            Kind::Vlan => "vlan",
        };
        let between = if self.kind == Kind::Vlan { '-' } else { ' ' };
        if self.first == self.last {
            format!("{word} {}", self.first)
        } else {
            format!("{word} {}{between}{}", self.first, self.last)
        }
    }

    pub(crate) fn is_vty(self) -> bool {
        self.kind == Kind::Vty
    }

    pub(crate) fn numbers(self) -> std::ops::RangeInclusive<u16> {
        self.first..=self.last
    }

    fn len(self) -> usize {
        self.numbers().len()
    }

    /// Every device keeps its console, and at least the first five VTY lines.
    pub(super) fn is_permanent(self) -> bool {
        match self.kind {
            Kind::Console | Kind::Aux => true,
            Kind::Vty => self.first < 5,
            Kind::Vlan => false,
        }
    }

    fn covers(self, other: Self) -> bool {
        self.kind == other.kind && self.first <= other.first && other.last <= self.last
    }

    fn divided(self, cuts: &Cuts) -> impl Iterator<Item = Self> + use<> {
        let inside = (self.kind, self.first)..=(self.kind, self.last);
        let mut starts: Vec<u16> = vec![self.first];
        starts.extend(cuts.range(inside).map(|(_, n)| *n).filter(|n| *n > self.first));
        let ends: Vec<u16> =
            starts.iter().skip(1).map(|n| n - 1).chain(std::iter::once(self.last)).collect();
        starts.into_iter().zip(ends).map(move |(first, last)| Self { first, last, ..self })
    }
}

fn cuts<'a>(spans: impl IntoIterator<Item = &'a Span>) -> Cuts {
    spans.into_iter().flat_map(|s| [(s.kind, s.first), (s.kind, s.last + 1)]).collect()
}

fn covered(node: &Node, by: &[Span]) -> bool {
    let own = spans(&node.text);
    !own.is_empty() && own.iter().all(|o| by.iter().any(|b| b.covers(*o)))
}

/// Whether `node` is what `header` addresses, or a part of it.
pub(super) fn answers_to(node: &Node, header: &str) -> bool {
    let named = spans(header);
    if named.is_empty() { same_header(&node.text, header) } else { covered(node, &named) }
}

/// Divide sections at `cuts`. Numbers that appear twice become one section with the lines of
/// both: NX-OS lists every VLAN first, and then again each one that has a name.
fn divide(nodes: Vec<Node>, cuts: &Cuts) -> Vec<Node> {
    let mut out: Vec<Node> = Vec::with_capacity(nodes.len());
    let mut seen: BTreeMap<Span, usize> = BTreeMap::new();
    for node in nodes {
        let spans = spans(&node.text);
        if spans.is_empty() {
            out.push(node);
            continue;
        }
        for piece in spans.iter().flat_map(|s| s.divided(cuts)) {
            if let Some(&i) = seen.get(&piece) {
                for child in &node.children {
                    if !out[i].has(&child.text) {
                        out[i].children.push(child.clone());
                    }
                }
            } else {
                seen.insert(piece, out.len());
                out.push(Node { text: piece.header(), ..node.clone() });
            }
        }
    }
    out
}

/// Put neighbors that say the same back together, except where `keep` has a boundary.
fn join(nodes: &mut Vec<Node>, keep: &Cuts) {
    let mut order: Vec<(Span, usize)> = nodes
        .iter()
        .enumerate()
        .filter_map(|(i, n)| match spans(&n.text)[..] {
            [span] => Some((span, i)),
            _ => None,
        })
        .collect();
    order.sort_unstable();
    let mut gone = BTreeSet::new();
    let mut last: Option<(Span, usize)> = None;
    for (span, i) in order {
        last = match last {
            Some((left, j))
                if left.kind == span.kind
                    && left.last + 1 == span.first
                    && !keep.contains(&(span.kind, span.first))
                    && nodes[j].children == nodes[i].children =>
            {
                let joined = Span { last: span.last, ..left };
                nodes[j].text = joined.header();
                gone.insert(i);
                Some((joined, j))
            }
            _ => Some((span, i)),
        };
    }
    if !gone.is_empty() {
        let mut i = 0;
        nodes.retain(|_| {
            i += 1;
            !gone.contains(&(i - 1))
        });
    }
}

impl Config {
    fn all_spans(&self) -> Vec<Span> {
        self.nodes.iter().flat_map(|n| spans(&n.text)).collect()
    }

    /// Divided where `headers` divide it, and joined everywhere else. A section that
    /// `headers` name is then found under that name, however the device groups it.
    pub(crate) fn focused<S: AsRef<str>>(
        &self,
        headers: impl IntoIterator<Item = S>,
    ) -> Cow<'_, Config> {
        let named: Vec<Span> = headers.into_iter().flat_map(|h| spans(h.as_ref())).collect();
        if named.is_empty() {
            return Cow::Borrowed(self);
        }
        let own = self.all_spans();
        let mut nodes = divide(self.nodes.clone(), &cuts(own.iter().chain(&named)));
        join(&mut nodes, &cuts(&named));
        Cow::Owned(Config { os: self.os, nodes })
    }

    /// The sections `header` addresses. `None` stands for numbers that have no section.
    pub(crate) fn addressed(&self, header: &str) -> Vec<Option<&Node>> {
        let named = spans(header);
        if named.is_empty() {
            return vec![self.section(header)];
        }
        let found: Vec<&Node> = self.nodes.iter().filter(|n| covered(n, &named)).collect();
        let have: usize = found.iter().flat_map(|n| spans(&n.text)).map(Span::len).sum();
        let want: usize = named.iter().map(|s| s.len()).sum();
        let missing = (have < want).then_some(None);
        found.into_iter().map(Some).chain(missing).collect()
    }

    /// Enter a section that names several things, creating what is not there yet. Returns
    /// where the lines typed next go, or `None` for every other kind of header.
    pub(super) fn enter_spans(&mut self, header: &str) -> Option<Vec<usize>> {
        let named = spans(header);
        if named.is_empty() {
            return None;
        }
        self.nodes = divide(std::mem::take(&mut self.nodes), &cuts(&named));
        let have = self.all_spans();
        let missing: Vec<Node> = named
            .iter()
            .flat_map(|s| s.divided(&cuts(&have)))
            .filter(|piece| !have.iter().any(|h| h.covers(*piece)))
            .map(|piece| Node::new(piece.header()))
            .collect();
        self.nodes.extend(missing);
        Some((0..self.nodes.len()).filter(|&i| covered(&self.nodes[i], &named)).collect())
    }

    /// Remove the numbers `header` names. `false` for every other kind of header.
    pub(super) fn remove_spans(&mut self, header: &str) -> bool {
        let named = spans(header);
        if named.is_empty() {
            return false;
        }
        self.nodes = divide(std::mem::take(&mut self.nodes), &cuts(&named));
        self.nodes.retain(|n| !covered(n, &named));
        true
    }

    /// Undo divisions that turned out not to matter: what `before` showed as one section and
    /// still says the same stays one section.
    pub(super) fn rejoin(&mut self, before: &Config) {
        join(&mut self.nodes, &cuts(&before.all_spans()));
    }
}

/// Both configurations with their sections divided at the same places, so that comparing
/// headers compares what they address.
pub(super) fn aligned<'a>(a: &'a Config, b: &'a Config) -> (Cow<'a, Config>, Cow<'a, Config>) {
    let headers = |c: &Config| -> Vec<Vec<Span>> {
        c.nodes.iter().map(|n| spans(&n.text)).filter(|s| !s.is_empty()).collect()
    };
    if headers(a) == headers(b) {
        return (Cow::Borrowed(a), Cow::Borrowed(b));
    }
    let all = cuts(a.all_spans().iter().chain(&b.all_spans()));
    let divided =
        |c: &Config| Cow::Owned(Config { os: c.os, nodes: divide(c.nodes.clone(), &all) });
    (divided(a), divided(b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::OsFamily;
    use proptest::prelude::*;

    fn cfg(text: &str) -> Config {
        Config::parse(text, OsFamily::IosXe)
    }

    fn headers(c: &Config) -> Vec<&str> {
        c.nodes.iter().map(|n| n.text.as_str()).collect()
    }

    const VTY: &str = "\
line con 0
 stopbits 1
line vty 0 4
 login local
 transport input ssh
line vty 5 15
 login local
 transport input ssh
";

    #[test]
    fn a_header_is_what_it_addresses() {
        for (header, expected) in [
            ("line vty 0 4", "line vty 0 4"),
            ("LINE VTY 7", "line vty 7"),
            ("line console 0", "line con 0"),
            ("vlan 20", "vlan 20"),
            ("vlan 20-25", "vlan 20-25"),
        ] {
            let [span] = spans(header)[..] else { panic!("{header}") };
            assert_eq!(span.header(), expected);
        }
        assert_eq!(spans("vlan 1,10,20-25").len(), 3);
        for other in [
            "line vty",
            "line vty 4 0",
            "line vty x",
            "vlan internal allocation policy ascending",
            "vlan 10,x",
            "interface Vlan10",
            "",
        ] {
            assert!(spans(other).is_empty(), "{other}");
        }
    }

    #[test]
    fn a_wide_header_changes_the_sections_it_covers() {
        let before = cfg(VTY);
        let after = before.apply(&["line vty 0 15", " transport input none", "exit"]);
        assert_eq!(headers(&after), ["line con 0", "line vty 0 4", "line vty 5 15"]);
        for vty in after.sections("line vty") {
            assert_eq!(vty.value("transport input"), Some("none"));
            assert!(vty.has("login local"));
        }
        let paths: Vec<_> = before.diff(&after).sections.into_iter().map(|s| s.path).collect();
        assert_eq!(paths, [["line vty 0 4"], ["line vty 5 15"]]);

        let back = after.transition(&before).unwrap();
        assert!(back.iter().all(|c| !c.starts_with("no line")), "{back:?}");
        assert_eq!(after.apply(&back), before);
    }

    #[test]
    fn a_narrow_header_changes_only_its_part() {
        let before = cfg(VTY);
        let after = before.apply(&["line vty 2 3", " exec-timeout 5 0"]);
        assert_eq!(
            headers(&after),
            ["line con 0", "line vty 0 1", "line vty 2 3", "line vty 4", "line vty 5 15"]
        );
        assert!(after.section("line vty 4").unwrap().value("exec-timeout").is_none());
        assert_eq!(after.apply(&after.transition(&before).unwrap()).diff(&before).added, 0);
        // Looking around changes nothing, not even how it is shown.
        assert_eq!(before.apply(&["line vty 2 3", "exit", "line vty 0 15", "exit"]), before);
    }

    #[test]
    fn lines_beyond_the_ones_there_are_added_and_can_be_removed() {
        let before = cfg("line vty 0 4\n login local\n");
        let after = before.apply(&["line vty 0 15", " transport input ssh"]);
        assert_eq!(headers(&after), ["line vty 0 4", "line vty 5 15"]);
        assert!(!after.section("line vty 5 15").unwrap().has("login local"));
        let back = after.transition(&before).unwrap();
        assert!(back.contains(&"no line vty 5 15".to_string()), "{back:?}");
        assert_eq!(after.apply(&back), before);
        // Nothing takes the last lines or the console away.
        assert!(before.transition(&cfg("")).is_err());
        assert!(cfg("line con 0\n stopbits 1\n").transition(&cfg("")).is_err());
    }

    #[test]
    fn the_same_lines_in_other_groups_are_no_difference() {
        let grouped = cfg("line vty 0 15\n login local\n transport input ssh\n");
        let shown = cfg(
            "line vty 0 4\n login local\n transport input ssh\nline vty 5 15\n login local\n transport input ssh\n",
        );
        assert!(grouped.diff(&shown).is_empty());
        assert!(grouped.transition(&shown).unwrap().is_empty());
        assert!(cfg("vlan 30,40\n").diff(&cfg("vlan 40\nvlan 30\n")).is_empty());
        let header = ["line vty 0 15".to_string()];
        assert_eq!(grouped.slice(&header), shown.slice(&header));
    }

    #[test]
    fn vlans_are_compared_one_by_one() {
        let before = cfg("vlan 20\n name USERS\nvlan 30,40\n");
        // IOS shows VLANs without settings under one header.
        let shown = cfg("vlan 20\n name USERS\nvlan 30,40,99\n");
        let diff = before.diff(&shown);
        assert_eq!(diff.sections.len(), 1);
        assert_eq!(diff.sections[0].lines[0].text, "vlan 99");
        assert_eq!(shown.transition(&before).unwrap(), ["no vlan 99"]);
        assert!(before.apply(&["vlan 99"]).diff(&shown).is_empty());

        // NX-OS lists all of them, and then again those with a name.
        let nexus = |text| Config::parse(text, OsFamily::NxOs);
        let before = nexus("vlan 1,20\nvlan 20\n  name USERS\n");
        let shown = nexus("vlan 1,20,99\nvlan 20\n  name USERS\nvlan 99\n  name NEW\n");
        assert!(before.apply(&["vlan 99", " name NEW"]).diff(&shown).is_empty());
        assert!(before.diff(&before.apply(&["vlan 20", " name USERS"])).is_empty());
    }

    #[test]
    fn numbers_without_a_section_are_not_passed_over() {
        let c = cfg("line vty 0 4\n login local\n");
        assert_eq!(c.addressed("line vty 0 4").len(), 1);
        let wide = c.addressed("line vty 0 15");
        assert_eq!(wide.len(), 2);
        assert!(wide.contains(&None));
        assert_eq!(c.addressed("line vty 5 15"), [None]);
    }

    fn arb_lines() -> impl Strategy<Value = Config> {
        let line = prop_oneof![
            Just("transport input ssh"),
            Just("transport input none"),
            Just("login local"),
            Just("exec-timeout 5 0"),
            Just("no login"),
        ];
        let block = (0u16..12, 0u16..6, proptest::collection::vec(line, 0..4));
        proptest::collection::vec(block, 0..6).prop_map(|blocks| {
            // The first lines are always there.
            let mut commands = vec!["line vty 0 4".to_string()];
            for (first, more, lines) in blocks {
                commands.push(format!("line vty {first} {}", first + more));
                commands.extend(lines.iter().map(|l| format!(" {l}")));
                commands.push("exit".into());
            }
            Config::default().apply(&commands)
        })
    }

    proptest! {
        #[test]
        fn a_way_back_exists_between_any_two_groupings(a in arb_lines(), b in arb_lines()) {
            let commands = a.transition(&b).unwrap();
            let reached = a.apply(&commands);
            prop_assert!(reached.diff(&b).is_empty(), "{commands:?}\n{}", reached.render());
        }

        #[test]
        fn every_line_has_exactly_one_section(a in arb_lines()) {
            let all: Vec<Span> = a.all_spans();
            let total: usize = all.iter().map(|s| s.len()).sum();
            let distinct: BTreeSet<u16> = all.iter().flat_map(|s| s.first..=s.last).collect();
            prop_assert_eq!(total, distinct.len());
        }
    }
}
