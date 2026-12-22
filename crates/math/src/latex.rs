//! Equations in LaTeX, as pasted from papers and web pages.

use crate::linear::{fenced, one_sign, sign};
use crate::symbols::*;
use crate::tree::*;

const MAX_DEPTH: usize = 60;

/// Builds an equation from LaTeX, with or without `$` or `\[ \]` around it.
/// What is not known stays as its text.
pub fn from_latex(text: &str) -> Row {
    let mut text = text.trim();
    for (start, end) in [("$$", "$$"), ("$", "$"), ("\\[", "\\]"), ("\\(", "\\)")] {
        if let Some(inner) = text.strip_prefix(start).and_then(|t| t.strip_suffix(end)) {
            text = inner;
            break;
        }
    }
    let mut p = Parser {
        words: split(text),
        at: 0,
        depth: 0,
        look: Look::default(),
    };
    let mut out = Vec::new();
    while p.at < p.words.len() {
        let before = p.at;
        out.extend(p.row(&[]));
        if p.at == before || p.at < p.words.len() {
            p.at += 1;
        }
    }
    tidy(&mut out);
    out
}

/// Whether pasted text looks like LaTeX rather than words.
pub fn is_latex(text: &str) -> bool {
    let t = text.trim();
    let has_name = t.match_indices('\\').any(|(i, _)| {
        let name: String = t[i + 1..]
            .chars()
            .take_while(char::is_ascii_alphabetic)
            .collect();
        symbol(&name).is_some()
            || is_function(&name)
            || [
                "frac", "sqrt", "begin", "left", "mathrm", "mathbb", "mathbf", "text", "vec",
                "hat", "overline",
            ]
            .contains(&name.as_str())
    });
    let is_wrapped = t.len() > 2 && t.starts_with('$') && t.ends_with('$');
    has_name || is_wrapped || (t.contains("^{") || t.contains("_{")) && t.contains('}')
}

#[derive(Clone, Debug, PartialEq)]
enum Word {
    /// `\name`, or a backslash with one sign.
    Name(String),
    Open,
    Close,
    Sign(char),
    Space,
}

fn split(text: &str) -> Vec<Word> {
    let mut out = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        out.push(match c {
            '\\' => {
                let mut name = String::new();
                while let Some(n) = chars.next_if(char::is_ascii_alphabetic) {
                    name.push(n);
                }
                if name.is_empty() {
                    name.extend(chars.next());
                }
                Word::Name(name)
            }
            '%' => {
                while chars.next_if(|c| *c != '\n').is_some() {}
                continue;
            }
            '{' => Word::Open,
            '}' => Word::Close,
            c if c.is_whitespace() => Word::Space,
            c => Word::Sign(c),
        });
    }
    out
}

struct Parser {
    words: Vec<Word>,
    at: usize,
    depth: usize,
    look: Look,
}

impl Parser {
    fn peek(&self) -> Option<&Word> {
        self.words.get(self.at)
    }

    fn skip(&mut self) {
        while self.peek() == Some(&Word::Space) {
            self.at += 1;
        }
    }

    fn eat(&mut self, w: &Word) -> bool {
        self.skip();
        let is_it = self.peek() == Some(w);
        self.at += usize::from(is_it);
        is_it
    }

    fn is_at(&self, ends: &[Word]) -> bool {
        self.peek()
            .is_none_or(|w| ends.contains(w) || *w == Word::Close)
    }

    fn node(&self, text: impl Into<String>) -> Node {
        Kind::Text(Text {
            text: text.into(),
            look: self.look,
        })
        .into()
    }

    /// Reads until one of `ends` or a closing brace.
    fn row(&mut self, ends: &[Word]) -> Row {
        let mut out: Row = Vec::new();
        while !self.is_at(ends) {
            if self.eat(&Word::Name("over".into())) {
                let den = self.row(ends);
                let num = std::mem::take(&mut out);
                out.push(
                    Kind::Fraction {
                        line: FractionLine::Bar,
                        num,
                        den,
                    }
                    .into(),
                );
                break;
            }
            if self.is_at(ends) {
                break;
            }
            let before = self.at;
            let base = self.atom(ends);
            let made = self.scripts(base, ends);
            out.extend(made);
            if self.at == before {
                self.at += 1;
            }
        }
        out
    }

