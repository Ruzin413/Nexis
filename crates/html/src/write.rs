//! From [`Content`] to HTML, in the words that Word and Excel write
//! themselves, so that they and web pages both understand it.

use std::collections::HashMap;
use std::fmt::Write;

use ed_model::doc::{
    Align, CharFormat, Color, FontRef, Inline, LINE_BREAK, LabelEnd, Level, LineSpacing, Media,
    NumFormat, OBJECT, PAGE_BREAK, ParaFormat, TabAlign, TabLeader, Twips, Underline,
    VerticalAlign, is_break,
};

use crate::content::{Block, Cell, Content, Line, LineKind, ListItem, Para, Table, Upright, Value};
use crate::frame::{END, START};

/// Who the page says it is from, which decides how others read it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    Sheet,
}

/// Gives the address of a picture for the page, or `None` to leave it out.
pub type Addresses<'p> = &'p mut dyn FnMut(&str, &Media) -> Option<String>;

/// A whole page with the marks that [`crate::wrap`] needs. The colors of
/// the text are RGB and its fonts have names; whoever fills a [`Content`]
/// sees to that.
pub fn write(content: &Content, kind: Kind, addresses: Addresses<'_>) -> String {
    let mut w = Writer {
        content,
        kind,
        addresses,
        out: String::new(),
        classes: HashMap::new(),
        above: HashMap::new(),
        names: Vec::new(),
        lists: Vec::new(),
        counts: HashMap::new(),
    };
    let last = content.blocks.len().saturating_sub(1);
    let single = content.open && matches!(content.blocks[..], [Block::Para(_)]);
    for (i, b) in content.blocks.iter().enumerate() {
        match b {
            Block::Para(p) if single && p.list.is_none() => w.letters(p),
            Block::Para(p) => w.para(p, !(content.open && i == last)),
            Block::Table(t) => w.table(t),
        }
    }
    let open = content.open && !single && matches!(content.blocks.last(), Some(Block::Para(_)));
    if !open {
        w.end_lists(0);
    }
    let body = std::mem::take(&mut w.out);
    let program = match kind {
        Kind::Text => "Word.Document",
        Kind::Sheet => "Excel.Sheet",
    };
    let mut page = String::with_capacity(body.len() + 2000);
    page.push_str(
        "<html xmlns:o=\"urn:schemas-microsoft-com:office:office\" \
         xmlns:w=\"urn:schemas-microsoft-com:office:word\" \
         xmlns:x=\"urn:schemas-microsoft-com:office:excel\" \
         xmlns=\"http://www.w3.org/TR/REC-html40\">\n<head>\n\
         <meta http-equiv=Content-Type content=\"text/html; charset=utf-8\">\n",
    );
    let _ = writeln!(page, "<meta name=ProgId content={program}>");
    page.push_str("<meta name=Generator content=\"Nexis\">\n<style>\n<!--\n");
    if kind == Kind::Sheet {
        page.push_str("br {mso-data-placement:same-cell;}\n");
    }
    for (i, css) in w.names.iter().enumerate() {
        let _ = writeln!(page, ".x{i} {{{css}}}");
    }
    write_lists(&content.lists, &mut page);
    page.push_str("-->\n</style>\n</head>\n<body>\n");
    page.push_str(START);
    page.push_str(&body);
    page.push_str(END);
    if open {
        w.end_lists(0);
        page.push_str(if w.out.is_empty() { "</p>" } else { &w.out });
    }
    page.push_str("\n</body>\n</html>\n");
    page
}

