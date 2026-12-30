//! The filter language behind every search box.
//!
//! ```text
//! status:down idle>90 site:HQ -role:uplink
//! (vlan:20 OR vlan:30) "conference room"
//! host:HQ-ASW* poe>15
//! ```
//!
//! Terms are joined with AND. A bare word searches everything a row shows.

use serde::Serialize;
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum FieldKind {
    Text,
    /// One of a fixed set of values.
    Choice,
    Number,
}

#[derive(Debug, Clone, Copy, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Field {
    pub name: &'static str,
    pub kind: FieldKind,
    pub help: &'static str,
    pub values: &'static [&'static str],
}

/// A row that can be filtered. Fields are addressed by their index in `FIELDS`,
/// so names are resolved once per query and not once per row.
pub trait Record {
    const FIELDS: &'static [Field];
    /// True when any value of the text or choice field satisfies `test`.
    fn text(&self, field: usize, test: &mut dyn FnMut(&str) -> bool) -> bool;
    fn number(&self, field: usize) -> Option<f64>;
    /// True when anything a bare word should search satisfies `test`.
    fn anything(&self, test: &mut dyn FnMut(&str) -> bool) -> bool;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct QueryError {
    pub message: String,
    /// Character range in the query that caused it.
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Op {
    Is,
    Not,
    Gt,
    Ge,
    Lt,
    Le,
}

#[derive(Debug, Clone, PartialEq)]
enum Pattern {
    Contains(String),
    Equals(String),
    /// Pieces between `*`; anchored at each end unless the query had a star there.
    Glob {
        parts: Vec<String>,
        open_start: bool,
        open_end: bool,
    },
}

#[derive(Debug, Clone, PartialEq)]
enum Expr {
    All(Vec<Expr>),
    Any(Vec<Expr>),
    Not(Box<Expr>),
    Text { field: usize, patterns: Vec<Pattern> },
    Number { field: usize, op: Op, value: f64 },
    Missing { field: usize },
    Anything(Pattern),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Query {
    expr: Expr,
}

// ───────────────────────────────── matching ─────────────────────────────────

fn contains(hay: &str, needle: &str) -> bool {
    find_ci(hay.as_bytes(), needle.as_bytes(), 0).is_some()
}

fn find_ci(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() {
        return Some(from);
    }
    let last = hay.len().checked_sub(needle.len())?;
    (from..=last).find(|&i| hay[i..i + needle.len()].eq_ignore_ascii_case(needle))
}

impl Pattern {
    fn new(value: &str, exact: bool) -> Self {
        if value.contains('*') {
            Self::Glob {
                parts: value.split('*').filter(|p| !p.is_empty()).map(String::from).collect(),
                open_start: value.starts_with('*'),
                open_end: value.ends_with('*'),
            }
        } else if exact {
            Self::Equals(value.to_string())
        } else {
            Self::Contains(value.to_string())
        }
    }

    fn matches(&self, text: &str) -> bool {
        match self {
            Self::Contains(n) => contains(text, n),
            Self::Equals(n) => text.eq_ignore_ascii_case(n),
            Self::Glob { parts, open_start, open_end } => {
                let hay = text.as_bytes();
                let mut at = 0;
                for (i, part) in parts.iter().enumerate() {
                    let p = part.as_bytes();
                    let last = i + 1 == parts.len();
                    if last && !open_end {
                        // The final piece must sit at the very end.
                        return hay.len() >= at + p.len()
                            && hay[hay.len() - p.len()..].eq_ignore_ascii_case(p)
                            && (i > 0 || *open_start || hay.len() == p.len());
                    }
                    match find_ci(hay, p, at) {
                        Some(found) if i > 0 || *open_start || found == 0 => at = found + p.len(),
                        _ => return false,
                    }
                }
                true
            }
        }
    }
}

fn eval<R: Record>(e: &Expr, row: &R) -> bool {
    match e {
        Expr::All(list) => list.iter().all(|x| eval(x, row)),
        Expr::Any(list) => list.iter().any(|x| eval(x, row)),
        Expr::Not(x) => !eval(x, row),
        Expr::Text { field, patterns } => {
            row.text(*field, &mut |t| patterns.iter().any(|p| p.matches(t)))
        }
        Expr::Number { field, op, value } => row.number(*field).is_some_and(|n| match op {
            Op::Is => (n - value).abs() < 1e-9,
            Op::Not => (n - value).abs() >= 1e-9,
            Op::Gt => n > *value,
            Op::Ge => n >= *value,
            Op::Lt => n < *value,
            Op::Le => n <= *value,
        }),
        Expr::Missing { field } => row.number(*field).is_none(),
        Expr::Anything(p) => row.anything(&mut |t| p.matches(t)),
    }
}

impl Query {
    pub fn matches<R: Record>(&self, row: &R) -> bool {
        eval(&self.expr, row)
    }

    pub fn is_empty(&self) -> bool {
        matches!(&self.expr, Expr::All(v) if v.is_empty())
    }

    pub fn parse<R: Record>(text: &str) -> Result<Self, QueryError> {
        let tokens = lex(text)?;
        let mut p = Parser { tokens: &tokens, at: 0, fields: R::FIELDS, end: text.chars().count() };
        let expr = p.any()?;
        match p.peek() {
            Some(t) => Err(t.error("This closing parenthesis has no opening one")),
            None => Ok(Self { expr }),
        }
    }
}

// ───────────────────────────────── parsing ──────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
enum Kind {
    Open,
    Close,
    Or,
    And,
    Not,
    /// `name`, operator, value
    Term(String, Op, String),
    Word(String),
}

#[derive(Debug, Clone, PartialEq)]
struct Token {
    kind: Kind,
    start: usize,
    end: usize,
}

impl Token {
    fn error(&self, message: impl Into<String>) -> QueryError {
        QueryError { message: message.into(), start: self.start, end: self.end }
    }
}

const MAX_LENGTH: usize = 2_000;
const MAX_DEPTH: usize = 32;

fn lex(text: &str) -> Result<Vec<Token>, QueryError> {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() > MAX_LENGTH {
        return Err(QueryError {
            message: format!("A filter can be at most {MAX_LENGTH} characters"),
            start: MAX_LENGTH,
            end: chars.len(),
        });
    }
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let start = i;
        match chars[i] {
            c if c.is_whitespace() => {
                i += 1;
                continue;
            }
            '(' => {
                i += 1;
                out.push(Token { kind: Kind::Open, start, end: i });
                continue;
            }
            ')' => {
                i += 1;
                out.push(Token { kind: Kind::Close, start, end: i });
                continue;
            }
            '-' if chars.get(i + 1).is_some_and(|c| !c.is_whitespace()) => {
                i += 1;
                out.push(Token { kind: Kind::Not, start, end: i });
                continue;
            }
            _ => {}
        }
        // A field name, if an operator follows it directly.
        let mut j = i;
        while j < chars.len() && (chars[j].is_alphanumeric() || chars[j] == '-' || chars[j] == '_')
        {
            j += 1;
        }
        let operator = match (chars.get(j), chars.get(j + 1)) {
            _ if j == i => None,
            (Some(':'), _) => Some((Op::Is, 1)),
            (Some('!'), Some('=')) => Some((Op::Not, 2)),
            (Some('>'), Some('=')) => Some((Op::Ge, 2)),
            (Some('<'), Some('=')) => Some((Op::Le, 2)),
            (Some('>'), _) => Some((Op::Gt, 1)),
            (Some('<'), _) => Some((Op::Lt, 1)),
            (Some('='), _) => Some((Op::Is, 1)),
            _ => None,
        };
        if let Some((mut op, width)) = operator {
            let name: String = chars[i..j].iter().collect();
            j += width;
            // `idle:>90` is accepted as well as `idle>90`.
            if op == Op::Is && width == 1 {
                let (o, w) = match (chars.get(j), chars.get(j + 1)) {
                    (Some('>'), Some('=')) => (Op::Ge, 2),
                    (Some('<'), Some('=')) => (Op::Le, 2),
                    (Some('>'), _) => (Op::Gt, 1),
                    (Some('<'), _) => (Op::Lt, 1),
                    _ => (Op::Is, 0),
                };
                (op, j) = (o, j + w);
            }
            let (value, end) = read_value(&chars, j)?;
            out.push(Token { kind: Kind::Term(name, op, value), start, end });
            i = end;
            continue;
        }
        let (value, end) = read_value(&chars, i)?;
        let quoted = chars[i] == '"';
        let kind = match value.as_str() {
            "OR" | "or" | "|" if !quoted => Kind::Or,
            "AND" | "and" if !quoted => Kind::And,
            "NOT" | "not" if !quoted => Kind::Not,
            _ => Kind::Word(value),
        };
        out.push(Token { kind, start, end });
        i = end;
    }
    Ok(out)
}

fn read_value(chars: &[char], mut i: usize) -> Result<(String, usize), QueryError> {
    let start = i;
    let mut value = String::new();
    while i < chars.len() {
        match chars[i] {
            '"' => {
                let open = i;
                i += 1;
                loop {
                    match chars.get(i) {
                        Some('"') => break,
                        Some(c) => value.push(*c),
                        None => {
                            return Err(QueryError {
                                message: "This quotation mark is never closed".into(),
                                start: open,
                                end: chars.len(),
                            });
                        }
                    }
                    i += 1;
                }
                i += 1;
            }
            c if c.is_whitespace() || c == ')' || c == '(' => break,
            c => {
                value.push(c);
                i += 1;
            }
        }
    }
    // Always make progress, whatever the input.
    Ok((value, i.max(start)))
}

struct Parser<'a> {
    tokens: &'a [Token],
    at: usize,
    fields: &'static [Field],
    end: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }

    fn any(&mut self) -> Result<Expr, QueryError> {
        self.any_at(0)
    }

    fn any_at(&mut self, depth: usize) -> Result<Expr, QueryError> {
        if depth > MAX_DEPTH {
            let (start, end) = self.peek().map_or((self.end, self.end), |t| (t.start, t.end));
            return Err(QueryError { message: "Too many nested parentheses".into(), start, end });
        }
        let mut list = vec![self.all(depth)?];
        while matches!(self.peek(), Some(Token { kind: Kind::Or, .. })) {
            self.at += 1;
            list.push(self.all(depth)?);
        }
        Ok(if list.len() == 1 { list.remove(0) } else { Expr::Any(list) })
    }

    fn all(&mut self, depth: usize) -> Result<Expr, QueryError> {
        let mut list = Vec::new();
        while let Some(t) = self.peek() {
            match t.kind {
                Kind::Or | Kind::Close => break,
                Kind::And => self.at += 1,
                _ => list.push(self.unary(depth)?),
            }
        }
        Ok(if list.len() == 1 { list.remove(0) } else { Expr::All(list) })
    }

    fn unary(&mut self, depth: usize) -> Result<Expr, QueryError> {
        let mut negate = false;
        while matches!(self.peek(), Some(Token { kind: Kind::Not, .. })) {
            negate = !negate;
            self.at += 1;
        }
        let Some(token) = self.peek().cloned() else {
            return Err(QueryError {
                message: "Something should follow “not”".into(),
                start: self.end.saturating_sub(1),
                end: self.end,
            });
        };
        self.at += 1;
        let expr = match &token.kind {
            Kind::Open => {
                let inner = self.any_at(depth + 1)?;
                match self.peek() {
                    Some(Token { kind: Kind::Close, .. }) => self.at += 1,
                    _ => return Err(token.error("This parenthesis is never closed")),
                }
                inner
            }
            Kind::Term(name, op, value) => self.term(&token, name, *op, value)?,
            Kind::Word(w) => Expr::Anything(Pattern::new(w, false)),
            Kind::Close | Kind::Or | Kind::And | Kind::Not => {
                return Err(token.error("A filter is missing here"));
            }
        };
        Ok(if negate { Expr::Not(Box::new(expr)) } else { expr })
    }