    /// The argument of a name: a group or one sign.
    fn argument(&mut self) -> Row {
        self.skip();
        if self.eat(&Word::Open) {
            let row = self.nested(|p| p.row(&[]));
            self.eat(&Word::Close);
            return row;
        }
        match self.peek() {
            Some(Word::Sign(c)) => {
                let c = *c;
                self.at += 1;
                vec![self.node(plain(c))]
            }
            Some(Word::Name(_)) => self.atom(&[]),
            _ => Vec::new(),
        }
    }

    fn nested(&mut self, read: impl FnOnce(&mut Self) -> Row) -> Row {
        if self.depth >= MAX_DEPTH {
            // Too deep to be meant: leaves the inside out.
            let mut open = 1;
            while let Some(w) = self.peek() {
                match w {
                    Word::Open => open += 1,
                    Word::Close => open -= 1,
                    _ => {}
                }
                if open == 0 {
                    break;
                }
                self.at += 1;
            }
            return Vec::new();
        }
        self.depth += 1;
        let row = read(self);
        self.depth -= 1;
        row
    }

    fn scripts(&mut self, base: Row, ends: &[Word]) -> Row {
        let (mut sub, mut sup) = (None::<Row>, None::<Row>);
        let mut limits = None;
        loop {
            let from = self.at;
            self.skip();
            match self.peek() {
                Some(Word::Sign('_')) if sub.is_none() => {
                    self.at += 1;
                    sub = Some(self.argument());
                }
                Some(Word::Sign('^')) if sup.is_none() => {
                    self.at += 1;
                    sup = Some(self.argument());
                }
                Some(Word::Sign('\'')) => {
                    self.at += 1;
                    let mut row = sup.take().unwrap_or_default();
                    row.push(Node::text('′'));
                    tidy(&mut row);
                    sup = Some(row);
                    // More primes and a script may follow.
                    if self.peek() == Some(&Word::Sign('^')) {
                        self.at += 1;
                        let more = self.argument();
                        sup.get_or_insert_default().extend(more);
                    }
                }
                Some(Word::Name(n)) if n == "limits" || n == "nolimits" => {
                    limits = Some(n == "limits");
                    self.at += 1;
                }
                _ => {
                    self.at = from;
                    break;
                }
            }
        }
        if let Some(op) = one_sign(&base).filter(|c| is_nary(*c)) {
            let limits = limits.unwrap_or(!crate::omml::is_integral(op));
            let body = self.body(ends, false);
            return vec![
                Kind::Nary {
                    op,
                    limits,
                    sub,
                    sup,
                    body,
                }
                .into(),
            ];
        }
        let name = match base.as_slice() {
            [n] => n
                .as_text()
                .filter(|t| t.look.style == Some(Style::Plain) && is_function(&t.text)),
            _ => None,
        };
        if let Some(name) = name.map(|t| t.text.clone()) {
            let mut named = base;
            if (has_limits(&name) || limits == Some(true)) && sub.is_some() {
                let limit = sub.take().unwrap_or_default();
                named = vec![
                    Kind::Limit {
                        upper: false,
                        base: named,
                        limit,
                    }
                    .into(),
                ];
            }
            if sub.is_some() || sup.is_some() {
                named = vec![
                    Kind::Script {
                        base: named,
                        sub,
                        sup,
                    }
                    .into(),
                ];
            }
            let body = self.body(ends, true);
            return vec![Kind::Function { name: named, body }.into()];
        }
        if let [
            Node {
                kind: Kind::Group { over, .. },
                ..
            },
        ] = base.as_slice()
            && (sub.is_some() || sup.is_some())
        {
            // The words at a brace.
            let upper = *over;
            let limit = if upper { sup.or(sub) } else { sub.or(sup) };
            return vec![
                Kind::Limit {
                    upper,
                    base,
                    limit: limit.unwrap_or_default(),
                }
                .into(),
            ];
        }
        if base.is_empty() && sub.is_some() && sup.is_some() && !self.is_at(ends) {
            let base = self.atom(ends);
            let (sub, sup) = (sub.unwrap_or_default(), sup.unwrap_or_default());
            return vec![Kind::Before { sub, sup, base }.into()];
        }
        if sub.is_some() || sup.is_some() {
            return vec![Kind::Script { base, sub, sup }.into()];
        }
        base
    }

