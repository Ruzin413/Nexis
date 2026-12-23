//! The linear form of equations, as one types them: `(a+b)/c`, `x^2`,
//! `√(x+1)`, `∑_(k=0)^n▒a_k`, `(■(a&b@c&d))`, with names such as `\alpha`.
//! It is the form of Office (Unicode Technical Note 28).

use crate::letters::folded;
use crate::symbols::*;
use crate::tree::*;

/// Deeper brackets are taken as they are, without a structure.
const MAX_DEPTH: usize = 60;

/// Builds an equation from its linear form. Every text makes one: what has no
/// meaning stays as it is.
pub fn from_linear(text: &str) -> Row {
    let mut row = parsed(named(text));
    fold_letters(&mut row);
    row
}

/// Letters that come with a look of their own, 𝐀, as plain ones with that
/// look, as they are read from a file.
fn fold_letters(row: &mut Row) {
    for node in row {
        if let Kind::Text(t) = &mut node.kind
            && t.look == Look::default()
            && let Some((plain, look)) = folded(&t.text)
        {
            (t.text, t.look) = (plain, look);
        }
        node.slots_mut().into_iter().for_each(fold_letters);
    }
}

pub(crate) fn parsed(text: Vec<char>) -> Row {
    let mut p = Parser {
        text,
        at: 0,
        depth: 0,
    };
    let mut row = p.row(&[]);
    while p.at < p.text.len() {
        // A bracket that nothing opened.
        let c = p.text[p.at];
        p.at += 1;
        row.push(sign(c));
        row.extend(p.row(&[]));
    }
    tidy(&mut row);
    row
}

