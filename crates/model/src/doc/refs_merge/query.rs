//! The filter and the order of the people as a file keeps them: a query
//! such as ``SELECT * FROM `People$` WHERE `City` = 'Pokhara'``.

use super::*;

/// The most conditions that are read.
const MOST: usize = 64;

#[derive(Debug, PartialEq)]
enum Piece {
    /// In capitals.
    Word(String),
    Name(String),
    Text(String),
    Sign(String),
}

fn pieces(query: &str) -> Option<Vec<Piece>> {
    let mut out = Vec::new();
    let mut rest = query.trim();
    while let Some(c) = rest.chars().next() {
        let after = &rest[c.len_utf8()..];
        match c {
            '`' | '[' | '"' => {
                let close = if c == '[' { ']' } else { c };
                let (name, r) = after.split_once(close)?;
                out.push(Piece::Name(name.to_string()));
                rest = r;
            }
            '\'' => {
                let mut text = String::new();
                rest = after;
                loop {
                    let (part, r) = rest.split_once('\'')?;
                    text.push_str(part);
                    rest = r;
                    match rest.strip_prefix('\'') {
                        Some(r) => {
                            text.push('\'');
                            rest = r;
                        }
                        None => break,
                    }
                }
                out.push(Piece::Text(text));
            }
            '<' | '>' | '=' => {
                let two = matches!(rest.get(..2), Some("<=" | ">=" | "<>"));
                let n = if two { 2 } else { 1 };
                out.push(Piece::Sign(rest[..n].to_string()));
                rest = &rest[n..];
            }
            '(' | ')' | ',' | '*' | ';' => {
                out.push(Piece::Sign(c.to_string()));
                rest = after;
            }
            _ => {
                let end = |c: char| c.is_whitespace() || "`[]\"'<>=(),*;".contains(c);
                let n = rest.find(end).unwrap_or(rest.len()).max(c.len_utf8());
                out.push(Piece::Word(rest[..n].to_uppercase()));
                rest = &rest[n..];
            }
        }
        rest = rest.trim_start();
        if out.len() > MOST * 12 {
            return None;
        }
    }
    Some(out)
}

struct Reader {
    all: std::iter::Peekable<std::vec::IntoIter<Piece>>,
}

impl Reader {
    fn word(&mut self, word: &str) -> bool {
        let is = |p: &Piece| matches!(p, Piece::Word(w) if w == word);
        self.all.next_if(is).is_some()
    }

    fn sign(&mut self, sign: &str) -> bool {
        let is = |p: &Piece| matches!(p, Piece::Sign(s) if s == sign);
        self.all.next_if(is).is_some()
    }

    fn name(&mut self) -> Option<String> {
        match self.all.next()? {
            Piece::Name(n) | Piece::Word(n) => Some(n),
            _ => None,
        }
    }

    fn condition(&mut self) -> Option<MergeFilter> {
        let column = self.name()?;
        let made = |test, value: String, number| MergeFilter {
            column: column.clone(),
            test,
            value,
            number,
            or: false,
        };
        if self.word("IS") {
            let not = self.word("NOT");
            let test = if not {
                MergeTest::Filled
            } else {
                MergeTest::Empty
            };
            return self.word("NULL").then(|| made(test, String::new(), false));
        }
        let not = self.word("NOT");
        if self.word("LIKE") {
            let Piece::Text(value) = self.all.next()? else {
                return None;
            };
            let inside = value.strip_prefix('%')?.strip_suffix('%')?;
            let test = if not {
                MergeTest::Lacks
            } else {
                MergeTest::Contains
            };
            return Some(made(test, inside.to_string(), false));
        }
        if not {
            return None;
        }
        let Piece::Sign(sign) = self.all.next()? else {
            return None;
        };
        let test = match sign.as_str() {
            "=" => MergeTest::Is,
            "<>" => MergeTest::IsNot,
            "<" => MergeTest::Less,
            ">" => MergeTest::More,
            "<=" => MergeTest::AtMost,
            ">=" => MergeTest::AtLeast,
            _ => return None,
        };
        let (value, number) = match self.all.next()? {
            Piece::Text(t) => (t, false),
            Piece::Word(n) => (n, true),
            _ => return None,
        };
        Some(match (test, value.is_empty()) {
            (MergeTest::Is, true) => made(MergeTest::Empty, value, false),
            (MergeTest::IsNot, true) => made(MergeTest::Filled, value, false),
            _ => made(test, value, number),
        })
    }

    fn brackets(&mut self, sign: &str) -> bool {
        let mut any = false;
        while self.sign(sign) {
            any = true;
        }
        any
    }

    /// The word that joins the next condition: whether it is "or".
    fn joint(&mut self) -> Option<bool> {
        if self.word("AND") {
            return Some(false);
        }
        self.word("OR").then_some(true)
    }