    /// What a sum or a function is of: up to the next plus or relation, or for
    /// a function to the next one.
    fn body(&mut self, ends: &[Word], of_function: bool) -> Row {
        let mut out = Vec::new();
        self.skip();
        while !self.is_at(ends) {
            let stops = match self.peek() {
                Some(Word::Sign(c)) => {
                    is_operator(plain(*c)) && *c != '|' && !out.is_empty() || *c == '&'
                }
                Some(Word::Name(n)) => {
                    matches!(
                        n.as_str(),
                        "\\" | "right" | "over" | "middle" | "," | "quad" | "qquad"
                    ) || of_function && !out.is_empty() && is_function(n)
                        || symbol(n).is_some_and(|c| is_operator(c) && !matches!(c, '×' | '⋅'))
                            && !out.is_empty()
                }
                _ => false,
            };
            if stops {
                break;
            }
            let before = self.at;
            let base = self.atom(ends);
            let made = self.nested(|p| p.scripts(base, ends));
            out.extend(made);
            if self.at == before {
                break;
            }
            self.skip();
        }
        out
    }

    fn atom(&mut self, ends: &[Word]) -> Row {
        self.skip();
        let Some(word) = self.peek().cloned() else {
            return Vec::new();
        };
        match word {
            Word::Close | Word::Space => Vec::new(),
            Word::Open => {
                self.at += 1;
                let row = self.nested(|p| p.row(&[]));
                self.eat(&Word::Close);
                row
            }
            Word::Sign('_' | '^') => Vec::new(),
            Word::Sign('~') => {
                self.at += 1;
                vec![sign('\u{A0}')]
            }
            Word::Sign(c) if c.is_ascii_digit() => {
                let mut text = String::new();
                while let Some(Word::Sign(c)) = self.peek()
                    && (c.is_ascii_digit() || *c == '.')
                {
                    text.push(*c);
                    self.at += 1;
                }
                vec![self.node(text)]
            }
            Word::Sign(c) => {
                self.at += 1;
                self.bracketed(c, ends)
                    .unwrap_or_else(|| vec![self.node(plain(c))])
            }
            Word::Name(name) => {
                self.at += 1;
                self.nested(|p| p.named(&name, ends))
            }
        }
    }

    /// Plain brackets that close again grow with what is in them, as Office
    /// has them.
    fn bracketed(&mut self, open: char, ends: &[Word]) -> Option<Row> {
        if !matches!(open, '(' | '[') || self.depth >= MAX_DEPTH {
            return None;
        }
        let from = self.at;
        let stops = [ends, &[Word::Sign(')'), Word::Sign(']')]].concat();
        let row = self.nested(|p| p.row(&stops));
        if let Some(Word::Sign(c @ (')' | ']'))) = self.peek() {
            let close = Some(*c);
            self.at += 1;
            return Some(vec![fenced(Some(open), close, row)]);
        }
        self.at = from;
        None
    }

    fn with_look(&mut self, change: impl FnOnce(&mut Look)) -> Row {
        let before = self.look;
        change(&mut self.look);
        let row = self.argument();
        self.look = before;
        row
    }

    /// The text of a group, spaces included.
    fn words(&mut self) -> String {
        let mut out = String::new();
        if !self.eat(&Word::Open) {
            return out;
        }
        let mut open = 1;
        while let Some(w) = self.peek().cloned() {
            self.at += 1;
            match w {
                Word::Open => open += 1,
                Word::Close => {
                    open -= 1;
                    if open == 0 {
                        break;
                    }
                }
                Word::Space => out.push(' '),
                Word::Sign(c) => out.push(c),
                Word::Name(n) => out.push_str(&symbol(&n).map_or(n, String::from)),
            }
        }
        out
    }

