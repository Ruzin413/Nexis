//! Headings, bookmarks and fields: what can be asked about them. Edits are
//! made in `doc_ops`.
//!
//! A bookmark is two invisible objects around a piece of text. A complex
//! field is an invisible object with its code, the result as ordinary text,
//! and an invisible object at its end; the result is what was last worked
//! out, by us or by Word.

use super::*;

/// The marker objects take one character.
const MARK: usize = OBJECT.len_utf8();

/// [`Opaque::kind`] of the two objects of a bookmark.
pub const BOOKMARK: &str = "bookmark";
/// [`Opaque::kind`] of the object that ends a field.
pub const FIELD_END: &str = "field end";

/// A named piece of the text, which links and cross-references point to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bookmark {
    pub name: String,
    /// Between its two markers. Without an end marker it reaches to the end
    /// of its story.
    pub start: Pos,
    pub end: Pos,
    /// Joins the two markers.
    pub(crate) id: u32,
}

impl Bookmark {
    /// Word's own, which it does not list: `_Toc…`, `_Ref…` and the like.
    pub fn is_hidden(&self) -> bool {
        self.name.starts_with('_')
    }
}

/// A field with a code other than PAGE and NUMPAGES, which are
/// [`PageField`]s.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    /// The code, such as `REF _Ref1 \h`.
    pub code: String,
    /// The object with the code.
    pub start: Pos,
    /// The result is the text from here to `end`. A simple field from a
    /// file is one object that shows its result: then it is empty.
    pub result: Pos,
    pub end: Pos,
    /// Whether it is one object.
    pub simple: bool,
}

impl Field {
    /// The first word of the code in capitals, such as `REF`.
    pub fn name(&self) -> String {
        self.args().name
    }

    /// The bookmark that a cross-reference shows, or a link goes to.
    pub fn target(&self) -> Option<String> {
        let args = self.args();
        match args.name.as_str() {
            "REF" | "PAGEREF" | "NOTEREF" => args.words.into_iter().next(),
            "HYPERLINK" => args.switch('l').map(str::to_string),
            _ => None,
        }
    }

    pub(crate) fn args(&self) -> FieldArgs {
        FieldArgs::parse(&self.code)
    }
}

/// The parts of a field code.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub(crate) struct FieldArgs {
    pub name: String,
    pub words: Vec<String>,
    /// Switches such as `\h` or `\o "1-3"`, each with the word after it.
    pub switches: Vec<(char, String)>,
}

impl FieldArgs {
    pub fn parse(code: &str) -> Self {
        let mut out = FieldArgs::default();
        let mut chars = code.chars().peekable();
        // The switch that may still take a word.
        let mut open = false;
        loop {
            while chars.next_if(|c| c.is_whitespace()).is_some() {}
            let Some(&first) = chars.peek() else {
                return out;
            };
            if first == '\\' {
                chars.next();
                if let Some(c) = chars.next() {
                    out.switches.push((c.to_ascii_lowercase(), String::new()));
                    open = true;
                }
                continue;
            }
            let quoted = matches!(first, '"' | '\u{201C}' | '\u{201D}');
            let mut word = String::new();
            if quoted {
                chars.next();
                while let Some(c) = chars.next() {
                    match c {
                        '"' | '\u{201C}' | '\u{201D}' => break,
                        '\\' => word.extend(chars.next()),
                        c => word.push(c),
                    }
                }
            } else {
                while let Some(c) = chars.next_if(|c| !c.is_whitespace() && *c != '"') {
                    word.push(c);
                }
            }
            match out.switches.last_mut() {
                Some((_, value)) if open => *value = word,
                _ if out.name.is_empty() => out.name = word.to_uppercase(),
                _ => out.words.push(word),
            }
            open = false;
        }
    }

    pub fn switch(&self, name: char) -> Option<&str> {
        let found = self.switches.iter().find(|(c, _)| *c == name);
        found.map(|(_, v)| v.as_str())
    }
}

/// A paragraph in the outline of the document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heading {
    pub block: BlockId,
    /// 1 to 9.
    pub level: u8,
    pub text: String,
}

/// The text of the XML entity in `s`, which starts after the `&`.
fn entity(s: &str) -> Option<(char, usize)> {
    let end = s.find(';').filter(|e| *e <= 8)?;
    let c = match &s[..end] {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        name => {
            let n = name.strip_prefix('#')?;
            let n = match n.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => n.parse().ok()?,
            };
            char::from_u32(n)?
        }
    };
    Some((c, end + 1))
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i + 1..];
        match entity(rest) {
            Some((c, len)) => {
                out.push(c);
                rest = &rest[len..];
            }
            None => out.push('&'),
        }
    }
    out.push_str(rest);
    out
}