struct Writer<'c, 'p> {
    content: &'c Content,
    kind: Kind,
    addresses: Addresses<'p>,
    out: String,
    /// The looks of the cells of a sheet, each told once.
    classes: HashMap<String, usize>,
    /// The last look in each column and its class: most cells have the one of
    /// the cell above.
    above: HashMap<usize, (Cell, Option<CharFormat>, Option<usize>)>,
    names: Vec<String>,
    /// The `ol` and `ul` that are open: the list and the tag.
    lists: Vec<(usize, &'static str)>,
    /// The number that the next item gets.
    counts: HashMap<(usize, u8), u32>,
}

fn points(t: Twips) -> String {
    trimmed(t as f32 / 20.0) + "pt"
}

fn trimmed(n: f32) -> String {
    let text = format!("{n:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

pub(crate) fn escape(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            '\u{a0}' => out.push_str("&nbsp;"),
            c => out.push(c),
        }
    }
}

/// A value in a declaration, in quotes that an attribute in `'` can hold.
fn quoted(text: &str, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            // What would end the value, the attribute or the sheet.
            '\\' => out.push_str("\\\\"),
            '"' | '\'' | '<' | '>' | '&' => {
                let _ = write!(out, "\\{:04X}", c as u32);
            }
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out.push('"');
}

fn side(name: &str, line: Option<Line>, css: &mut String) {
    let Some(line) = line else {
        let _ = write!(css, "border-{name}:none;");
        return;
    };
    let kind = match line.kind {
        LineKind::Solid => "solid",
        LineKind::Double => "double",
        LineKind::Dotted => "dotted",
        LineKind::Dashed => "dashed",
        LineKind::DotDash => "dot-dash",
        LineKind::DotDotDash => "dot-dot-dash",
        LineKind::Hair => "hairline",
    };
    let width = trimmed(line.width as f32 / 8.0);
    let _ = write!(css, "border-{name}:{width}pt {kind} ");
    match line.color {
        Some(c) => {
            let _ = write!(css, "#{c:06X};");
        }
        None => css.push_str("windowtext;"),
    }
}

fn align_name(align: &Align) -> Option<&'static str> {
    Some(match align {
        Align::Left => "left",
        Align::Center => "center",
        Align::Right => "right",
        Align::Justify | Align::Distribute => "justify",
        Align::Other(_) => return None,
    })
}

/// Letters whose fonts and sizes are those of complex scripts.
fn is_complex(c: char) -> bool {
    matches!(c, '\u{590}'..='\u{8FF}' | '\u{900}'..='\u{DFF}' | '\u{E00}'..='\u{EFF}'
        | '\u{1CD0}'..='\u{1CFF}' | '\u{A8E0}'..='\u{A8FF}' | '\u{200C}' | '\u{200D}')
}

/// `text` in pieces that are complex or not. Blanks, digits and signs go
/// with the letters before them.
fn scripts(text: &str) -> Vec<(bool, &str)> {
    let mut out: Vec<(bool, &str)> = Vec::new();
    let (mut from, mut now) = (0, None);
    for (i, c) in text.char_indices() {
        let kind = match c {
            c if is_complex(c) => true,
            c if c.is_alphabetic() => false,
            _ => continue,
        };
        if now.is_some_and(|n| n != kind) {
            out.push((!kind, &text[from..i]));
            from = i;
        }
        now = Some(kind);
    }
    if from < text.len() {
        out.push((now.unwrap_or(false), &text[from..]));
    }
    out
}