    fn bracket(&mut self) -> Option<char> {
        self.skip();
        let word = self.peek().cloned()?;
        self.at += 1;
        match word {
            Word::Sign('.') => None,
            Word::Sign('<') => Some('⟨'),
            Word::Sign('>') => Some('⟩'),
            Word::Sign(c) => Some(c),
            Word::Name(n) => match n.as_str() {
                "{" => Some('{'),
                "}" => Some('}'),
                "|" => Some('‖'),
                "lvert" | "rvert" => Some('|'),
                "lVert" | "rVert" => Some('‖'),
                n => symbol(n),
            },
            _ => None,
        }
    }

    fn named(&mut self, name: &str, ends: &[Word]) -> Row {
        let fraction = |line, num, den| Node::from(Kind::Fraction { line, num, den });
        let accent = |p: &mut Self, mark| {
            vec![
                Kind::Accent {
                    mark,
                    base: p.argument(),
                }
                .into(),
            ]
        };
        match name {
            "frac" | "dfrac" | "tfrac" | "cfrac" => {
                let (num, den) = (self.argument(), self.argument());
                vec![fraction(FractionLine::Bar, num, den)]
            }
            "binom" | "dbinom" | "tbinom" => {
                let (num, den) = (self.argument(), self.argument());
                vec![fenced(
                    Some('('),
                    Some(')'),
                    vec![fraction(FractionLine::None, num, den)],
                )]
            }
            "genfrac" => {
                let sides = [self.argument(), self.argument()];
                let [open, close] = sides.map(|r| one_sign(&r));
                let rule = self.argument();
                self.argument();
                let is_bare = matches!(rule.first().and_then(Node::as_text), Some(t) if t.text.starts_with('0'));
                let line = if is_bare {
                    FractionLine::None
                } else {
                    FractionLine::Bar
                };
                let (num, den) = (self.argument(), self.argument());
                let made = fraction(line, num, den);
                vec![if open.or(close).is_some() {
                    fenced(open, close, vec![made])
                } else {
                    made
                }]
            }
            "sqrt" => {
                self.skip();
                let degree = (self.peek() == Some(&Word::Sign('['))).then(|| {
                    self.at += 1;
                    let row = self.row(&[Word::Sign(']')]);
                    self.eat(&Word::Sign(']'));
                    row
                });
                vec![
                    Kind::Root {
                        degree,
                        body: self.argument(),
                    }
                    .into(),
                ]
            }
            "left" => {
                let open = self.bracket();
                let right = Word::Name("right".into());
                let middle = Word::Name("middle".into());
                let mut items = Vec::new();
                let mut separator = Some('|');
                loop {
                    items.push(self.row(&[right.clone(), middle.clone()]));
                    if !self.eat(&middle) {
                        break;
                    }
                    separator = self.bracket();
                }
                let close = if self.eat(&right) {
                    self.bracket()
                } else {
                    None
                };
                vec![
                    Kind::Fenced {
                        open,
                        close,
                        separator,
                        grows: true,
                        items,
                    }
                    .into(),
                ]
            }
            "big" | "Big" | "bigg" | "Bigg" | "bigl" | "bigr" | "Bigl" | "Bigr" | "biggl"
            | "biggr" | "Biggl" | "Biggr" | "displaystyle" | "textstyle" | "scriptstyle"
            | "limits" | "nolimits" | "nonumber" | "notag" | "right" | "middle" => Vec::new(),
            "text" | "textrm" | "mbox" | "textnormal" | "textit" | "textbf" => {
                let words = self.words();
                vec![Node::words(words)]
            }
            "label" | "tag" => {
                self.words();
                Vec::new()
            }
            "mathrm" | "rm" | "operatorname" => {
                let row = self.with_look(|l| l.style = Some(Style::Plain));
                let mut row = row;
                tidy(&mut row);
                row
            }
            "mathbf" | "bf" => self.with_look(|l| l.style = Some(Style::Bold)),
            "boldsymbol" | "bm" => self.with_look(|l| l.style = Some(Style::BoldItalic)),
            "mathit" => self.with_look(|l| l.style = Some(Style::Italic)),
            "mathbb" => self.with_look(|l| l.script = Script::DoubleStruck),
            "mathcal" | "mathscr" => self.with_look(|l| l.script = Script::Script),
            "mathfrak" => self.with_look(|l| l.script = Script::Fraktur),
            "mathsf" => self.with_look(|l| l.script = Script::SansSerif),
            "mathtt" => self.with_look(|l| l.script = Script::Monospace),
            "hat" | "widehat" => accent(self, '\u{302}'),
            "tilde" | "widetilde" => accent(self, '\u{303}'),
            "bar" => accent(self, '\u{305}'),
            "vec" | "overrightarrow" => accent(self, '\u{20D7}'),
            "overleftarrow" => accent(self, '\u{20D6}'),
            "dot" => accent(self, '\u{307}'),
            "ddot" => accent(self, '\u{308}'),
            "dddot" => accent(self, '\u{20DB}'),
            "acute" => accent(self, '\u{301}'),
            "grave" => accent(self, '\u{300}'),
            "breve" => accent(self, '\u{306}'),
            "check" => accent(self, '\u{30C}'),
            "overline" => vec![
                Kind::Bar {
                    over: true,
                    base: self.argument(),
                }
                .into(),
            ],
            "underline" => vec![
                Kind::Bar {
                    over: false,
                    base: self.argument(),
                }
                .into(),
            ],
            "overbrace" => vec![
                Kind::Group {
                    mark: '⏞',
                    over: true,
                    base: self.argument(),
                }
                .into(),
            ],
            "underbrace" => vec![
                Kind::Group {
                    mark: '⏟',
                    over: false,
                    base: self.argument(),
                }
                .into(),
            ],
            "overset" | "stackrel" | "underset" => {
                let (limit, base) = (self.argument(), self.argument());
                vec![
                    Kind::Limit {
                        upper: name != "underset",
                        base,
                        limit,
                    }
                    .into(),
                ]
            }
            "boxed" => {
                let base = self.argument();
                vec![
                    Kind::Boxed {
                        hidden: [false; 4],
                        strikes: [false; 4],
                        base,
                    }
                    .into(),
                ]
            }
            "phantom" => {
                let base = self.argument();
                vec![
                    Kind::Phantom {
                        shown: false,
                        none: [false; 3],
                        base,
                    }
                    .into(),
                ]
            }
            "begin" => self.environment(),
            "end" => {
                self.words();
                Vec::new()
            }
            "not" => {
                let mut row = self.atom(ends);
                if let Some(c) = one_sign(&row) {
                    let not = match c {
                        '=' => "≠".to_string(),
                        '∈' => "∉".to_string(),
                        '⊂' => "⊄".to_string(),
                        '≡' => "≢".to_string(),
                        c => format!("{c}\u{338}"),
                    };
                    row = vec![self.node(not)];
                }
                row
            }
            "," | "thinspace" => vec![sign('\u{2009}')],
            ":" | ">" => vec![sign('\u{205F}')],
            ";" => vec![sign('\u{2005}')],
            " " | "\n" => vec![sign(' ')],
            "!" => Vec::new(),
            "quad" => vec![sign('\u{2003}')],
            "qquad" => vec![sign('\u{2003}'), sign('\u{2003}')],
            "|" => vec![sign('‖')],
            "\\" => vec![],
            "lvert" | "rvert" => vec![sign('|')],
            "lVert" | "rVert" => vec![sign('‖')],
            _ if is_function(name) => {
                let look = Look {
                    style: Some(Style::Plain),
                    ..Look::default()
                };
                vec![
                    Kind::Text(Text {
                        text: name.into(),
                        look,
                    })
                    .into(),
                ]
            }
            _ => match symbol(name) {
                Some(c) => vec![self.node(c)],
                None if name.chars().count() == 1
                    && !name.starts_with(|c: char| c.is_ascii_alphabetic()) =>
                {
                    vec![self.node(name)]
                }
                None => vec![Node::words(format!("\\{name}"))],
            },
        }
    }