    fn term(&self, token: &Token, name: &str, op: Op, value: &str) -> Result<Expr, QueryError> {
        let Some(index) = self.fields.iter().position(|f| f.name.eq_ignore_ascii_case(name)) else {
            let hint = closest(name, self.fields.iter().map(|f| f.name))
                .map(|n| format!(". Did you mean “{n}”?"))
                .unwrap_or_default();
            return Err(token.error(format!("There is no field called “{name}”{hint}")));
        };
        let field = &self.fields[index];
        if value.is_empty() {
            return Err(token.error(format!("“{}” needs a value", field.name)));
        }
        match field.kind {
            FieldKind::Number => {
                if value.eq_ignore_ascii_case("unknown") || value.eq_ignore_ascii_case("none") {
                    let missing = Expr::Missing { field: index };
                    return Ok(if op == Op::Not { Expr::Not(Box::new(missing)) } else { missing });
                }
                // `vlan:20,30` means either.
                let numbers = value
                    .split(',')
                    .map(|v| v.trim().parse::<f64>().ok().filter(|n| n.is_finite()))
                    .collect::<Option<Vec<f64>>>()
                    .ok_or_else(|| {
                        token.error(format!(
                            "“{}” compares numbers, such as {}>30",
                            field.name, field.name
                        ))
                    })?;
                let mut list: Vec<Expr> = numbers
                    .into_iter()
                    .map(|value| Expr::Number { field: index, op, value })
                    .collect();
                Ok(match (list.len(), op) {
                    (1, _) => list.remove(0),
                    (_, Op::Not) => Expr::All(list),
                    _ => Expr::Any(list),
                })
            }
            kind => {
                if !matches!(op, Op::Is | Op::Not) {
                    return Err(token
                        .error(format!("“{}” is text, so use {}:value", field.name, field.name)));
                }
                let exact = kind == FieldKind::Choice;
                let mut patterns = Vec::new();
                for v in value.split(',').map(str::trim).filter(|v| !v.is_empty()) {
                    if exact
                        && !v.contains('*')
                        && !field.values.iter().any(|x| x.eq_ignore_ascii_case(v))
                    {
                        let options = field.values.join(", ");
                        return Err(token.error(format!("“{}” can be: {options}", field.name)));
                    }
                    patterns.push(Pattern::new(v, exact));
                }
                let expr = Expr::Text { field: index, patterns };
                Ok(if op == Op::Not { Expr::Not(Box::new(expr)) } else { expr })
            }
        }
    }
}

