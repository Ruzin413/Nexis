//! The codes of the fields of a mail merge, worked out for one person.

use super::*;

/// How deep fields may stand inside each other.
const DEEPEST: usize = 16;
/// A result is never longer than this.
const LONGEST: usize = 100_000;

/// What a field does for one person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MergeStep {
    Text(String),
    /// What follows is for the next person, on the same page.
    Next,
    /// This person gets nothing.
    Skip,
}

/// One person, for whom fields are worked out.
#[derive(Clone, Copy, Debug)]
pub struct MergeRow<'a> {
    pub merge: &'a MailMerge,
    pub data: &'a Recipients,
    /// Nobody, when a page of labels has more places than there are people.
    pub row: Option<usize>,
    /// Counted from 1 among those chosen, and among those written.
    pub record: usize,
    pub sequence: usize,
}

/// A choice that a field makes: `test` on a column of the list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MergeRule {
    pub kind: RuleKind,
    pub column: String,
    pub test: MergeTest,
    pub value: String,
    /// What is written when the test holds and when not, for
    /// [`RuleKind::If`].
    pub yes: String,
    pub no: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RuleKind {
    #[default]
    If,
    NextIf,
    SkipIf,
}

/// A word of a code after the fields in it are worked out.
#[derive(Debug, Default, PartialEq)]
struct Token {
    text: String,
    quoted: bool,
    /// A switch such as `\f`.
    switch: Option<char>,
}

/// Splits a code; `inner` works out the fields in it. `None` when one of
/// them cannot be.
fn tokens(code: &str, inner: &mut dyn FnMut(&str) -> Option<String>) -> Option<Vec<Token>> {
    let mut out: Vec<Token> = Vec::new();
    // The word that is being read, and whether quotes are open.
    let mut word: Option<Token> = None;
    let mut open = false;
    let mut rest = code;
    while let Some(c) = rest.chars().next() {
        rest = &rest[c.len_utf8()..];
        match c {
            FIELD_IN => {
                let mut depth = 1;
                let end = rest.char_indices().find(|(_, c)| {
                    depth += match *c {
                        FIELD_IN => 1,
                        FIELD_OUT => -1,
                        _ => 0,
                    };
                    depth == 0
                });
                let end = end?.0;
                let text = inner(&rest[..end])?;
                rest = &rest[end + FIELD_OUT.len_utf8()..];
                word.get_or_insert_default().text.push_str(&text);
                // It is one value, whatever is in it.
                if !open {
                    if let Some(w) = &mut word {
                        w.quoted = true;
                    }
                    out.extend(word.take());
                }
            }
            // The last result of a field inside is not needed.
            FIELD_SHOWS | FIELD_OUT => return None,
            '"' | '\u{201C}' | '\u{201D}' => {
                if open {
                    open = false;
                    out.extend(word.take());
                } else {
                    out.extend(word.take());
                    open = true;
                    word = Some(Token {
                        quoted: true,
                        ..Token::default()
                    });
                }
            }
            '\\' => {
                let next = rest.chars().next();
                rest = &rest[next.map_or(0, char::len_utf8)..];
                if open {
                    word.get_or_insert_default().text.extend(next);
                } else {
                    out.extend(word.take());
                    out.push(Token {
                        switch: next.map(|c| c.to_ascii_lowercase()),
                        ..Token::default()
                    });
                }
            }
            c if c.is_whitespace() && !open => out.extend(word.take()),
            c => word.get_or_insert_default().text.push(c),
        }
    }
    out.extend(word.take());
    Some(out)
}

/// `=`, `<>` and so on in front of a word.
fn operator(text: &str) -> Option<(MergeTest, &str)> {
    let all = [
        ("<=", MergeTest::AtMost),
        (">=", MergeTest::AtLeast),
        ("<>", MergeTest::IsNot),
        ("=", MergeTest::Is),
        ("<", MergeTest::Less),
        (">", MergeTest::More),
    ];
    let found = all.into_iter().find(|(s, _)| text.starts_with(s));
    found.map(|(s, t)| (t, &text[s.len()..]))
}

fn sign(test: MergeTest) -> &'static str {
    match test {
        MergeTest::Is | MergeTest::Empty | MergeTest::Contains => "=",
        MergeTest::IsNot | MergeTest::Filled | MergeTest::Lacks => "<>",
        MergeTest::Less => "<",
        MergeTest::More => ">",
        MergeTest::AtMost => "<=",
        MergeTest::AtLeast => ">=",
    }
}