    fn environment(&mut self) -> Row {
        let name = self.words();
        let kind = name.trim_end_matches('*');
        let mut columns = Vec::new();
        if matches!(kind, "array" | "alignedat" | "alignat") {
            for c in self.words().chars() {
                match c {
                    'l' => columns.push(Align::Left),
                    'c' => columns.push(Align::Center),
                    'r' => columns.push(Align::Right),
                    _ => {}
                }
            }
        }
        let ends = [
            Word::Sign('&'),
            Word::Name("\\".into()),
            Word::Name("end".into()),
        ];
        let mut rows: Vec<Vec<Row>> = vec![Vec::new()];
        loop {
            let cell = self.row(&ends);
            if let Some(row) = rows.last_mut() {
                row.push(cell);
            }
            match self.peek() {
                Some(Word::Sign('&')) => self.at += 1,
                Some(Word::Name(n)) if n == "\\" => {
                    self.at += 1;
                    rows.push(Vec::new());
                }
                Some(Word::Name(_)) => {
                    self.at += 1;
                    self.words();
                    break;
                }
                // A brace too many.
                Some(Word::Close) => self.at += 1,
                _ => break,
            }
        }
        // The last line often ends with \\ too.
        if rows.len() > 1 && rows.last().is_some_and(|r| r.iter().all(Vec::is_empty)) {
            rows.pop();
        }
        if matches!(
            kind,
            "aligned"
                | "align"
                | "split"
                | "gathered"
                | "gather"
                | "equation"
                | "eqnarray"
                | "alignat"
                | "alignedat"
                | "multline"
        ) {
            let line = |cells: Vec<Row>| {
                let mut out = Vec::new();
                for (i, cell) in cells.into_iter().enumerate() {
                    if i > 0 {
                        out.push(sign('&'));
                    }
                    out.extend(cell);
                }
                out
            };
            let mut lines: Vec<Row> = rows.into_iter().map(line).collect();
            if lines.len() == 1 {
                return lines.pop().unwrap_or_default();
            }
            return vec![Kind::Lines(lines).into()];
        }
        let count = rows.iter().map(Vec::len).max().unwrap_or(1);
        for r in &mut rows {
            r.resize(count, Vec::new());
        }
        columns.resize(
            count,
            if kind == "cases" {
                Align::Left
            } else {
                Align::Center
            },
        );
        let matrix = Kind::Matrix { columns, rows }.into();
        let (open, close) = match kind {
            "pmatrix" => ('(', Some(')')),
            "bmatrix" => ('[', Some(']')),
            "Bmatrix" => ('{', Some('}')),
            "vmatrix" => ('|', Some('|')),
            "Vmatrix" => ('‖', Some('‖')),
            "cases" => ('{', None),
            _ => return vec![matrix],
        };
        vec![fenced(Some(open), close, vec![matrix])]
    }
}