fn letters_css(f: &CharFormat, complex: bool) -> String {
    let mut css = String::new();
    let (size, font, other) = match complex {
        true => (f.size_cs.or(f.size), &f.font_cs, &f.font),
        false => (f.size, &f.font, &f.font_cs),
    };
    if let Some(s) = size {
        let _ = write!(css, "font-size:{}pt;", trimmed(s as f32 / 2.0));
    }
    let (name, more) = match complex {
        true => ("mso-ansi-font-size", f.size),
        false => ("mso-bidi-font-size", f.size_cs),
    };
    if let Some(s) = more.filter(|s| Some(*s) != size) {
        let _ = write!(css, "{name}:{}pt;", trimmed(s as f32 / 2.0));
    }
    let name = |f: &Option<FontRef>| match f {
        Some(FontRef::Name(n)) => Some(n.clone()),
        _ => None,
    };
    if let Some(n) = name(font).or_else(|| name(other)) {
        css.push_str("font-family:");
        quoted(&n, &mut css);
        css.push(';');
    }
    if let Some(n) = name(other) {
        css.push_str(match complex {
            true => "mso-ascii-font-family:",
            false => "mso-bidi-font-family:",
        });
        quoted(&n, &mut css);
        css.push(';');
    }
    if let Some(Color::Rgb(c)) = f.color {
        let _ = write!(css, "color:#{c:06X};");
    }
    if let Some(c) = f.highlight.and_then(|h| h.rgb()) {
        let _ = write!(css, "background:#{c:06X};mso-highlight:#{c:06X};");
    }
    if let Some(s) = f.spacing.filter(|s| *s != 0) {
        let _ = write!(css, "letter-spacing:{}pt;", trimmed(s as f32 / 100.0));
    }
    if let Some(r) = f.raise.filter(|r| *r != 0) {
        let up = r as f32 / 2.0;
        let (down, up) = (trimmed(-up), trimmed(up));
        let _ = write!(css, "position:relative;top:{down}pt;mso-text-raise:{up}pt;");
    }
    let line = match &f.underline {
        Some(Underline::Double) => "double",
        Some(Underline::Thick) => "thick",
        Some(Underline::Dotted) => "dotted",
        Some(Underline::Dash) => "dash",
        Some(Underline::Wave) => "wave",
        Some(Underline::Words) => "words",
        _ => "",
    };
    if !line.is_empty() {
        let _ = write!(css, "text-underline:{line};");
    }
    css
}

/// `level` is that of the list the paragraph is in: only an indent of its own
/// is told, as others take the one of the list besides.
fn para_css(f: &ParaFormat, level: Option<&Level>) -> String {
    let mut css = String::new();
    let of_list = |name: &str| {
        let l = level.filter(|_| matches!(name, "left" | "right"));
        l.is_some_and(|l| name == "right" || l.para.indent_left == f.indent_left)
    };
    let margins = [f.space_before, f.indent_right, f.space_after, f.indent_left];
    let sides = ["top", "right", "bottom", "left"];
    for (name, m) in sides.iter().zip(margins) {
        if of_list(name) {
            continue;
        }
        // Counted from where the list puts it.
        let from = level.and_then(|l| l.para.indent_left);
        let from = from.filter(|_| *name == "left").unwrap_or(0);
        let m = m.map(|m| m - from);
        let _ = write!(css, "margin-{name}:{};", points(m.unwrap_or(0)));
    }
    if let Some(first) = f.indent_first.filter(|i| *i != 0 && level.is_none()) {
        let _ = write!(css, "text-indent:{};", points(first));
    }
    if let Some(a) = f
        .align
        .as_ref()
        .and_then(align_name)
        .filter(|a| *a != "left")
    {
        let _ = write!(css, "text-align:{a};");
    }
    match f.line_spacing {
        Some(LineSpacing::Auto(n)) if n != 240 => {
            let _ = write!(css, "line-height:{}%;", trimmed(n as f32 / 2.4));
        }
        Some(LineSpacing::Exact(t)) => {
            let _ = write!(
                css,
                "line-height:{};mso-line-height-rule:exactly;",
                points(t)
            );
        }
        Some(LineSpacing::AtLeast(t)) => {
            let _ = write!(css, "line-height:{};", points(t));
        }
        _ => css.push_str("line-height:normal;"),
    }
    if let Some(Color::Rgb(c)) = f.shading {
        let _ = write!(css, "background:#{c:06X};");
    }
    for (on, text) in [
        (f.page_break_before, "page-break-before:always;"),
        (f.keep_next, "page-break-after:avoid;"),
        (f.keep_lines, "page-break-inside:avoid;"),
    ] {
        if on == Some(true) {
            css.push_str(text);
        }
    }
    if let Some(b) = &f.borders {
        let lines = b.lines();
        for (i, name) in ["top", "left", "bottom", "right"].iter().enumerate() {
            if let Some(l) = lines[i] {
                let line = Line {
                    kind: LineKind::Solid,
                    width: l.width.into(),
                    color: l.color,
                };
                side(name, Some(line), &mut css);
            }
        }
    }
    let tabs = f.tabs.iter().flat_map(|t| t.iter());
    let mut stops = String::new();
    for t in tabs {
        let align = match t.align {
            TabAlign::Left => "",
            TabAlign::Center => "center ",
            TabAlign::Right => "right ",
            TabAlign::Decimal => "decimal ",
            TabAlign::Bar => "bar ",
            TabAlign::Clear => continue,
        };
        let leader = match t.leader {
            TabLeader::None => "",
            TabLeader::Hyphen => "dashed ",
            TabLeader::Underscore | TabLeader::Heavy => "lined ",
            TabLeader::Dot | TabLeader::MiddleDot => "dotted ",
        };
        let _ = write!(stops, "{align}{leader}{} ", points(t.pos));
    }
    if !stops.is_empty() {
        let _ = write!(css, "tab-stops:{};", stops.trim_end());
    }
    css
}