/// Puts signs in place of `\names` and of keys such as `->`. Quoted text
/// stays as it is.
pub fn named(text: &str) -> Vec<char> {
    let mut out = Vec::with_capacity(text.len());
    let mut rest = text;
    let mut is_quoted = false;
    while let Some(c) = rest.chars().next() {
        if c == '"' {
            is_quoted = !is_quoted;
        }
        if !is_quoted && c == '\\' {
            let name = &rest[1..];
            let end = name.find(|c: char| !c.is_ascii_alphabetic());
            let name = &name[..end.unwrap_or(name.len())];
            if let Some(s) = linear_symbol(name) {
                out.push(s);
                rest = &rest[1 + name.len()..];
                // The space after a name only ends it.
                rest = rest.strip_prefix(' ').unwrap_or(rest);
                continue;
            }
            if is_function(name) {
                out.extend(name.chars());
                rest = &rest[1 + name.len()..];
                continue;
            }
            // `\/` and the like mean the sign itself.
            if name.is_empty()
                && let Some(sign) = rest[1..].chars().next()
            {
                out.extend(['\\', sign]);
                rest = &rest[1 + sign.len_utf8()..];
                continue;
            }
        }
        if !is_quoted && let Some((s, len)) = keys(rest) {
            out.push(s);
            rest = &rest[len..];
            continue;
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

struct Parser {
    text: Vec<char>,
    at: usize,
    depth: usize,
}

pub(crate) fn sign(c: char) -> Node {
    Node::text(c)
}

/// Joins the letters of a sign with what stands before it.
fn push(row: &mut Row, node: Node) {
    if let (
        Some(Node {
            kind: Kind::Text(last),
            format: None,
        }),
        Kind::Text(t),
    ) = (row.last_mut(), &node.kind)
        && last.look == t.look
    {
        last.text.push_str(&t.text);
        return;
    }
    row.push(node);
}

/// The scripts that are being read: inside one, another of its kind goes
/// deeper and one of the other kind ends it.
#[derive(Clone, Copy, PartialEq)]
enum Inside {
    Nothing,
    Sub,
    Sup,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.text.get(self.at).copied()
    }

    fn eat(&mut self, c: char) -> bool {
        let is_it = self.peek() == Some(c);
        self.at += usize::from(is_it);
        is_it
    }

    /// Reads until one of `ends` or a bracket that closes.
    fn row(&mut self, ends: &[char]) -> Row {
        let mut out = Vec::new();
        while let Some(c) = self.peek() {
            if ends.contains(&c) || is_closing(c) || c == '┤' {
                break;
            }
            let before = self.at;
            for node in self.term(Inside::Nothing, ends) {
                push(&mut out, node);
            }
            if self.at == before {
                // A sign that has nothing to work on.
                self.at += 1;
                push(&mut out, sign(c));
            }
        }
        out
    }

    /// An operator, or parts with fractions between them.
    fn term(&mut self, inside: Inside, ends: &[char]) -> Row {
        self.deeper(|p| p.fractions(inside, ends))
    }

    /// Reads one level deeper, or only one sign if that is too deep.
    fn deeper(&mut self, read: impl FnOnce(&mut Self) -> Row) -> Row {
        if self.depth >= MAX_DEPTH {
            let c = self.peek();
            self.at += usize::from(c.is_some());
            return c.map(sign).into_iter().collect();
        }
        self.depth += 1;
        let row = read(self);
        self.depth -= 1;
        row
    }

    fn fractions(&mut self, inside: Inside, ends: &[char]) -> Row {
        let mut left = self.operand(inside, ends);
        while let Some(c) = self.peek() {
            if ends.contains(&c) {
                break;
            }
            let line = match c {
                '/' => FractionLine::Bar,
                '¦' | '⒞' => FractionLine::None,
                '⁄' => FractionLine::Skewed,
                '∕' => FractionLine::Linear,
                _ => break,
            };
            if left.is_empty() {
                break;
            }
            self.at += 1;
            let den = bare(self.operand(inside, ends));
            let fraction: Node = Kind::Fraction {
                line,
                num: bare(left),
                den,
            }
            .into();
            left = vec![match c {
                '⒞' => fenced(Some('('), Some(')'), vec![fraction]),
                _ => fraction,
            }];
        }
        // The space that ended the last part is not shown.
        if self.at > 0
            && self.peek() == Some(' ')
            && !matches!(
                left.last(),
                None | Some(Node {
                    kind: Kind::Text(_),
                    ..
                })
            )
        {
            self.at += 1;
        }
        left
    }

    /// Letters, figures and structures side by side, up to an operator or a
    /// space. An operator alone is one too.
    fn operand(&mut self, inside: Inside, ends: &[char]) -> Row {
        let mut out: Row = Vec::new();
        while let Some(c) = self.peek() {
            if ends.contains(&c)
                || is_closing(c)
                || matches!(
                    c,
                    '/' | '¦' | '⁄' | '∕' | '⒞' | '┤' | '&' | '@' | '▒' | '\u{2061}'
                )
            {
                break;
            }
            if c == ' ' {
                if out.is_empty() {
                    self.at += 1;
                    out.push(sign(' '));
                }
                break;
            }
            if is_operator(c) && c != '|' && c != '‖' {
                if out.is_empty() {
                    self.at += 1;
                    out.push(sign(c));
                    // An operator with something at its foot or over it.
                    if matches!(self.peek(), Some('_' | '^' | '┴' | '┬')) {
                        let base = std::mem::take(&mut out);
                        out = self.scripts(base, inside, ends);
                    }
                }
                break;
            }
            if matches!(c, '_' | '^') && (inside != Inside::Nothing || out.is_empty()) {
                if inside == Inside::Nothing && self.at + 1 < self.text.len() && out.is_empty() {
                    let made = self.before(ends);
                    out.extend(made);
                    continue;
                }
                break;
            }
            let from = self.at;
            let base = self.atom(ends);
            if self.at == from {
                break;
            }
            out.extend(self.scripts(base, inside, ends));
        }
        out
    }

    /// Scripts with nothing before them belong to what comes next, if a space
    /// ends them: `_a^b x`.
    fn before(&mut self, ends: &[char]) -> Row {
        let from = self.at;
        let (sub, sup) = self.both(Inside::Nothing, ends);
        if self.eat(' ')
            && self
                .peek()
                .is_some_and(|c| !ends.contains(&c) && !is_closing(c))
        {
            let base = self.atom(ends);
            if !base.is_empty() {
                let base = bare_group(base);
                let (sub, sup) = (sub.unwrap_or_default(), sup.unwrap_or_default());
                return vec![Kind::Before { sub, sup, base }.into()];
            }
        }
        self.at = from + 1;
        vec![sign(self.text[from])]
    }

    fn both(&mut self, inside: Inside, ends: &[char]) -> (Option<Row>, Option<Row>) {
        let (mut sub, mut sup) = (None, None);
        loop {
            match self.peek() {
                Some('_') if sub.is_none() && inside != Inside::Sup => {
                    self.at += 1;
                    sub = Some(bare(self.script(Inside::Sub, ends)));
                }
                Some('^') if sup.is_none() && inside != Inside::Sub => {
                    self.at += 1;
                    sup = Some(bare(self.script(Inside::Sup, ends)));
                }
                _ => return (sub, sup),
            }
        }
    }

    fn script(&mut self, inside: Inside, ends: &[char]) -> Row {
        // A sign alone can be a script: x^∗, x^+. One before a letter belongs
        // to it: e^-x.
        let starts = self
            .text
            .get(self.at + 1)
            .is_some_and(|c| c.is_alphanumeric());
        let before = self
            .peek()
            .filter(|c| starts && matches!(c, '+' | '-' | '−' | '±' | '∓'));
        self.at += usize::from(before.is_some());
        let mut row = self.deeper(|p| p.operand(inside, ends));
        if let Some(c) = before {
            row.insert(0, sign(c));
            tidy(&mut row);
        }
        if row.is_empty() && self.peek() == Some(' ') {
            self.at += 1;
        }
        row
    }

    /// What follows a base: scripts, accents, limits, a function's argument.
    fn scripts(&mut self, mut base: Row, inside: Inside, ends: &[char]) -> Row {
        let nary = one_sign(&base).filter(|c| is_nary(*c));
        let name = one_text(&base)
            .filter(|t| is_function(t))
            .map(str::to_string);
        let mut limits = None;
        let (mut sub, mut sup) = (None, None);
        let mut limit_below = None;
        loop {
            match self.peek() {
                // Small figures of their own: x₁².
                Some(c) if sub.is_none() && small_sign(c).is_some_and(|s| !s.1) => {
                    sub = Some(self.small(false));
                    if sup.is_none() && self.eat('^') {
                        sup = Some(bare(self.script(Inside::Sup, ends)));
                    }
                }
                Some(c) if sup.is_none() && small_sign(c).is_some_and(|s| s.1) => {
                    sup = Some(self.small(true));
                    if sub.is_none() && self.eat('_') {
                        sub = Some(bare(self.script(Inside::Sub, ends)));
                    }
                }
                Some('_' | '^') if sub.is_none() && sup.is_none() => {
                    let from = self.at;
                    (sub, sup) = self.both(inside, ends);
                    if self.at == from {
                        break;
                    }
                }
                Some(c @ ('┬' | '┴')) => {
                    self.at += 1;
                    let limit = bare(self.script(Inside::Nothing, ends));
                    if name.is_some() && c == '┬' {
                        limit_below = Some(limit);
                    } else if nary.is_some() {
                        limits = Some(true);
                        if c == '┬' {
                            sub = Some(limit)
                        } else {
                            sup = Some(limit)
                        }
                    } else {
                        base = vec![
                            Kind::Limit {
                                upper: c == '┴',
                                base: bare(base),
                                limit,
                            }
                            .into(),
                        ];
                    }
                }
                Some(c) if is_accent(c) && nary.is_none() => {
                    self.at += 1;
                    base = vec![
                        Kind::Accent {
                            mark: c,
                            base: bare(base),
                        }
                        .into(),
                    ];
                }
                // Primes are part of the letter: x′^2.
                Some(c @ ('\'' | '′' | '″' | '‴'))
                    if sub.is_none() && sup.is_none() && nary.is_none() =>
                {
                    self.at += 1;
                    push(&mut base, sign(if c == '\'' { '′' } else { c }));
                }
                _ => break,
            }
        }
        if let Some(op) = nary {
            let limits = limits.unwrap_or(!crate::omml::is_integral(op));
            // A space or ▒ parts the limits from what the sum is of.
            if !self.eat('▒') {
                self.eat(' ');
            }
            let body = bare_group(self.term(inside, ends));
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
        if let Some(name) = name {
            let upright = Look {
                style: Some(Style::Plain),
                ..Look::default()
            };
            let mut named: Row = vec![
                Kind::Text(Text {
                    text: name.clone(),
                    look: upright,
                })
                .into(),
            ];
            if limit_below.is_none() && has_limits(&name) {
                limit_below = sub.take();
            }
            if let Some(limit) = limit_below {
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
            if !self.eat('\u{2061}') {
                self.eat(' ');
            }
            let body = bare_group(self.term(inside, ends));
            return vec![Kind::Function { name: named, body }.into()];
        }
        if sub.is_some() || sup.is_some() {
            let base = bare_group(base);
            return vec![Kind::Script { base, sub, sup }.into()];
        }
        base
    }

    /// Raised or lowered figures as text.
    fn small(&mut self, is_raised: bool) -> Row {
        let mut text = String::new();
        while let Some((c, raised)) = self.peek().and_then(small_sign)
            && raised == is_raised
        {
            text.push(c);
            self.at += 1;
        }
        vec![Node::text(text)]
    }

    /// One letter, a number, a name of a function, a bracket or a sign that
    /// builds something.
    fn atom(&mut self, ends: &[char]) -> Row {
        let Some(c) = self.peek() else {
            return Vec::new();
        };
        self.deeper(|p| {
            let from = p.at;
            p.at += 1;
            p.build(c, from, ends)
        })
    }

    fn build(&mut self, c: char, from: usize, ends: &[char]) -> Row {
        match c {
            '"' => {
                let end = self.text[self.at..].iter().position(|c| *c == '"');
                let Some(end) = end else {
                    return vec![sign(c)];
                };
                let words: String = self.text[self.at..self.at + end].iter().collect();
                self.at += end + 1;
                vec![Node::words(words)]
            }
            '\\' => match self.peek() {
                // A sign without its meaning.
                Some(c) if !c.is_alphanumeric() => {
                    self.at += 1;
                    let look = Look {
                        literal: true,
                        ..Look::default()
                    };
                    vec![
                        Kind::Text(Text {
                            text: c.into(),
                            look,
                        })
                        .into(),
                    ]
                }
                _ => vec![sign(c)],
            },
            '√' | '∛' | '∜' => {
                let degree = match c {
                    '∛' => Some(vec![Node::text("3")]),
                    '∜' => Some(vec![Node::text("4")]),
                    _ => None,
                };
                // √(n&x) has a degree.
                if degree.is_none() && self.peek() == Some('(') {
                    let start = self.at;
                    self.at += 1;
                    let first = self.row(&['&']);
                    if self.eat('&') {
                        let body = self.row(&[]);
                        if self.eat(')') {
                            return vec![
                                Kind::Root {
                                    degree: Some(first),
                                    body,
                                }
                                .into(),
                            ];
                        }
                    }
                    self.at = start;
                }
                let body = bare(self.factor(ends));
                vec![Kind::Root { degree, body }.into()]
            }
            '¯' | '▁' => {
                let base = bare(self.factor(ends));
                vec![
                    Kind::Bar {
                        over: c == '¯',
                        base,
                    }
                    .into(),
                ]
            }
            '⏞' | '⏟' | '⏜' | '⏝' | '⎴' | '⎵' => {
                let base = bare(self.factor(ends));
                let over = matches!(c, '⏞' | '⏜' | '⎴');
                let group: Node = Kind::Group {
                    mark: c,
                    over,
                    base,
                }
                .into();
                // What stands at the brace goes over or under it.
                let limit = match self.peek() {
                    Some('^') if over => true,
                    Some('_') if !over => true,
                    _ => return vec![group],
                };
                self.at += usize::from(limit);
                let limit = bare(self.script(if over { Inside::Sup } else { Inside::Sub }, ends));
                vec![
                    Kind::Limit {
                        upper: over,
                        base: vec![group],
                        limit,
                    }
                    .into(),
                ]
            }
            '▭' => {
                let base = bare(self.factor(ends));
                vec![
                    Kind::Boxed {
                        hidden: [false; 4],
                        strikes: [false; 4],
                        base,
                    }
                    .into(),
                ]
            }
            '⟡' => {
                let base = bare(self.factor(ends));
                vec![
                    Kind::Phantom {
                        shown: false,
                        none: [false; 3],
                        base,
                    }
                    .into(),
                ]
            }
            '■' | '█' | '⒨' | '⒱' | '⒩' | 'ⓢ' | 'Ⓢ' | 'Ⓒ' if self.peek() == Some('(') => {
                self.table(c).unwrap_or_else(|| {
                    self.at = from + 1;
                    vec![sign(c)]
                })
            }
            '├' => {
                // The next sign opens, whatever it is.
                let open = self.peek().filter(|c| *c != ' ');
                self.at += usize::from(self.at < self.text.len());
                let items = self.items();
                let close = if self.eat('┤') {
                    let c = self.peek();
                    self.at += usize::from(c.is_some());
                    c.filter(|c| *c != ' ')
                } else {
                    let c = self.peek().filter(|c| is_closing(*c));
                    self.at += usize::from(c.is_some());
                    c
                };
                vec![
                    Kind::Fenced {
                        open,
                        close,
                        separator: Some('|'),
                        grows: true,
                        items,
                    }
                    .into(),
                ]
            }
            '|' | '‖' => {
                let mut inner = ends.to_vec();
                inner.push(c);
                let row = self.row(&inner);
                if !row.is_empty() && self.eat(c) {
                    return vec![fenced(Some(c), Some(c), row)];
                }
                self.at = from + 1;
                vec![sign(c)]
            }
            _ if closing(c).is_some() => {
                let items = self.items();
                let close = match self.peek() {
                    Some('┤') => {
                        self.at += 1;
                        let c = self.peek();
                        self.at += usize::from(c.is_some());
                        c.filter(|c| *c != ' ')
                    }
                    Some(c) if is_closing(c) => {
                        self.at += 1;
                        Some(c)
                    }
                    _ => {
                        // Nothing closes it: only a sign.
                        self.at = from + 1;
                        return vec![sign(c)];
                    }
                };
                if c == '〖' && close == Some('〗') {
                    let row = items.into_iter().flatten().collect();
                    return vec![fenced(None, None, row)];
                }
                vec![
                    Kind::Fenced {
                        open: Some(c),
                        close,
                        separator: Some('|'),
                        grows: true,
                        items,
                    }
                    .into(),
                ]
            }
            _ if c.is_ascii_digit() => {
                while let Some(n) = self.peek() {
                    let is_part = n.is_ascii_digit()
                        || matches!(n, '.' | ',')
                            && self.text.get(self.at + 1).is_some_and(char::is_ascii_digit);
                    if !is_part {
                        break;
                    }
                    self.at += 1;
                }
                vec![Node::text(
                    self.text[from..self.at].iter().collect::<String>(),
                )]
            }
            _ if c.is_ascii_alphabetic() => {
                let letters = self.text[from..]
                    .iter()
                    .take_while(|c| c.is_ascii_alphabetic());
                let name: String = letters.take(8).collect();
                let next = self.text.get(from + name.len());
                let is_applied = matches!(
                    next,
                    Some(' ' | '(' | '_' | '^' | '\u{2061}' | '┬' | '├' | '[' | '|' | '√')
                );
                let starts = from == 0 || !self.text[from - 1].is_ascii_alphabetic();
                if starts && is_applied && is_function(&name) {
                    self.at = from + name.len();
                    return vec![Node::text(name)];
                }
                vec![sign(c)]
            }
            _ => {
                // Marks of Devanagari and others stay with their letter.
                let has_marks = ('\u{900}'..'\u{2000}').contains(&c);
                while let Some(n) = self.peek() {
                    let is_word =
                        !n.is_ascii() && n.is_alphabetic() && c.is_alphabetic() && has_marks;
                    let is_mark =
                        ('\u{900}'..'\u{E00}').contains(&n) || matches!(n, '\u{200C}' | '\u{200D}');
                    if !(is_word || is_mark && has_marks) {
                        break;
                    }
                    self.at += 1;
                }
                let text: String = self.text[from..self.at].iter().collect();
                if text.chars().nth(1).is_some() {
                    vec![Node::words(text)]
                } else {
                    vec![sign(c)]
                }
            }
        }
    }

    /// One atom with its scripts, for signs that work on what follows.
    fn factor(&mut self, ends: &[char]) -> Row {
        self.eat(' ');
        match self.peek() {
            Some(c) if !ends.contains(&c) && !is_closing(c) => self.atom(ends),
            _ => Vec::new(),
        }
    }

    /// The parts of a bracket between upright lines, where there are two or
    /// more of them that are not a pair.
    fn items(&mut self) -> Vec<Row> {
        let mut items = vec![self.row(&['∣'])];
        while self.eat('∣') {
            items.push(self.row(&['∣']));
        }
        items
    }

    fn table(&mut self, kind: char) -> Option<Row> {
        self.at += 1;
        let mut rows: Vec<Vec<Row>> = vec![Vec::new()];
        let is_lines = matches!(kind, '█');
        let ends: &[char] = if is_lines { &['@'] } else { &['&', '@'] };
        loop {
            let mut cell = self.row(ends);
            if is_lines {
                while self.eat('&') {
                    cell.push(sign('&'));
                    cell.extend(self.row(ends));
                }
            }
            while cell
                .last()
                .and_then(Node::as_text)
                .is_some_and(|t| t.text == " ")
            {
                cell.pop();
            }
            rows.last_mut()?.push(cell);
            match self.peek()? {
                '&' => {}
                '@' => rows.push(Vec::new()),
                ')' => {
                    self.at += 1;
                    break;
                }
                _ => return None,
            }
            self.at += 1;
        }
        if is_lines {
            return Some(vec![
                Kind::Lines(rows.into_iter().flatten().collect()).into(),
            ]);
        }
        let count = rows.iter().map(Vec::len).max()?;
        for r in &mut rows {
            r.resize(count, Vec::new());
        }
        let align = if kind == 'Ⓒ' {
            Align::Left
        } else {
            Align::Center
        };
        let matrix = Kind::Matrix {
            columns: vec![align; count],
            rows,
        }
        .into();
        let (open, close) = match kind {
            '⒨' => ('(', Some(')')),
            'ⓢ' => ('[', Some(']')),
            'Ⓢ' => ('{', Some('}')),
            '⒱' => ('|', Some('|')),
            '⒩' => ('‖', Some('‖')),
            'Ⓒ' => ('{', None),
            _ => return Some(vec![matrix]),
        };
        Some(vec![fenced(Some(open), close, vec![matrix])])
    }
}

pub(crate) fn fenced(open: Option<char>, close: Option<char>, row: Row) -> Node {
    let separator = Some('|');
    Kind::Fenced {
        open,
        close,
        separator,
        grows: true,
        items: vec![row],
    }
    .into()
}

/// The sign of which this is the small form, and whether it is raised.
fn small_sign(c: char) -> Option<(char, bool)> {
    const RAISED: &str = "⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻⁼⁽⁾ⁿⁱ";
    const LOWERED: &str = "₀₁₂₃₄₅₆₇₈₉₊₋₌₍₎ₙᵢ";
    [(RAISED, true), (LOWERED, false)]
        .into_iter()
        .find_map(|(small, is_raised)| {
            let at = small.chars().position(|s| s == c)?;
            Some(("0123456789+-=()ni".chars().nth(at)?, is_raised))
        })
}

/// Without the brackets that only held it together.
fn bare(mut row: Row) -> Row {
    let is_held = |n: &Node| matches!(&n.kind, Kind::Fenced { open: Some('(') | None, close: Some(')') | None, items, .. } if items.len() == 1);
    if row.len() == 1
        && is_held(&row[0])
        && let Some(Node {
            kind: Kind::Fenced { mut items, .. },
            ..
        }) = row.pop()
    {
        return items.pop().unwrap_or_default();
    }
    row
}

/// Without brackets that do not show: those one sees stay.
fn bare_group(row: Row) -> Row {
    match row.as_slice() {
        [
            Node {
                kind:
                    Kind::Fenced {
                        open: None,
                        close: None,
                        ..
                    },
                ..
            },
        ] => bare(row),
        _ => row,
    }
}

fn one_text(row: &Row) -> Option<&str> {
    match row.as_slice() {
        [n] => n.as_text().map(|t| t.text.as_str()),
        _ => None,
    }
}

pub(crate) fn one_sign(row: &Row) -> Option<char> {
    let mut chars = one_text(row)?.chars();
    let c = chars.next()?;
    chars.next().is_none().then_some(c)
}

/// The linear form of an equation. Built again it gives the same equation, but
/// for the look of its letters.
pub fn to_linear(row: &Row) -> String {
    let mut out = String::new();
    write_row(&mut out, row);
    out.trim_end().to_string()
}

fn write_row(out: &mut String, row: &Row) {
    for (i, n) in row.iter().enumerate() {
        write_node(out, n);
        let next = row
            .get(i + 1)
            .and_then(Node::as_text)
            .and_then(|t| t.text.chars().next());
        // A space ends a structure where something would join it.
        let is_open = !matches!(
            n.kind,
            Kind::Text(_)
                | Kind::Fenced { .. }
                | Kind::Matrix { .. }
                | Kind::Lines(_)
                | Kind::Unknown(_)
        );
        if is_open && i + 1 < row.len() && next.is_none_or(|c| !is_operator(c)) {
            out.push(' ');
        }
    }
}

/// In brackets unless it is one part.
fn held(out: &mut String, row: &Row) {
    let is_one = match row.as_slice() {
        [n] => match &n.kind {
            Kind::Text(t) if t.look.words => true,
            Kind::Text(t) => {
                t.text.chars().all(|c| c.is_ascii_digit())
                    || t.text.chars().count() == 1
                        && t.text.chars().all(|c| !is_operator(c) && c != ' ')
            }
            _ => false,
        },
        _ => false,
    };
    if is_one {
        write_row(out, row);
    } else {
        out.push('(');
        let mut inner = String::new();
        write_row(&mut inner, row);
        out.push_str(inner.trim_end());
        out.push(')');
    }
}

/// What a sum or a function is of, held together if it is more than one part.
fn write_body(out: &mut String, body: &Row) {
    let is_one = match body.as_slice() {
        [n] => match &n.kind {
            Kind::Text(t) if t.look.words => true,
            Kind::Text(t) => !t.text.chars().any(|c| is_operator(c) || c.is_whitespace()),
            Kind::Fenced { open, close, .. } => open.is_some() || close.is_some(),
            _ => true,
        },
        _ => false,
    };
    if is_one {
        write_row(out, body);
    } else {
        out.push('〖');
        write_row(out, body);
        out.push('〗');
    }
}

fn write_node(out: &mut String, n: &Node) {
    match &n.kind {
        Kind::Text(t) if t.look.words => {
            out.push('"');
            out.push_str(&t.text.replace('"', "''"));
            out.push('"');
        }
        Kind::Text(t) => {
            for c in t.text.chars() {
                if t.look.literal || matches!(c, '/' | '_' | '^' | '\\' | '"' | '@') {
                    out.push('\\');
                }
                out.push(c);
            }
        }
        Kind::Fraction { line, num, den } => {
            held(out, num);
            out.push(match line {
                FractionLine::Bar => '/',
                FractionLine::None => '¦',
                FractionLine::Skewed => '⁄',
                FractionLine::Linear => '∕',
            });
            held(out, den);
        }
        Kind::Script { base, sub, sup } => {
            // One letter needs no bracket, and neither does a bracket.
            match base.as_slice() {
                [
                    Node {
                        kind: Kind::Fenced { .. },
                        ..
                    },
                ] => write_row(out, base),
                [] => out.push_str("〖〗"),
                _ if one_sign(base).is_some() => write_row(out, base),
                _ if one_text(base).is_some_and(|t| t.chars().all(|c| c.is_ascii_digit())) => {
                    write_row(out, base)
                }
                _ if one_text(base).is_some_and(is_function) => write_row(out, base),
                _ => {
                    out.push('〖');
                    write_row(out, base);
                    out.push('〗');
                }
            }
            write_scripts(out, sub.as_ref(), sup.as_ref());
        }
        Kind::Before { sub, sup, base } => {
            write_scripts(out, Some(sub), Some(sup));
            out.push(' ');
            let is_bracket = matches!(base.as_slice(), [n] if matches!(n.kind, Kind::Fenced { open: Some(_), .. }));
            if is_bracket || one_sign(base).is_some_and(char::is_alphanumeric) {
                write_row(out, base);
            } else {
                out.push('〖');
                write_row(out, base);
                out.push('〗');
            }
        }
        Kind::Root { degree: None, body } => {
            out.push('√');
            held(out, body);
        }
        Kind::Root {
            degree: Some(d),
            body,
        } => {
            out.push_str("√(");
            write_row(out, d);
            out.push('&');
            write_row(out, body);
            out.push(')');
        }
        Kind::Nary {
            op,
            limits,
            sub,
            sup,
            body,
        } => {
            out.push(*op);
            let is_usual = *limits != crate::omml::is_integral(*op);
            for (row, [side, over]) in [(sub, ['_', '┬']), (sup, ['^', '┴'])] {
                if let Some(row) = row {
                    out.push(if is_usual { side } else { over });
                    held(out, row);
                }
            }
            out.push('▒');
            write_body(out, body);
        }
        Kind::Fenced {
            open, close, items, ..
        } => {
            let mut parts: Vec<String> = Vec::with_capacity(items.len());
            for item in items {
                let mut part = String::new();
                write_row(&mut part, item);
                parts.push(part);
            }
            let inside = parts.join("∣");
            // Upright lines close themselves only where none is between them.
            let is_pair = matches!(open, Some('|' | '‖'))
                && close == open
                && !inside.is_empty()
                && !inside.contains(['|', '‖', '∣']);
            match open {
                Some(c) if closing(*c).is_some() || is_pair => out.push(*c),
                None if close.is_none() => out.push('〖'),
                Some(c) => out.extend(['├', *c]),
                None => out.push_str("├ "),
            }
            out.push_str(&inside);
            match close {
                Some(c) if is_closing(*c) || is_pair => out.push(*c),
                None if open.is_none() => out.push('〗'),
                Some(c) => out.extend(['┤', *c]),
                None => out.push_str("┤ "),
            }
        }
        Kind::Function { name, body } => {
            match name.as_slice() {
                [
                    Node {
                        kind:
                            Kind::Limit {
                                upper: false,
                                base,
                                limit,
                            },
                        ..
                    },
                ] => {
                    write_row(out, base);
                    out.push('_');
                    held(out, limit);
                }
                _ => write_row(out, name),
            }
            out.push('\u{2061}');
            write_body(out, body);
        }
        Kind::Limit { upper, base, limit } => {
            let is_brace = matches!(base.as_slice(), [Node { kind: Kind::Group { over, .. }, .. }] if over == upper);
            if is_brace || one_sign(base).is_some() {
                write_row(out, base);
            } else {
                out.push('〖');
                write_row(out, base);
                out.push('〗');
            }
            out.push(match (is_brace, upper) {
                (true, true) => '^',
                (true, false) => '_',
                (false, true) => '┴',
                (false, false) => '┬',
            });
            held(out, limit);
        }
        Kind::Accent { mark, base } => {
            held(out, base);
            out.push(*mark);
        }
        Kind::Bar { over, base } => {
            out.push(if *over { '¯' } else { '▁' });
            held(out, base);
        }
        Kind::Group { mark, base, .. } => {
            out.push(*mark);
            held(out, base);
        }
        Kind::Matrix { rows, .. } => {
            out.push_str("■(");
            for (i, r) in rows.iter().enumerate() {
                if i > 0 {
                    out.push('@');
                }
                for (j, cell) in r.iter().enumerate() {
                    if j > 0 {
                        out.push('&');
                    }
                    write_row(out, cell);
                }
            }
            out.push(')');
        }
        Kind::Lines(rows) => {
            out.push_str("█(");
            for (i, r) in rows.iter().enumerate() {
                if i > 0 {
                    out.push('@');
                }
                write_row(out, r);
            }
            out.push(')');
        }
        Kind::Boxed { base, .. } => {
            out.push('▭');
            held(out, base);
        }
        Kind::Phantom { base, .. } => {
            out.push('⟡');
            held(out, base);
        }
        Kind::Unknown(_) => {}
    }
}

fn write_scripts(out: &mut String, sub: Option<&Row>, sup: Option<&Row>) {
    for (row, c) in [(sub, '_'), (sup, '^')] {
        if let Some(row) = row {
            out.push(c);
            held(out, row);
        }
    }
}