/// Signs as an equation has them.
fn plain(c: char) -> char {
    match c {
        '-' => '-',
        '*' => '∗',
        c => c,
    }
}

/// The equation in LaTeX (with the names of `amsmath`).
pub fn to_latex(row: &Row) -> String {
    let mut out = String::new();
    write_row(&mut out, row);
    out.trim().to_string()
}

fn write_row(out: &mut String, row: &Row) {
    for n in row {
        write_node(out, n);
    }
}

fn group(out: &mut String, row: &Row) {
    out.push('{');
    write_row(out, row);
    out.push('}');
}

fn write_sign(out: &mut String, c: char) {
    match c {
        '−' => out.push('-'),
        '∗' => out.push('*'),
        '′' => out.push_str("\\prime "),
        '{' | '}' | '%' | '$' | '#' | '_' => out.extend(['\\', c]),
        '\\' => out.push_str("\\backslash "),
        '^' => out.push_str("\\hat{}"),
        '‖' => out.push_str("\\|"),
        '\u{A0}' => out.push('~'),
        '\u{2009}' => out.push_str("\\,"),
        '\u{205F}' => out.push_str("\\:"),
        '\u{2005}' => out.push_str("\\;"),
        '\u{2003}' => out.push_str("\\quad "),
        '|' | '[' | ']' => out.push(c),
        c if !c.is_ascii() && name_of(c).is_some() => {
            out.push('\\');
            out.push_str(name_of(c).unwrap_or_default());
            out.push(' ');
        }
        c => out.push(c),
    }
}