/// The tag and class of a paragraph in a style.
fn tag_of(style: Option<&str>) -> (String, &'static str) {
    let style = style.unwrap_or_default();
    if let Some(n) = style
        .strip_prefix("heading ")
        .filter(|n| matches!(n.as_bytes(), [b'1'..=b'6']))
    {
        return (format!("h{n}"), "");
    }
    let class = match style {
        "title" => "MsoTitle",
        "subtitle" => "MsoSubtitle",
        "quote" => "MsoQuote",
        "caption" => "MsoCaption",
        "no spacing" => "MsoNoSpacing",
        "list paragraph" => "MsoListParagraph",
        _ => "MsoNormal",
    };
    ("p".into(), class)
}

impl Writer<'_, '_> {
    fn para(&mut self, p: &Para, ends: bool) {
        let level = p.list.and_then(|l| {
            let levels = self.content.lists.get(l.list)?;
            levels.get(usize::from(l.level))
        });
        let mut css = para_css(&p.text.format, level);
        let (tag, class) = match p.list {
            Some(item) => {
                self.open_list(item);
                let _ = write!(
                    css,
                    "mso-list:l{0} level{1} lfo{2};",
                    item.list,
                    item.level + 1,
                    item.list + 1
                );
                ("li".to_string(), tag_of(p.style.as_deref()).1)
            }
            None => {
                self.end_lists(0);
                tag_of(p.style.as_deref())
            }
        };
        self.out.push('\n');
        self.out.push('<');
        self.out.push_str(&tag);
        if !class.is_empty() {
            let _ = write!(self.out, " class={class}");
        }
        let _ = write!(self.out, " style='{css}'>");
        let empty = p.text.text.is_empty();
        if empty {
            self.out.push_str("&nbsp;");
        } else {
            self.letters(p);
        }
        if ends {
            let _ = write!(self.out, "</{tag}>");
        }
    }

    // ---- Lists ----