/// The value of the attribute `name`, whatever its prefix, in a start tag
/// or in the short form that new markers have.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let mut from = 0;
    while let Some(i) = tag[from..].find(name).map(|i| i + from) {
        from = i + name.len();
        if !(i == 0 || tag[..i].ends_with([':', ' '])) {
            continue;
        }
        let Some(value) = tag[from..].strip_prefix('=') else {
            continue;
        };
        let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''));
        let Some(quote) = quote else { continue };
        return value[1..].split_once(quote).map(|(v, _)| unescape(v));
    }
    None
}

/// The first tag of `raw`, or all of it when it is no markup.
fn first_tag(raw: &str) -> &str {
    raw.split_once('>').map_or(raw, |(t, _)| t)
}

/// The name of a tag without prefix. `tag` is what follows the `<`.
fn local_name(tag: &str) -> &str {
    let end = tag.find([' ', '/', '>', '\t', '\n', '\r']);
    let name = &tag[..end.unwrap_or(tag.len())];
    name.rsplit(':').next().unwrap_or(name)
}

/// One of the two markers of a bookmark.
pub(crate) enum BookmarkEdge {
    Start(u32, String),
    End(u32),
}

impl BookmarkEdge {
    pub fn inline(&self) -> Inline {
        let raw = match self {
            BookmarkEdge::Start(id, name) => {
                let name = name.replace('&', "&amp;").replace('"', "&quot;");
                format!("start id=\"{id}\" name=\"{name}\"")
            }
            BookmarkEdge::End(id) => format!("end id=\"{id}\""),
        };
        Inline::Opaque(Opaque {
            kind: BOOKMARK.into(),
            text: String::new(),
            raw: raw.into(),
        })
    }
}

impl Opaque {
    pub(crate) fn bookmark_edge(&self) -> Option<BookmarkEdge> {
        if self.kind != BOOKMARK {
            return None;
        }
        let tag = first_tag(&self.raw);
        let id = attribute(tag, "id")?.parse().ok()?;
        match local_name(tag.strip_prefix('<').unwrap_or(tag)) {
            "start" | "bookmarkStart" => Some(BookmarkEdge::Start(id, attribute(tag, "name")?)),
            "end" | "bookmarkEnd" => Some(BookmarkEdge::End(id)),
            _ => None,
        }
    }

    /// For the object that starts a field, or is one: its code.
    pub fn field_code(&self) -> Option<String> {
        if self.kind == FIELD_END || !self.kind.starts_with("field") {
            return None;
        }
        let raw = &*self.raw;
        if !raw.starts_with('<') {
            return (!raw.trim().is_empty()).then(|| raw.trim().to_string());
        }
        if let Some(code) = attribute(first_tag(raw), "instr") {
            return Some(code.trim().to_string());
        }
        let mut code = String::new();
        for piece in raw.split('<').skip(1) {
            if let Some((tag, text)) = piece.split_once('>')
                && matches!(local_name(tag), "instrText" | "delInstrText")
                && !tag.starts_with('/')
            {
                code.push_str(&unescape(text));
            }
        }
        (!code.trim().is_empty()).then(|| code.trim().to_string())
    }

    /// Whether a field with this code is this one object.
    fn is_simple_field(&self) -> bool {
        self.raw.starts_with('<') && local_name(&first_tag(&self.raw)[1..]) == "fldSimple"
    }

    /// Whether this object is all of a field: a simple one, or one without
    /// a result, such as `NEXT`, whose end is in it.
    pub(crate) fn is_whole_field(&self) -> bool {
        if !self.raw.starts_with('<') {
            return false;
        }
        let mut marks = self.raw.rsplit('<');
        let last = marks.find(|t| local_name(t) == "fldChar");
        match last.and_then(|t| attribute(t.split('>').next()?, "fldCharType")) {
            Some(kind) => kind == "end",
            None => self.is_simple_field(),
        }
    }

    pub(crate) fn is_field_start(&self) -> bool {
        self.kind.starts_with("field") && self.kind != FIELD_END && !self.is_whole_field()
    }