fn write_bracket(out: &mut String, side: &str, c: Option<char>) {
    out.push_str(side);
    match c {
        None => out.push('.'),
        Some(c) => write_sign(out, c),
    }
}

/// In braces where a sign in it would end it.
fn write_body(out: &mut String, body: &Row) {
    let ends = |n: &Node| matches!(n.as_text(), Some(t) if !t.look.words && t.text.chars().any(is_operator));
    if body.iter().any(ends) {
        group(out, body);
    } else {
        write_row(out, body);
    }
}

/// The name of a function with what stands at it.
fn write_name(out: &mut String, name: &Row) {
    match name.as_slice() {
        [n] => match &n.kind {
            Kind::Text(t) if is_function(&t.text) => {
                out.push('\\');
                out.push_str(&t.text);
                out.push(' ');
            }
            Kind::Text(t) if !t.look.words => {
                out.push_str("\\operatorname{");
                t.text.chars().for_each(|c| write_sign(out, c));
                out.push('}');
            }
            Kind::Script { base, sub, sup } => {
                write_name(out, base);
                write_scripts(out, sub.as_ref(), sup.as_ref());
            }
            Kind::Limit {
                upper: false,
                base,
                limit,
            } if matches!(base.as_slice(), [n] if n.as_text().is_some_and(|t| has_limits(&t.text))) =>
            {
                write_name(out, base);
                write_scripts(out, Some(limit), None);
            }
            _ => write_row(out, name),
        },
        _ => write_row(out, name),
    }
}