    fn filters(&mut self) -> Option<Vec<MergeFilter>> {
        let mut out: Vec<MergeFilter> = Vec::new();
        let mut grouped = false;
        let mut or = false;
        loop {
            grouped |= self.brackets("(");
            out.push(MergeFilter {
                or,
                ..self.condition()?
            });
            grouped |= self.brackets(")");
            match self.joint() {
                Some(joint) if out.len() < MOST => or = joint,
                Some(_) => return None,
                None => break,
            }
        }
        // Brackets around parts change nothing when all are joined alike.
        let joints = || out.iter().skip(1).map(|f| f.or);
        let mixed = joints().any(|or| or) && joints().any(|or| !or);
        (!grouped || !mixed).then_some(out)
    }
}

fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

fn named(column: &str) -> String {
    format!("`{}`", column.replace('`', ""))
}

impl MergeFilter {
    fn text(&self) -> String {
        let name = named(&self.column);
        let value = self.value.trim();
        let plain = self.number && super::values::number(value).is_some();
        let shown = match plain {
            true => value.replace(',', ""),
            false => quoted(value),
        };
        match self.test {
            MergeTest::Is => format!("{name} = {shown}"),
            MergeTest::IsNot => format!("{name} <> {shown}"),
            MergeTest::Less => format!("{name} < {shown}"),
            MergeTest::More => format!("{name} > {shown}"),
            MergeTest::AtMost => format!("{name} <= {shown}"),
            MergeTest::AtLeast => format!("{name} >= {shown}"),
            MergeTest::Empty => format!("{name} IS NULL"),
            MergeTest::Filled => format!("{name} IS NOT NULL"),
            MergeTest::Contains => format!("{name} LIKE {}", quoted(&format!("%{value}%"))),
            MergeTest::Lacks => format!("{name} NOT LIKE {}", quoted(&format!("%{value}%"))),
        }
    }
}

impl MailMerge {
    /// The filter and order as a query on `table`, which is written as it
    /// is in the query.
    pub fn query(&self, table: &str) -> String {
        let mut out = format!("SELECT * FROM {table}");
        for (i, f) in self.filters.iter().enumerate() {
            let joint = match (i, f.or) {
                (0, _) => "WHERE",
                (_, true) => "OR",
                _ => "AND",
            };
            out.push_str(&format!(" {joint} {}", f.text()));
        }
        for (i, (column, down)) in self.sort.iter().enumerate() {
            let joint = if i == 0 { " ORDER BY" } else { "," };
            let way = if *down { "DESC" } else { "ASC" };
            out.push_str(&format!("{joint} {} {way}", named(column)));
        }
        out
    }

    /// Takes the filter and order from a query. What we do not understand
    /// is kept as it is, and then nobody is left out.
    pub fn read_query(&mut self, query: &str) {
        (self.filters, self.sort, self.other_query) = (Vec::new(), Vec::new(), None);
        match read(query) {
            Some((filters, sort)) => (self.filters, self.sort) = (filters, sort),
            None => self.other_query = Some(query.to_string()),
        }
    }
}

type Read = (Vec<MergeFilter>, Vec<(String, bool)>);

fn read(query: &str) -> Option<Read> {
    // The name of a table can be a path without quotes: what is between
    // FROM and the next word that we know does not matter.
    let upper = query.to_ascii_uppercase();
    let from = upper.find(" FROM ").map(|i| i + 6)?;
    if upper[..from].split_whitespace().collect::<Vec<_>>() != ["SELECT", "*", "FROM"] {
        return None;
    }
    let mut end = query.len();
    let mut quote = None;
    for (i, c) in query[from..].char_indices() {
        match (quote, c) {
            (Some(q), c) if q == c => quote = None,
            (None, '`' | '\'' | '"') => quote = Some(c),
            (None, c) if c.is_whitespace() => {
                // Whole words: a folder can be called "my order".
                let mut next = upper[from + i..].split_whitespace();
                let ends = match next.next() {
                    Some("ORDER") => next.next() == Some("BY"),
                    Some(word) => word == "WHERE" || word.starts_with("WHERE("),
                    None => false,
                };
                if ends {
                    end = from + i;
                    break;
                }
            }
            _ => {}
        }
    }
    let mut r = Reader {
        all: pieces(&query[end..])?.into_iter().peekable(),
    };
    let filters = match r.word("WHERE") {
        true => r.filters()?,
        false => Vec::new(),
    };
    let mut sort = Vec::new();
    if r.word("ORDER") {
        if !r.word("BY") {
            return None;
        }
        loop {
            let name = r.name()?;
            let down = r.word("DESC");
            if !down {
                r.word("ASC");
            }
            sort.push((name, down));
            if !r.sign(",") || sort.len() >= MOST {
                break;
            }
        }
    }
    r.sign(";");
    r.all.next().is_none().then_some((filters, sort))
}