/// Whether `text` fits a pattern in which `*` is any text and `?` any
/// letter.
fn fits(text: &str, pattern: &str) -> bool {
    let text: Vec<char> = text.chars().collect();
    let pattern: Vec<char> = pattern.chars().collect();
    let (mut t, mut p) = (0, 0);
    let mut star = None;
    while t < text.len() {
        match pattern.get(p) {
            Some('*') => {
                star = Some((p, t));
                p += 1;
            }
            Some(c) if *c == '?' || *c == text[t] => (t, p) = (t + 1, p + 1),
            _ => {
                let Some((sp, st)) = star else { return false };
                star = Some((sp, st + 1));
                (t, p) = (st + 1, sp + 1);
            }
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

/// As Word compares: numbers as numbers, text with its case.
fn compared(a: &str, test: MergeTest, b: &str) -> bool {
    use super::values::number;
    let equal = matches!(test, MergeTest::Is | MergeTest::IsNot);
    if equal && b.contains(['*', '?']) {
        return fits(a, b) == (test == MergeTest::Is);
    }
    let order = match (number(a), number(b)) {
        (Some(a), Some(b)) => a.total_cmp(&b),
        _ => a.cmp(b),
    };
    match test {
        MergeTest::Is => order.is_eq(),
        MergeTest::IsNot => order.is_ne(),
        MergeTest::Less => order.is_lt(),
        MergeTest::More => order.is_gt(),
        MergeTest::AtMost => order.is_le(),
        _ => order.is_ge(),
    }
}

/// The condition at the start of `all`, and how many words it takes.
fn condition(all: &[Token]) -> Option<(bool, usize)> {
    let first = all.first()?;
    // `City="Kathmandu"` can stand without spaces.
    let (a, at) = match first.text.find(['=', '<', '>']).filter(|_| !first.quoted) {
        Some(i) if i > 0 => (&first.text[..i], Some(&first.text[i..])),
        _ => (first.text.as_str(), None),
    };
    let (sign, mut used) = match at {
        Some(s) => (s, 1),
        None => (all.get(1).filter(|t| !t.quoted)?.text.as_str(), 2),
    };
    let (test, rest) = operator(sign)?;
    let b = match rest {
        "" => {
            used += 1;
            all.get(used - 1).map_or("", |t| t.text.as_str())
        }
        rest => rest,
    };
    Some((compared(a, test, b), used))
}

fn first_word(code: &str) -> String {
    let code = code.trim_start();
    let end = code.find(|c: char| c.is_whitespace() || matches!(c, '"' | '\\' | FIELD_IN));
    code[..end.unwrap_or(code.len())].to_uppercase()
}

const NAMES: [&str; 9] = [
    "MERGEFIELD",
    "ADDRESSBLOCK",
    "GREETINGLINE",
    "IF",
    "NEXT",
    "NEXTIF",
    "SKIPIF",
    "MERGEREC",
    "MERGESEQ",
];

/// Whether a code is for each person anew.
pub(crate) fn is_merge_field(code: &str) -> bool {
    match first_word(code).as_str() {
        // An IF can also be about something else.
        "IF" => code.contains("MERGE"),
        name => NAMES.contains(&name),
    }
}

/// Whether a line with nothing but this field goes when it comes to
/// nothing. As in Word: a rule or an address leaves the line empty.
pub(crate) fn may_vanish(code: &str) -> bool {
    first_word(code) == "MERGEFIELD"
}

/// What a field shows while no person is shown, such as `«City»`.
pub fn unresolved(code: &str) -> Option<String> {
    let name = match first_word(code).as_str() {
        "MERGEFIELD" => {
            let words = tokens(code, &mut |_| Some(String::new()))?;
            words
                .into_iter()
                .nth(1)
                .filter(|t| t.switch.is_none())?
                .text
        }
        "ADDRESSBLOCK" => "AddressBlock".into(),
        "GREETINGLINE" => "GreetingLine".into(),
        "NEXT" => "Next Record".into(),
        "NEXTIF" => "Next Record If".into(),
        "SKIPIF" => "Skip Record If...".into(),
        "MERGEREC" => "Merge Record #".into(),
        "MERGESEQ" => "Merge Sequence #".into(),
        // Its own words would hide that there is a choice.
        "IF" => match columns_named(code).first() {
            Some(column) => format!("If {column}..."),
            None => "If...".into(),
        },
        _ => return None,
    };
    Some(format!("\u{AB}{name}\u{BB}"))
}

fn quoted(text: &str) -> String {
    let text = text.replace('\\', "\\\\").replace('"', "\\\"");
    let clean = |c: &char| !matches!(*c, FIELD_IN | FIELD_SHOWS | FIELD_OUT);
    format!("\"{}\"", text.chars().filter(clean).collect::<String>())
}

/// The code that shows a column of the list, in the way Word writes names.
pub fn merge_field_code(column: &str) -> String {
    let name: String = column
        .trim()
        .chars()
        .map(|c| if c.is_whitespace() { '_' } else { c })
        .collect();
    let plain = |c: char| c.is_alphanumeric() || c == '_' || ('\u{900}'..='\u{97F}').contains(&c);
    match !name.is_empty() && name.chars().all(plain) {
        true => format!("MERGEFIELD {name}"),
        false => format!("MERGEFIELD {}", quoted(&name)),
    }
}

impl MergeRule {
    pub fn code(&self) -> String {
        let name = match self.kind {
            RuleKind::If => "IF",
            RuleKind::NextIf => "NEXTIF",
            RuleKind::SkipIf => "SKIPIF",
        };
        let value = match self.test {
            MergeTest::Empty | MergeTest::Filled => String::new(),
            MergeTest::Contains | MergeTest::Lacks => format!("*{}*", self.value.trim()),
            _ => self.value.trim().to_string(),
        };
        let mut out = format!(
            "{name} {FIELD_IN} {} {FIELD_OUT} {} {}",
            merge_field_code(&self.column),
            sign(self.test),
            quoted(&value)
        );
        if self.kind == RuleKind::If {
            out.push_str(&format!(" {} {}", quoted(&self.yes), quoted(&self.no)));
        }
        out
    }

    /// Reads one that [`MergeRule::code`] or Word made, for changing it.
    /// `None` when there is more in it than a dialog can show.
    pub fn read(code: &str) -> Option<Self> {
        let mut inside = Vec::new();
        let all = tokens(code, &mut |c| {
            inside.push(c.to_string());
            Some(String::new())
        })?;
        let kind = match all.first()?.text.to_uppercase().as_str() {
            "IF" => RuleKind::If,
            "NEXTIF" => RuleKind::NextIf,
            "SKIPIF" => RuleKind::SkipIf,
            _ => return None,
        };
        let [field] = inside.as_slice() else {
            return None;
        };
        // The field is what is compared, not a part of a text.
        if !all.get(1)?.text.is_empty() || first_word(field) != "MERGEFIELD" {
            return None;
        }
        let field = field.split(FIELD_SHOWS).next()?;
        let name = tokens(field, &mut |_| None)?.into_iter().nth(1)?.text;
        let (test, rest) = operator(&all.get(2)?.text)?;
        if !rest.is_empty() {
            return None;
        }
        let word = |i: usize| all.get(i).filter(|t| t.switch.is_none());
        let value = word(3).map(|t| t.text.clone()).unwrap_or_default();
        let around = value.strip_prefix('*').and_then(|v| v.strip_suffix('*'));
        let (test, value) = match (test, around) {
            (MergeTest::Is, Some(v)) => (MergeTest::Contains, v.to_string()),
            (MergeTest::IsNot, Some(v)) => (MergeTest::Lacks, v.to_string()),
            (MergeTest::Is, _) if value.is_empty() => (MergeTest::Empty, value),
            (MergeTest::IsNot, _) if value.is_empty() => (MergeTest::Filled, value),
            _ => (test, value),
        };
        let text = |i| word(i).map(|t| t.text.clone()).unwrap_or_default();
        Some(MergeRule {
            kind,
            column: name,
            test,
            value,
            yes: text(4),
            no: text(5),
        })
    }
}

impl MergeRow<'_> {
    /// What a field with this code comes to; `None` if it is no field of a
    /// mail merge, or one that we do not know.
    pub fn step(&self, code: &str) -> Option<MergeStep> {
        self.at_depth(code, 0)
    }

    fn at_depth(&self, code: &str, depth: usize) -> Option<MergeStep> {
        if depth > DEEPEST {
            return None;
        }
        // The last result of one inside another is behind its code.
        let mut level = 0;
        let cut = code.char_indices().find(|(_, c)| {
            level += match *c {
                FIELD_IN => 1,
                FIELD_OUT => -1,
                _ => 0,
            };
            *c == FIELD_SHOWS && level == 0
        });
        let code = &code[..cut.map_or(code.len(), |c| c.0)];
        let name = first_word(code);
        if !NAMES.contains(&name.as_str()) {
            return None;
        }
        let all = tokens(code, &mut |inner| match self.at_depth(inner, depth + 1)? {
            MergeStep::Text(text) => Some(text),
            _ => None,
        })?;
        // `first_word` ends at a quote, and so does the first token.
        let all = &all[1.min(all.len())..];
        let text = match name.as_str() {
            "NEXT" => return Some(MergeStep::Next),
            "NEXTIF" | "SKIPIF" => {
                let (yes, _) = condition(all)?;
                return Some(match (yes, name.as_str()) {
                    (false, _) => MergeStep::Text(String::new()),
                    (_, "NEXTIF") => MergeStep::Next,
                    _ => MergeStep::Skip,
                });
            }
            "MERGEREC" => self.row.map_or(String::new(), |_| self.record.to_string()),
            "MERGESEQ" => self
                .row
                .map_or(String::new(), |_| self.sequence.to_string()),
            "IF" => {
                let (yes, used) = condition(all)?;
                let at = used + usize::from(!yes);
                // With one text there is nothing for "no".
                let words = all.iter().take_while(|t| t.switch.is_none());
                let text = words.skip(at).take(1).map(|t| t.text.clone());
                text.collect()
            }
            "MERGEFIELD" => self.field(all)?,
            "ADDRESSBLOCK" => self.address(all),
            _ => self.greeting(all),
        };
        let mut text = in_case(text, all);
        if text.len() > LONGEST {
            let end = (0..=LONGEST).rev().find(|i| text.is_char_boundary(*i));
            text.truncate(end.unwrap_or(0));
        }
        Some(MergeStep::Text(clean_text(&text)))
    }

    /// The column that a field with this name shows. A name from another
    /// list, such as `First Name`, can be matched with a column of this one.
    pub(crate) fn column_for(merge: &MailMerge, data: &Recipients, name: &str) -> Option<usize> {
        data.column(name).or_else(|| {
            let same = |p: &AddressPart| key(p.name) == key(name);
            merge.part_column(data, ADDRESS_PARTS.iter().position(same)?)
        })
    }

    fn field(&self, all: &[Token]) -> Option<String> {
        let name = all.first().filter(|t| t.switch.is_none())?;
        let Some(row) = self.row else {
            return Some(String::new());
        };
        let Some(column) = Self::column_for(self.merge, self.data, &name.text) else {
            return Some(format!("\u{AB}{}\u{BB}", name.text));
        };
        let mut value = self.data.value(row, column).trim().to_string();
        let exact = self.data.exact(row, column);
        if let Some(picture) = switch(all, '#') {
            value = super::values::in_picture(exact, picture);
        } else if let Some(format) = switch(all, '@') {
            value = super::values::in_format(exact, format);
        }
        if !value.is_empty() {
            if let Some(before) = switch(all, 'b') {
                value.insert_str(0, before);
            }
            value.push_str(switch(all, 'f').unwrap_or_default());
        }
        Some(value)
    }

    fn part(&self, sign: &str) -> Option<String> {
        let part = ADDRESS_PARTS.iter().position(|p| p.sign == sign)?;
        let column = self.merge.part_column(self.data, part)?;
        Some(self.data.value(self.row?, column).to_string())
    }

    fn address(&self, all: &[Token]) -> String {
        const USUAL: &str = "<<_TITLE0_ >><<_FIRST0_>><< _LAST0_>><< _SUFFIX0_>>\n\
            <<_COMPANY_\n>><<_STREET1_\n>><<_STREET2_\n>><<_CITY_>><<, _STATE_>>\
            << _POSTAL_>><<\n_COUNTRY_>>";
        let pattern = switch(all, 'f').unwrap_or(USUAL);
        let country = switch(all, 'c').unwrap_or("2");
        let own = switch(all, 'e').unwrap_or_default();
        let text = super::address::fill(pattern, |sign| {
            let value = self.part(sign)?;
            let hidden = sign == "_COUNTRY_"
                && country == "2"
                && own
                    .split(';')
                    .any(|c| c.trim().eq_ignore_ascii_case(value.trim()));
            (!hidden).then_some(value)
        });
        super::address::tidy(&text)
    }

    fn greeting(&self, all: &[Token]) -> String {
        const USUAL: &str = "<<_BEFORE_ Dear >><<_TITLE0_>><< _LAST0_>><<_AFTER_ ,>>";
        if self.row.is_none() {
            return String::new();
        }
        let pattern = switch(all, 'f').unwrap_or(USUAL);
        let without = || switch(all, 'e').unwrap_or("Dear Sir or Madam,").to_string();
        let say = |pattern: &str| {
            super::address::tidy(&super::address::fill(pattern, |sign| self.part(sign)))
        };
        if !(pattern.contains("0_") || pattern.contains("1_")) {
            return without();
        }
        let has = |sign: &str| self.part(sign).is_some_and(|v| !v.trim().is_empty());
        let nick = pattern.contains("_NICK0_") && has("_NICK0_");
        let first = if nick { "_NICK0_" } else { "_FIRST0_" };
        let asks_first = pattern.contains("_NICK0_") || pattern.contains("_FIRST0_");
        // When a part of the name is missing, Word says one of these instead.
        let names = match (has(first), has("_LAST0_")) {
            (false, true) if has("_TITLE0_") => "<<_TITLE0_>><< _LAST0_>>".to_string(),
            (false, _) => return without(),
            (true, false) => format!("<<{first}>>"),
            (true, true) if !asks_first && !has("_TITLE0_") => {
                format!("<<{first}>><< _LAST0_>>")
            }
            (true, true) => return say(&pattern.replace("_NICK0_", first)),
        };
        let around = |sign: &str| {
            let from = pattern.find(&format!("<<{sign}"))?;
            let to = from + pattern[from..].find(">>")? + 2;
            pattern.get(from..to)
        };
        let before = around("_BEFORE_").unwrap_or_default();
        let after = around("_AFTER_").unwrap_or_default();
        say(&format!("{before}{names}{after}"))
    }
}

/// The word behind a switch.
fn switch(all: &[Token], name: char) -> Option<&str> {
    let at = all.iter().position(|t| t.switch == Some(name))?;
    let word = all.get(at + 1).filter(|t| t.switch.is_none());
    Some(word.map_or("", |t| t.text.as_str()))
}

/// `\* Upper` and the like.
fn in_case(text: String, all: &[Token]) -> String {
    let mut out = text;
    let first_up = |s: &str| -> String {
        let mut c = s.chars();
        match c.next() {
            Some(f) => f.to_uppercase().chain(c).collect(),
            None => String::new(),
        }
    };
    for (i, t) in all.iter().enumerate() {
        if t.switch != Some('*') {
            continue;
        }
        let word = all.get(i + 1).map(|t| t.text.to_lowercase());
        out = match word.as_deref() {
            Some("upper") => out.to_uppercase(),
            Some("lower") => out.to_lowercase(),
            Some("firstcap") => first_up(&out.to_lowercase()),
            Some("caps") => {
                let words = out.split(' ').map(|w| first_up(&w.to_lowercase()));
                words.collect::<Vec<_>>().join(" ")
            }
            _ => out,
        };
    }
    out
}

/// The columns that a code names, those in the fields inside it too.
pub(crate) fn columns_named(code: &str) -> Vec<String> {
    let mut out = Vec::new();
    look_in(code, 0, &mut out);
    out
}

fn look_in(code: &str, depth: usize, out: &mut Vec<String>) {
    if depth > DEEPEST {
        return;
    }
    let mut inside = Vec::new();
    let all = tokens(code.split(FIELD_SHOWS).next().unwrap_or(""), &mut |c| {
        inside.push(c.to_string());
        Some(String::new())
    });
    // With one inside that shows something, the cut was too early.
    let all = match all {
        Some(all) => Some(all),
        None => {
            inside.clear();
            tokens(code, &mut |c| {
                inside.push(c.to_string());
                Some(String::new())
            })
        }
    };
    if first_word(code) == "MERGEFIELD"
        && let Some(name) = all.and_then(|a| a.into_iter().nth(1))
        && name.switch.is_none()
    {
        out.push(name.text);
    }
    for c in inside {
        look_in(&c, depth + 1, out);
    }
}