    fn open_list(&mut self, item: ListItem) {
        let depth = usize::from(item.level) + 1;
        // Another list begins anew.
        let same = self.lists.iter().all(|l| l.0 == item.list);
        self.end_lists(if same { depth } else { 0 });
        let levels = self.content.lists.get(item.list);
        while self.lists.len() < depth {
            let i = self.lists.len();
            let level = levels.and_then(|l| l.get(i));
            let format = level.map(|l| &l.format);
            let start = level.map_or(1, |l| l.start);
            let next = *self.counts.get(&(item.list, i as u8)).unwrap_or(&start);
            let kind = match format {
                Some(NumFormat::Bullet | NumFormat::None) | None => None,
                Some(NumFormat::LowerLetter) => Some("a"),
                Some(NumFormat::UpperLetter) => Some("A"),
                Some(NumFormat::LowerRoman) => Some("i"),
                Some(NumFormat::UpperRoman) => Some("I"),
                Some(_) => Some("1"),
            };
            let tag = match kind {
                Some(k) => {
                    let _ = write!(
                        self.out,
                        "\n<ol style='margin-top:0;margin-bottom:0' start={next} type={k}>"
                    );
                    "ol"
                }
                None => {
                    let shape = ["disc", "circle", "square"][i % 3];
                    let _ = write!(
                        self.out,
                        "\n<ul style='margin-top:0;margin-bottom:0' type={shape}>"
                    );
                    "ul"
                }
            };
            self.lists.push((item.list, tag));
        }
        let start = levels
            .and_then(|l| l.get(item.level as usize))
            .map_or(1, |l| l.start);
        *self.counts.entry((item.list, item.level)).or_insert(start) += 1;
        // The levels below count from the start again.
        self.counts
            .retain(|(list, level), _| *list != item.list || *level <= item.level);
    }

    fn end_lists(&mut self, depth: usize) {
        while self.lists.len() > depth {
            if let Some((_, tag)) = self.lists.pop() {
                let _ = write!(self.out, "\n</{tag}>");
            }
        }
    }

    // ---- Text ----

    fn letters(&mut self, p: &Para) {
        let text = &p.text.text;
        let mut at = 0;
        let mut objects = text.objects.iter();
        for s in &text.spans {
            let run = &text.text[at..at + s.len];
            at += s.len;
            let f = &s.format;
            let url = f.link.as_ref().and_then(|l| l.url.as_deref());
            if let Some(url) = url {
                self.out.push_str("<a href=\"");
                escape(url, &mut self.out);
                self.out.push_str("\">");
            }
            for (complex, part) in scripts(run) {
                self.run(part, f, complex, &mut objects);
            }
            if url.is_some() {
                self.out.push_str("</a>");
            }
        }
    }