    /// Like [`Opaque::field_code`], with the fields inside it between
    /// [`FIELD_IN`] and [`FIELD_OUT`] and what they show after
    /// [`FIELD_SHOWS`].
    pub fn nested_code(&self) -> Option<String> {
        if !self.raw.starts_with('<') || self.is_simple_field() {
            return self.field_code();
        }
        if self.kind == FIELD_END || !self.kind.starts_with("field") {
            return None;
        }
        let mut code = String::new();
        let mut depth = 0;
        for piece in self.raw.split('<').skip(1) {
            let Some((tag, text)) = piece.split_once('>') else {
                continue;
            };
            if let Some(tag) = tag.strip_prefix('/') {
                if local_name(tag) == "fldSimple" {
                    code.push(FIELD_OUT);
                }
                continue;
            }
            match local_name(tag) {
                // Word writes the fields inside a merge field so.
                "fldSimple" => {
                    code.push(FIELD_IN);
                    code.push_str(&attribute(tag, "instr").unwrap_or_default());
                    code.push(match tag.ends_with('/') {
                        true => FIELD_OUT,
                        false => FIELD_SHOWS,
                    });
                }
                "instrText" | "delInstrText" | "t" => code.push_str(&unescape(text)),
                "br" | "cr" => code.push('\n'),
                "tab" => code.push('\t'),
                "fldChar" => match attribute(tag, "fldCharType").as_deref() {
                    Some("begin") => {
                        depth += 1;
                        if depth > 1 {
                            code.push(FIELD_IN);
                        }
                    }
                    Some("separate") if depth > 1 => code.push(FIELD_SHOWS),
                    Some("end") => {
                        if depth > 1 {
                            code.push(FIELD_OUT);
                        }
                        depth -= 1;
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        (!code.trim().is_empty()).then(|| code.trim().to_string())
    }
}

impl Inline {
    /// The object that starts a new field, for putting into text. The
    /// result follows as text, and then [`Inline::field_end`].
    pub fn field_start(code: &str) -> Inline {
        let word = code.split_whitespace().next().unwrap_or_default();
        Inline::Opaque(Opaque {
            kind: format!("field {word}").trim_end().into(),
            text: String::new(),
            raw: code.trim().into(),
        })
    }

    pub fn field_end() -> Inline {
        Inline::Opaque(Opaque {
            kind: FIELD_END.into(),
            text: String::new(),
            raw: "".into(),
        })
    }

    pub(crate) fn bookmark_edge(&self) -> Option<BookmarkEdge> {
        match self {
            Inline::Opaque(o) => o.bookmark_edge(),
            _ => None,
        }
    }

    /// Whether this is one of the two objects around the result of a field.
    /// They show nothing.
    pub fn is_field_edge(&self) -> bool {
        match self {
            Inline::Opaque(o) => {
                o.kind == FIELD_END || (o.kind.starts_with("field") && !o.is_simple_field())
            }
            _ => false,
        }
    }
}

/// Whether Word takes `name` for a bookmark: a letter or `_` first, then
/// letters, digits and `_`, 40 characters at most.
pub fn is_bookmark_name(name: &str) -> bool {
    let first = name.chars().next();
    // The virama and the joiners belong to letters.
    let inside = |c: char| {
        c.is_alphanumeric() || matches!(c, '_' | '\u{94D}' | '\u{93C}' | '\u{200C}' | '\u{200D}')
    };
    first.is_some_and(|c| c.is_alphabetic() || c == '_')
        && name.chars().all(inside)
        && name.encode_utf16().count() <= 40
}

impl Doc {
    /// All bookmarks in reading order. Of several with one name only the
    /// first counts, as in Word. One pass over the document.
    pub fn bookmarks(&self) -> Vec<Bookmark> {
        let mut out: Vec<Bookmark> = Vec::new();
        let mut names = std::collections::HashSet::new();
        for story in self.stories() {
            // The open ones by id.
            let mut open: HashMap<u32, usize> = HashMap::new();
            let mut last = None;
            for block in self.blocks_within(story) {
                let Some(p) = self.paragraph(block) else {
                    continue;
                };
                for (at, o) in p.text.objects_at() {
                    match o.bookmark_edge() {
                        Some(BookmarkEdge::Start(id, name)) => {
                            if names.insert(name.to_lowercase()) {
                                let start = Pos::new(block, at + MARK);
                                open.insert(id, out.len());
                                out.push(Bookmark {
                                    name,
                                    start,
                                    end: start,
                                    id,
                                });
                            }
                        }
                        Some(BookmarkEdge::End(id)) => {
                            if let Some(i) = open.remove(&id) {
                                out[i].end = Pos::new(block, at);
                            }
                        }
                        None => {}
                    }
                }
                last = Some(Pos::new(block, p.text.len()));
            }
            for i in open.into_values() {
                out[i].end = last.unwrap_or(out[i].start);
            }
        }
        out
    }

    /// The bookmark `name`, whatever its case.
    pub fn bookmark(&self, name: &str) -> Option<Bookmark> {
        let name = name.to_lowercase();
        let mut all = self.bookmarks().into_iter();
        all.find(|b| b.name.to_lowercase() == name)
    }

    /// All fields, those of a story in reading order and an outer one before
    /// those in its result. One pass over the document.
    pub fn fields(&self) -> Vec<Field> {
        let mut out: Vec<Option<Field>> = Vec::new();
        for story in self.stories() {
            let mut open: Vec<usize> = Vec::new();
            for block in self.blocks_within(story) {
                let Some(p) = self.paragraph(block) else {
                    continue;
                };
                for (at, o) in p.text.objects_at() {
                    let Inline::Opaque(o) = o else { continue };
                    if o.kind == FIELD_END {
                        if let Some(f) = open.pop().and_then(|i| out[i].as_mut()) {
                            f.end = Pos::new(block, at);
                        }
                        continue;
                    }
                    let Some(code) = o.field_code() else { continue };
                    let after = Pos::new(block, at + MARK);
                    let simple = o.is_whole_field();
                    if !simple {
                        open.push(out.len());
                    }
                    out.push(Some(Field {
                        code,
                        start: Pos::new(block, at),
                        result: after,
                        end: after,
                        simple,
                    }));
                }
            }
            // Fields without an end are none.
            for i in open {
                out[i] = None;
            }
        }
        out.into_iter().flatten().collect()
    }

    /// The tables of contents, and tables of figures.
    pub fn tables_of_contents(&self) -> Vec<Field> {
        let mut out = self.fields();
        out.retain(|f| !f.simple && f.name() == "TOC");
        out
    }

    /// Level 1 to 9 of a paragraph with this formatting in the outline.
    pub fn outline_level(&self, format: &ParaFormat) -> Option<u8> {
        let level = format.outline.or_else(|| self.style_outline(format));
        level.filter(|l| *l < 9).map(|l| l + 1)
    }

    fn style_outline(&self, format: &ParaFormat) -> Option<u8> {
        let style = self.para_style_id(format)?;
        let chain = self.style_chain(style);
        // The built-in headings have their level by name.
        let by_name = |s: &Style| Some(s.heading()? - 1);
        chain
            .iter()
            .rev()
            .find_map(|s| s.para.outline.or(by_name(s)))
    }

    /// The headings of the body in reading order, for a navigation pane.
    /// One pass over the document.
    pub fn headings(&self) -> Vec<Heading> {
        let mut styles: HashMap<Option<&str>, Option<u8>> = HashMap::new();
        let mut out = Vec::new();
        for block in self.blocks_within(Container::Body) {
            let Some(p) = self.paragraph(block) else {
                continue;
            };
            let f = &p.format;
            let level = match f.outline {
                Some(l) => Some(l),
                None => *styles
                    .entry(f.style.as_deref())
                    .or_insert_with(|| self.style_outline(f)),
            };
            if let Some(level) = level.filter(|l| *l < 9) {
                out.push(Heading {
                    block,
                    level: level + 1,
                    text: p.text.shown(0..p.text.len()).trim().to_string(),
                });
            }
        }
        out
    }
}

impl Style {
    /// The level of a built-in heading style, 1 to 9.
    pub fn heading(&self) -> Option<u8> {
        let name = self.name.to_lowercase();
        let level = name.strip_prefix("heading ")?.parse().ok()?;
        (self.kind == StyleKind::Paragraph && (1..=9).contains(&level)).then_some(level)
    }
}

impl RichText {
    /// The text that shows in a range as one line: what other objects than
    /// notes and markers show is part of it, deleted text is not.
    pub(crate) fn shown(&self, range: std::ops::Range<usize>) -> String {
        let mut out = String::new();
        let mut at = 0;
        let mut objects = self.objects.iter();
        for s in &self.spans {
            for (i, c) in self.text[at..at + s.len].char_indices() {
                let object = if c == OBJECT { objects.next() } else { None };
                if !range.contains(&(at + i)) || s.format.deleted.is_some() {
                    continue;
                }
                match (c, object) {
                    (OBJECT, Some(Inline::Opaque(o))) if o.anchor().is_none() => {
                        out.push_str(&o.text)
                    }
                    (OBJECT, Some(Inline::Control(c))) if !c.placeholder => out.push_str(&c.text),
                    (OBJECT, _) => {}
                    (LINE_BREAK | WRAP_BREAK, _) => out.push(' '),
                    (PAGE_BREAK | COLUMN_BREAK, _) => {}
                    (c, _) => out.push(c),
                }
            }
            at += s.len;
        }
        out
    }
}