fn write_node(out: &mut String, n: &Node) {
    let command = |out: &mut String, name: &str, row: &Row| {
        out.push('\\');
        out.push_str(name);
        group(out, row);
    };
    match &n.kind {
        Kind::Text(t) if t.look.words => {
            out.push_str("\\text{");
            out.push_str(&t.text);
            out.push('}');
        }
        Kind::Text(t) => {
            let look = t.look;
            if is_function(&t.text) && look.style == Some(Style::Plain) {
                out.push('\\');
                out.push_str(&t.text);
                out.push(' ');
                return;
            }
            let name = match (look.script, look.style) {
                (Script::DoubleStruck, _) => "\\mathbb{",
                (Script::Script, _) => "\\mathcal{",
                (Script::Fraktur, _) => "\\mathfrak{",
                (Script::SansSerif, _) => "\\mathsf{",
                (Script::Monospace, _) => "\\mathtt{",
                (_, Some(Style::Plain)) if t.text.chars().any(char::is_alphabetic) => "\\mathrm{",
                (_, Some(Style::Bold)) => "\\mathbf{",
                (_, Some(Style::BoldItalic)) => "\\boldsymbol{",
                _ => "",
            };
            out.push_str(name);
            for c in t.text.chars() {
                write_sign(out, c);
            }
            if !name.is_empty() {
                out.push('}');
            }
        }
        Kind::Fraction { line, num, den } => match line {
            FractionLine::Bar => {
                out.push_str("\\frac");
                group(out, num);
                group(out, den);
            }
            FractionLine::None => {
                out.push_str("\\genfrac{}{}{0pt}{}");
                group(out, num);
                group(out, den);
            }
            _ => {
                group(out, num);
                out.push('/');
                group(out, den);
            }
        },
        Kind::Script { base, sub, sup } => {
            match one_sign(base) {
                Some(_) => write_row(out, base),
                None => group(out, base),
            }
            write_scripts(out, sub.as_ref(), sup.as_ref());
        }
        Kind::Before { sub, sup, base } => {
            out.push_str("{}");
            write_scripts(out, Some(sub), Some(sup));
            group(out, base);
        }
        Kind::Root { degree, body } => {
            out.push_str("\\sqrt");
            if let Some(d) = degree {
                out.push('[');
                write_row(out, d);
                out.push(']');
            }
            group(out, body);
        }
        Kind::Nary {
            op,
            limits,
            sub,
            sup,
            body,
        } => {
            write_sign(out, *op);
            if *limits == crate::omml::is_integral(*op) {
                out.push_str(if *limits { "\\limits" } else { "\\nolimits" });
            }
            write_scripts(out, sub.as_ref(), sup.as_ref());
            write_body(out, body);
        }
        Kind::Fenced {
            open,
            close,
            separator,
            items,
            ..
        } => {
            write_bracket(out, "\\left", *open);
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    write_bracket(out, "\\middle", *separator);
                }
                write_row(out, item);
            }
            write_bracket(out, "\\right", *close);
        }
        Kind::Function { name, body } => {
            write_name(out, name);
            write_body(out, body);
        }
        Kind::Limit { upper, base, limit } => {
            let is_brace = matches!(
                base.as_slice(),
                [Node {
                    kind: Kind::Group { .. },
                    ..
                }]
            );
            let is_name = matches!(base.as_slice(), [Node { kind: Kind::Text(t), .. }] if has_limits(&t.text));
            if is_brace || is_name && !upper {
                let text = to_latex(base);
                out.push_str(&text);
                out.push(if *upper { '^' } else { '_' });
                group(out, limit);
            } else {
                out.push_str(if *upper { "\\overset" } else { "\\underset" });
                group(out, limit);
                group(out, base);
            }
        }
        Kind::Accent { mark, base } => {
            let is_wide = one_sign(base).is_none();
            let name = match mark {
                '\u{302}' if is_wide => "widehat",
                '\u{302}' => "hat",
                '\u{303}' if is_wide => "widetilde",
                '\u{303}' => "tilde",
                '\u{304}' | '\u{305}' => "bar",
                '\u{20D7}' if is_wide => "overrightarrow",
                '\u{20D7}' => "vec",
                '\u{20D6}' => "overleftarrow",
                '\u{307}' => "dot",
                '\u{308}' => "ddot",
                '\u{20DB}' => "dddot",
                '\u{301}' => "acute",
                '\u{300}' => "grave",
                '\u{306}' => "breve",
                '\u{30C}' => "check",
                _ => "hat",
            };
            command(out, name, base);
        }
        Kind::Bar { over, base } => {
            command(out, if *over { "overline" } else { "underline" }, base)
        }
        Kind::Group { over, base, .. } => {
            command(out, if *over { "overbrace" } else { "underbrace" }, base)
        }
        Kind::Matrix { columns, rows } => {
            let is_plain = columns.iter().all(|a| *a == Align::Center);
            out.push_str(if is_plain {
                "\\begin{matrix}"
            } else {
                "\\begin{array}{"
            });
            if !is_plain {
                out.extend(columns.iter().map(|a| match a {
                    Align::Left => 'l',
                    Align::Center => 'c',
                    Align::Right => 'r',
                }));
                out.push('}');
            }
            for (i, r) in rows.iter().enumerate() {
                if i > 0 {
                    out.push_str("\\\\");
                }
                for (j, cell) in r.iter().enumerate() {
                    if j > 0 {
                        out.push('&');
                    }
                    write_row(out, cell);
                }
            }
            out.push_str(if is_plain {
                "\\end{matrix}"
            } else {
                "\\end{array}"
            });
        }
        Kind::Lines(rows) => {
            out.push_str("\\begin{aligned}");
            for (i, r) in rows.iter().enumerate() {
                if i > 0 {
                    out.push_str("\\\\");
                }
                write_row(out, r);
            }
            out.push_str("\\end{aligned}");
        }
        Kind::Boxed { base, .. } => command(out, "boxed", base),
        Kind::Phantom { base, .. } => command(out, "phantom", base),
        Kind::Unknown(_) => {}
    }
}

fn write_scripts(out: &mut String, sub: Option<&Row>, sup: Option<&Row>) {
    for (row, c) in [(sub, '_'), (sup, '^')] {
        if let Some(row) = row {
            out.push(c);
            group(out, row);
        }
    }
}