/// The nearest name within two edits.
fn closest<'a>(word: &str, names: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let word = word.to_ascii_lowercase();
    names
        .map(|n| (distance(&word, n), n))
        .filter(|(d, n)| *d <= 2 || n.starts_with(&word))
        .min_by_key(|(d, _)| *d)
        .map(|(_, n)| n)
}

fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = diagonal + usize::from(ca != *cb);
            diagonal = row[j + 1];
            row[j + 1] = cost.min(row[j] + 1).min(diagonal + 1);
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    struct Row {
        host: &'static str,
        status: &'static str,
        idle: Option<f64>,
        vlan: Option<f64>,
        note: &'static str,
    }
    impl Record for Row {
        const FIELDS: &'static [Field] = &[
            Field { name: "host", kind: FieldKind::Text, help: "", values: &[] },
            Field { name: "status", kind: FieldKind::Choice, help: "", values: &["up", "down"] },
            Field { name: "idle", kind: FieldKind::Number, help: "", values: &[] },
            Field { name: "vlan", kind: FieldKind::Number, help: "", values: &[] },
        ];
        fn text(&self, field: usize, test: &mut dyn FnMut(&str) -> bool) -> bool {
            test(if field == 0 { self.host } else { self.status })
        }
        fn number(&self, field: usize) -> Option<f64> {
            if field == 2 { self.idle } else { self.vlan }
        }
        fn anything(&self, test: &mut dyn FnMut(&str) -> bool) -> bool {
            test(self.host) || test(self.note)
        }
    }

    const ROWS: &[Row] = &[
        Row {
            host: "HQ-ASW01",
            status: "up",
            idle: Some(0.0),
            vlan: Some(20.0),
            note: "Conference Room 4",
        },
        Row {
            host: "HQ-ASW02",
            status: "down",
            idle: Some(120.0),
            vlan: Some(30.0),
            note: "old printer",
        },
        Row { host: "BR1-ASW01", status: "down", idle: None, vlan: None, note: "" },
    ];

    fn find(q: &str) -> Vec<&'static str> {
        let q = Query::parse::<Row>(q).unwrap_or_else(|e| panic!("{q}: {e:?}"));
        ROWS.iter().filter(|r| q.matches(*r)).map(|r| r.host).collect()
    }
    fn error(q: &str) -> QueryError {
        Query::parse::<Row>(q).unwrap_err()
    }

    #[test]
    fn terms_combine() {
        assert_eq!(find("").len(), 3);
        assert_eq!(find("status:down idle>90"), ["HQ-ASW02"]);
        assert_eq!(find("status:down idle:>90"), ["HQ-ASW02"]);
        assert_eq!(find("status:down -host:HQ"), ["BR1-ASW01"]);
        assert_eq!(find("vlan:20,30").len(), 2);
        assert_eq!(find("vlan:20 OR vlan:30").len(), 2);
        assert_eq!(find("(vlan:20 OR vlan:30) status:down"), ["HQ-ASW02"]);
        assert_eq!(find("\"conference room\""), ["HQ-ASW01"]);
        assert_eq!(find("PRINTER"), ["HQ-ASW02"]);
        assert_eq!(find("host!=HQ"), ["BR1-ASW01"]);
        assert_eq!(find("idle<=0"), ["HQ-ASW01"]);
        assert_eq!(find("not (status:up or host:br1)"), ["HQ-ASW02"]);
    }

    #[test]
    fn unknown_is_its_own_answer() {
        assert_eq!(find("idle:unknown"), ["BR1-ASW01"]);
        assert_eq!(find("idle!=unknown").len(), 2);
        assert_eq!(find("idle<1000").len(), 2, "unknown is not a small number");
    }

    #[test]
    fn wildcards_anchor() {
        assert_eq!(find("host:HQ-*").len(), 2);
        assert_eq!(find("host:*ASW01").len(), 2);
        assert_eq!(find("host:H*01"), ["HQ-ASW01"]);
        assert!(find("host:ASW*").is_empty());
        assert_eq!(find("host:*").len(), 3);
    }

    #[test]
    fn mistakes_are_explained_where_they_happen() {
        let e = error("status:down idel>90");
        assert!(e.message.contains("Did you mean “idle”"), "{e:?}");
        assert_eq!((e.start, e.end), (12, 19));
        assert!(error("status:sideways").message.contains("up, down"));
        assert!(error("idle:soon").message.contains("numbers"));
        assert!(error("host>3").message.contains("host:value"));
        assert!(error("(status:up").message.contains("never closed"));
        assert!(error("status:up)").message.contains("no opening"));
        assert!(error("\"abc").message.contains("quotation"));
        assert!(error("host:").message.contains("needs a value"));
        assert!(error("status:up not").message.contains("follow"));
        assert_eq!(find("-").len(), 3, "a lone dash is searched for as written");
        assert!(error(&"(".repeat(100)).message.contains("nested"));
    }

    proptest! {
        #[test]
        fn never_panics_and_errors_point_inside(q in "(?s)[ -~é]{0,80}") {
            match Query::parse::<Row>(&q) {
                Ok(q) => { for r in ROWS { q.matches(r); } }
                Err(e) => prop_assert!(e.start <= e.end && e.end <= q.chars().count()),
            }
        }

        #[test]
        fn negation_is_the_complement(q in "(status:(up|down)|idle>[0-9]{1,3}|host:[A-Z]{1,2}|vlan:20)") {
            let yes = find(&q).len();
            let no = find(&format!("-{q}")).len();
            prop_assert_eq!(yes + no, ROWS.len());
        }
    }
}