    fn run<'o>(
        &mut self,
        text: &str,
        f: &CharFormat,
        complex: bool,
        objects: &mut impl Iterator<Item = &'o Inline>,
    ) {
        let css = letters_css(f, complex);
        let (bold, italic) = match complex {
            true => (f.bold_cs.or(f.bold), f.italic_cs.or(f.italic)),
            false => (f.bold, f.italic),
        };
        let line = f.underline.as_ref().is_some_and(|u| *u != Underline::None);
        let mut tags = Vec::new();
        for (on, tag) in [
            (bold == Some(true), "b"),
            (italic == Some(true), "i"),
            (line, "u"),
            (f.strike == Some(true) || f.double_strike == Some(true), "s"),
            (f.vertical == Some(VerticalAlign::Superscript), "sup"),
            (f.vertical == Some(VerticalAlign::Subscript), "sub"),
        ] {
            if on {
                let _ = write!(self.out, "<{tag}>");
                tags.push(tag);
            }
        }
        if !css.is_empty() {
            let lang = f.language_cs.as_deref().filter(|_| complex);
            let lang = lang.filter(|l| l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'));
            let lang = lang.map(|l| format!(" lang={l}")).unwrap_or_default();
            let _ = write!(self.out, "<span{lang} style='{css}'>");
        }
        self.characters(text, objects);
        if !css.is_empty() {
            self.out.push_str("</span>");
        }
        for tag in tags.iter().rev() {
            let _ = write!(self.out, "</{tag}>");
        }
    }

    fn characters<'o>(&mut self, text: &str, objects: &mut impl Iterator<Item = &'o Inline>) {
        let mut chars = text.chars().peekable();
        let mut plain = String::new();
        // The first blank of a run could be lost at the start of a line.
        let mut start = true;
        while let Some(c) = chars.next() {
            match c {
                ' ' if start || chars.peek() == Some(&' ') => {
                    escape(&std::mem::take(&mut plain), &mut self.out);
                    let mut n = 1;
                    while chars.next_if_eq(&' ').is_some() {
                        n += 1;
                    }
                    if n == 1 {
                        self.out.push(' ');
                    } else {
                        self.out.push_str("<span style='mso-spacerun:yes'>");
                        self.out.push_str(&"&nbsp;".repeat(n - 1));
                        self.out.push_str(" </span>");
                    }
                }
                '\t' => {
                    escape(&std::mem::take(&mut plain), &mut self.out);
                    self.out
                        .push_str("<span style='mso-tab-count:1'>&nbsp;&nbsp;&nbsp;&nbsp;</span>");
                }
                PAGE_BREAK => {
                    escape(&std::mem::take(&mut plain), &mut self.out);
                    self.out
                        .push_str("<br clear=all style='page-break-before:always'>");
                }
                c if c == LINE_BREAK || is_break(c) => {
                    escape(&std::mem::take(&mut plain), &mut self.out);
                    self.out.push_str("<br>");
                }
                OBJECT => {
                    escape(&std::mem::take(&mut plain), &mut self.out);
                    if let Some(o) = objects.next() {
                        self.object(o);
                    }
                }
                c if (c as u32) < 0x20 => {}
                c => plain.push(c),
            }
            start = false;
        }
        escape(&plain, &mut self.out);
    }

    fn object(&mut self, object: &Inline) {
        let Inline::Image(i) = object else { return };
        let Some(media) = self.content.media.get(&i.media) else {
            return;
        };
        let Some(url) = (self.addresses)(&i.media, media) else {
            return;
        };
        let pixels = |e: i64| (e as f64 / 9525.0).round().max(1.0);
        let (w, h) = (pixels(i.width), pixels(i.height));
        let _ = write!(self.out, "<img width={w} height={h} src=\"");
        escape(&url, &mut self.out);
        self.out.push_str("\" alt=\"");
        escape(&i.description, &mut self.out);
        self.out.push_str("\">");
    }

    // ---- Tables ----

    fn table(&mut self, t: &Table) {
        self.end_lists(0);
        let sheet = self.kind == Kind::Sheet;
        let mut css = String::from("border-collapse:collapse;");
        if t.indent != 0 {
            let _ = write!(css, "margin-left:{};", points(t.indent));
        }
        let place = t
            .align
            .as_ref()
            .and_then(align_name)
            .filter(|a| *a != "left");
        let place = place.map(|a| format!(" align={a}")).unwrap_or_default();
        let _ = write!(
            self.out,
            "\n<table border=0 cellspacing=0 cellpadding=0{place} style='{css}'>"
        );
        if sheet || t.columns.iter().all(Option::is_some) {
            for w in &t.columns {
                match w {
                    Some(w) => {
                        let (pixels, wide) = ((*w as f32 / 15.0).round(), points(*w));
                        let _ = write!(self.out, "\n<col width={pixels} style='width:{wide}'>");
                    }
                    None => self.out.push_str("\n<col>"),
                }
            }
        }
        // The columns that a cell above covers, to leave them out.
        let mut covered = vec![0usize; t.columns.len()];
        for row in &t.rows {
            self.out.push_str("\n<tr");
            if let Some(h) = row.height {
                let _ = write!(self.out, " style='height:{}'", points(h));
            }
            self.out.push('>');
            let mut cells = row.cells.iter().peekable();
            let mut at = 0;
            while at < covered.len() {
                if let Some(c) = cells.next_if(|c| c.column <= at) {
                    self.cell(c, t);
                    let end = (at + c.columns.max(1)).min(covered.len());
                    covered[at..end].fill(c.rows.max(1));
                    at = end;
                } else if covered[at] == 0 {
                    self.out.push_str("<td></td>");
                    at += 1;
                } else {
                    at += 1;
                }
            }
            covered.iter_mut().for_each(|c| *c = c.saturating_sub(1));
            self.out.push_str("</tr>");
        }
        self.out.push_str("\n</table>");
    }

    fn cell(&mut self, c: &Cell, t: &Table) {
        let mut attrs = String::new();
        if c.columns > 1 {
            let _ = write!(attrs, " colspan={}", c.columns);
        }
        if c.rows > 1 {
            let _ = write!(attrs, " rowspan={}", c.rows);
        }
        if self.kind == Kind::Sheet {
            return self.sheet_cell(c, attrs);
        }
        let mut css = String::new();
        let own = t.columns.get(c.column).copied().flatten();
        if let Some(w) = c.width.or(own.filter(|_| c.columns == 1)) {
            let _ = write!(css, "width:{};", points(w));
        }
        for (name, p) in ["left", "right", "top", "bottom"].iter().zip(c.padding) {
            let usual = if matches!(*name, "left" | "right") {
                108
            } else {
                0
            };
            let _ = write!(css, "padding-{name}:{};", points(p.unwrap_or(usual)));
        }
        self.frame(c, &mut css);
        let _ = write!(self.out, "\n<td{attrs} style='{css}'>");
        let lists = std::mem::take(&mut self.lists);
        for b in &c.blocks {
            match b {
                Block::Para(p) => self.para(p, true),
                Block::Table(t) => self.table(t),
            }
        }
        self.end_lists(0);
        self.lists = lists;
        self.out.push_str("</td>");
    }

    /// The lines, the color and where the text stands.
    fn frame(&self, c: &Cell, css: &mut String) {
        for (name, line) in ["left", "right", "top", "bottom"].iter().zip(c.lines) {
            if line.is_some() || self.kind == Kind::Text {
                side(name, line, css);
            }
        }
        if let Some(f) = c.fill {
            let _ = write!(css, "background:#{f:06X};");
        }
        match c.upright {
            Some(Upright::Middle) => css.push_str("vertical-align:middle;"),
            Some(Upright::Bottom) => css.push_str("vertical-align:bottom;"),
            Some(Upright::Top) => css.push_str("vertical-align:top;"),
            None if self.kind == Kind::Text => css.push_str("vertical-align:top;"),
            None => {}
        }
    }

    /// The class for the look of a cell and of its text.
    fn class_of(&mut self, c: &Cell, chars: Option<&CharFormat>) -> Option<usize> {
        if let Some((a, f, class)) = self.above.get(&c.column) {
            let frame = (a.lines, a.fill, a.upright) == (c.lines, c.fill, c.upright);
            let text = (a.no_wrap, &a.align) == (c.no_wrap, &c.align);
            if frame && text && a.number_format == c.number_format && f.as_ref() == chars {
                return *class;
            }
        }
        let mut css = String::new();
        self.frame(c, &mut css);
        if c.no_wrap {
            css.push_str("white-space:nowrap;");
        }
        if let Some(a) = c.align.as_ref().and_then(align_name) {
            let _ = write!(css, "text-align:{a};");
        }
        if let Some(f) = &c.number_format {
            css.push_str("mso-number-format:");
            quoted(f, &mut css);
            css.push(';');
        }
        if let Some(f) = chars {
            css.push_str(&letters_css(f, false));
            for (on, text) in [
                (f.bold == Some(true), "font-weight:700;"),
                (f.italic == Some(true), "font-style:italic;"),
                (f.strike == Some(true), "text-decoration:line-through;"),
                (
                    f.underline.as_ref().is_some_and(|u| *u != Underline::None),
                    "text-decoration:underline;",
                ),
            ] {
                if on {
                    css.push_str(text);
                }
            }
        }
        let class = (!css.is_empty()).then(|| {
            let next = self.names.len();
            *self.classes.entry(css).or_insert_with_key(|css| {
                self.names.push(css.clone());
                next
            })
        });
        let look = Cell {
            blocks: Vec::new(),
            formula: None,
            value: None,
            ..c.clone()
        };
        self.above.insert(c.column, (look, chars.cloned(), class));
        class
    }

    /// A cell of a sheet: its text in one look, which the cell has.
    fn sheet_cell(&mut self, c: &Cell, mut attrs: String) {
        match &c.value {
            Some(Value::Number(n)) => {
                let _ = write!(attrs, " x:num=\"{n}\"");
                if c.align.is_none() {
                    attrs.push_str(" align=right");
                }
            }
            Some(Value::Text) => attrs.push_str(" x:str"),
            Some(Value::Bool(b)) => {
                let _ = write!(attrs, " x:bool=\"{}\"", if *b { "TRUE" } else { "FALSE" });
            }
            Some(Value::Error) => attrs.push_str(" x:err"),
            None => {}
        }
        let para = c.blocks.iter().find_map(|b| match b {
            Block::Para(p) => Some(p),
            Block::Table(_) => None,
        });
        let looks = para.map_or(&[][..], |p| &p.text.text.spans);
        let one = match looks {
            [one] => Some(&one.format),
            _ => None,
        };
        if let Some(class) = self.class_of(c, one) {
            let _ = write!(attrs, " class=x{class}");
        }
        let _ = write!(self.out, "\n<td{attrs}>");
        match (para, one) {
            (Some(p), Some(f)) => {
                let url = f.link.as_ref().and_then(|l| l.url.as_deref());
                if let Some(url) = url {
                    self.out.push_str("<a href=\"");
                    escape(url, &mut self.out);
                    self.out.push_str("\">");
                }
                self.characters(&p.text.text.text, &mut p.text.text.objects.iter());
                if url.is_some() {
                    self.out.push_str("</a>");
                }
            }
            (Some(p), None) => self.letters(p),
            _ => {}
        }
        self.out.push_str("</td>");
    }
}

fn write_lists(lists: &[Vec<Level>], out: &mut String) {
    for (n, levels) in lists.iter().enumerate() {
        let _ = writeln!(out, "@list l{n} {{mso-list-id:{};}}", 100 + n);
        for (i, l) in levels.iter().enumerate().take(9) {
            let _ = write!(out, "@list l{n}:level{} {{", i + 1);
            let format = match &l.format {
                NumFormat::Bullet => "bullet",
                NumFormat::LowerLetter => "alpha-lower",
                NumFormat::UpperLetter => "alpha-upper",
                NumFormat::LowerRoman => "roman-lower",
                NumFormat::UpperRoman => "roman-upper",
                NumFormat::DecimalZero => "arabic-leading-zero",
                NumFormat::Ordinal => "ordinal",
                NumFormat::Devanagari => "hindi-numbers",
                NumFormat::None => "none",
                NumFormat::Other(n) => match n.as_str() {
                    "hindiVowels" => "hindi-vowels",
                    "hindiConsonants" => "hindi-consonants",
                    "hindiCounting" => "hindi-counting",
                    _ => "",
                },
                NumFormat::Decimal => "",
            };
            if !format.is_empty() {
                let _ = write!(out, "mso-level-number-format:{format};");
            }
            if l.start != 1 {
                let _ = write!(out, "mso-level-start-at:{};", l.start);
            }
            out.push_str("mso-level-text:");
            quoted(&l.text, out);
            out.push(';');
            match l.end {
                LabelEnd::Tab => {}
                LabelEnd::Space => out.push_str("mso-level-suffix:space;"),
                LabelEnd::Nothing => out.push_str("mso-level-suffix:none;"),
            }
            if l.legal {
                out.push_str("mso-level-legal-format:yes;");
            }
            if let Some(a) = align_name(&l.align) {
                let _ = write!(out, "mso-level-number-position:{a};");
            }
            let left = l.para.indent_left.unwrap_or(0);
            let first = l.para.indent_first.unwrap_or(0);
            let _ = write!(
                out,
                "margin-left:{};text-indent:{};",
                points(left),
                points(first)
            );
            if let Some(FontRef::Name(f)) = &l.chars.font {
                out.push_str("font-family:");
                quoted(f, out);
                out.push(';');
            }
            out.push_str("}\n");
        }
    }
}
