//! The look of another document for this one: its theme, styles, page,
//! headers, lists and tables, with none of its words. What it says by
//! formatting text directly counts as the look of its styles, as many
//! documents are made that way.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use ed_model::doc::{
    AbstractNum, Block, BlockId, CharFormat, Color, Container, Doc, FontRef, Fragment, HeaderKind,
    HeaderPages, HeaderPlace, Inline, NumFormat, OBJECT, PageSetup, ParaFormat, Paragraph, Pos,
    Section, ShapeFill, Span, Style, StyleKind, Table, Theme,
};
use ed_model::doc_ops::DocOp;
use ed_model::history::Document;

use super::carry::{Carrier, is_plain_markup};
use super::markup::{self, with_property};
use super::signs::is_sign_font;
use super::table_design::prefix;
use super::table_edit::{CELL_ORDER, TABLE_ORDER};

/// Most styles that come from another document.
const MOST_STYLES: usize = 300;
/// A longer line is no heading.
const LONGEST_HEADING: usize = 120;
/// Levels that sizes are told apart in: the title and three headings.
const LEVELS: [&str; 4] = ["Title", "heading 1", "heading 2", "heading 3"];
/// Words that say which page it is; all others in a header are text.
const PAGE_WORDS: [&str; 9] = ["page", "pages", "of", "p", "pg", "पृष्ठ", "पाना", "पेज", "को"];
/// Whether a word in a header or footer only says which page it is.
pub fn is_page_word(word: &str) -> bool {
    PAGE_WORDS.contains(&word.to_lowercase().as_str())
}

/// Fonts of before Unicode, which show Nepali letters for Latin ones: in
/// any other font the text cannot be read.
const OLD_NEPALI: [&str; 14] = [
    "preeti",
    "kantipur",
    "sagarmatha",
    "himali",
    "himalb",
    "himchuli",
    "pcs nepali",
    "kanchan",
    "fontasy",
    "ganess",
    "navjeevan",
    "aakriti",
    "shangrila",
    "sumod",
];

/// A style as the text of a document uses it.
#[derive(Clone, Debug, PartialEq)]
pub struct StyleUse {
    pub name: String,
    pub paragraphs: usize,
    pub font: String,
    /// In points.
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    /// 0xRRGGBB; `None` is the usual black.
    pub color: Option<u32>,
    /// The level of a heading, from 1.
    pub level: Option<u8>,
}

/// How a document looks, without its words.
#[derive(Clone, Debug, PartialEq)]
pub struct LookOf {
    /// The most used first.
    pub styles: Vec<StyleUse>,
    pub page: PageSetup,
    pub header: bool,
    pub footer: bool,
    pub page_numbers: bool,
    pub tables: usize,
    pub theme: Theme,
}

/// What was taken over, to be done to the document in this order, and what
/// could not be, in words.
#[derive(Clone, Debug, Default)]
pub struct Looked {
    pub ops: Vec<DocOp>,
    pub notes: Vec<String>,
}

fn is_old_nepali(font: &str) -> bool {
    let font = font.trim().to_lowercase();
    OLD_NEPALI.iter().any(|f| font.starts_with(f))
}

/// The run most of a paragraph's letters are in.
fn main_run(p: &Paragraph) -> CharFormat {
    let mut at = 0;
    let mut best: (usize, Option<&CharFormat>) = (0, None);
    for s in &p.text.spans {
        let letters = p.text.text[at..at + s.len].trim().len();
        at += s.len;
        if letters > best.0 {
            best = (letters, Some(&s.format));
        }
    }
    best.1.cloned().unwrap_or_default()
}

/// Paragraphs of the body that are not in a table, with some text.
fn lines(doc: &Doc) -> impl Iterator<Item = (BlockId, &Paragraph)> {
    let all = doc.body().iter();
    let all = all.filter_map(|id| Some((*id, doc.paragraph(*id)?)));
    all.filter(|(_, p)| p.text.text.chars().any(|c| c.is_alphanumeric()))
}

/// Headings that are only told by larger or bold letters, with their place
/// in [`LEVELS`]. None where there are real headings: then the rest is meant
/// to be as it is.
fn drawn_headings(doc: &Doc) -> Vec<(BlockId, usize)> {
    if !doc.headings().is_empty() {
        return Vec::new();
    }
    let mut looks: HashMap<(ParaFormat, CharFormat), (u32, bool)> = HashMap::new();
    let mut all: Vec<(BlockId, usize, (u32, bool), bool)> = Vec::new();
    for (id, p) in lines(doc) {
        // Most paragraphs share a few formats.
        let run = main_run(p);
        let key = looks
            .entry((p.format.clone(), run))
            .or_insert_with_key(|(para, run)| {
                let e = doc.effective_char(&doc.resolve_char(para, run));
                (e.size, e.bold)
            });
        let text = p.text.text.trim();
        let long = text.chars().count();
        let ends = text.ends_with(['.', ',', ';', '।']);
        let short = long <= LONGEST_HEADING && !ends && p.format.list.is_none_or(|l| l == 0);
        all.push((id, long, *key, short));
    }
    let mut sizes: BTreeMap<u32, usize> = BTreeMap::new();
    for (_, long, (size, _), _) in &all {
        *sizes.entry(*size).or_default() += long;
    }
    let Some(body) = sizes.iter().max_by_key(|s| s.1).map(|s| *s.0) else {
        return Vec::new();
    };
    // After the last text there are names and dates, not headings.
    let is_text = |a: &(BlockId, usize, (u32, bool), bool)| a.2 == (body, false) && a.1 > 60;
    let Some(last) = all.iter().rposition(is_text) else {
        return Vec::new();
    };
    let all = &all[..last];
    let mut keys: BTreeMap<(u32, bool), usize> = BTreeMap::new();
    let stands_out = |k: &(u32, bool)| k.0 > body + 1 || (k.0 == body && k.1);
    for a in all.iter().filter(|a| a.3 && stands_out(&a.2)) {
        *keys.entry(a.2).or_default() += 1;
    }
    // One bold line of the usual size is only a bold line.
    keys.retain(|k, count| k.0 > body + 1 || *count > 1);
    let order: Vec<(u32, bool)> = keys.keys().rev().copied().collect();
    let mut from = 1;
    if let Some(top) = order.first()
        && keys[top] == 1
        && all.first().is_some_and(|a| a.2 == *top)
    {
        from = 0;
    }
    let level = |k: &(u32, bool)| {
        let at = order.iter().position(|o| o == k)?;
        Some((from + at).min(LEVELS.len() - 1))
    };
    let found = all.iter().filter(|a| a.3);
    found.filter_map(|a| Some((a.0, level(&a.2)?))).collect()
}

/// What of a format can stand in a style in its place.
fn letters(f: &CharFormat) -> CharFormat {
    CharFormat {
        font: f.font.clone(),
        font_east_asia: f.font_east_asia.clone(),
        font_cs: f.font_cs.clone(),
        size: f.size,
        size_cs: f.size_cs,
        color: f.color.clone(),
        ..CharFormat::default()
    }
}

fn spaces(f: &ParaFormat) -> ParaFormat {
    ParaFormat {
        align: f.align.clone(),
        space_before: f.space_before,
        space_after: f.space_after,
        line_spacing: f.line_spacing,
        ..ParaFormat::default()
    }
}

/// The direct formatting that most of these paragraphs have in common.
fn usual<'p>(all: impl Iterator<Item = &'p Paragraph>) -> (CharFormat, ParaFormat) {
    let mut runs: HashMap<CharFormat, usize> = HashMap::new();
    let mut paras: HashMap<ParaFormat, usize> = HashMap::new();
    for p in all {
        *paras.entry(spaces(&p.format)).or_default() += 1;
        for s in &p.text.spans {
            *runs.entry(letters(&s.format)).or_default() += s.len;
        }
    }
    fn most<T: std::hash::Hash + Eq + Default>(all: HashMap<T, usize>) -> T {
        let whole: usize = all.values().sum();
        let best = all.into_iter().max_by_key(|a| a.1);
        // Three of five, or it is not the look of all.
        let best = best.filter(|b| b.1 * 5 >= whole * 3);
        best.map(|b| b.0).unwrap_or_default()
    }
    (most(runs), most(paras))
}

fn default_id(doc: &Doc) -> String {
    let style = doc.default_style(StyleKind::Paragraph);
    style.map(|s| s.id.clone()).unwrap_or_default()
}

/// The style a paragraph has, the usual one when it names none.
fn style_id<'d>(doc: &'d Doc, f: &'d ParaFormat, usual: &'d str) -> &'d str {
    let own = f.style.as_deref();
    own.filter(|s| doc.styles.contains_key(*s)).unwrap_or(usual)
}

/// `doc` with what its text shows directly put into its styles, ready for
/// [`take_look`]. Only its look counts from here on.
pub fn ready_to_copy(doc: &Doc) -> Doc {
    let mut out = doc.clone();
    let found = drawn_headings(&out);
    for (level, name) in LEVELS.iter().enumerate() {
        let of = found.iter().filter(|f| f.1 == level).map(|f| f.0);
        name_heading(&mut out, name, &of.collect::<Vec<_>>());
    }
    let normal = default_id(&out);
    let mut used: BTreeMap<String, Vec<BlockId>> = BTreeMap::new();
    for (id, p) in lines(&out) {
        let style = style_id(&out, &p.format, &normal);
        used.entry(style.to_owned()).or_default().push(id);
    }
    for (style, blocks) in used {
        let all = blocks.iter().filter_map(|b| out.paragraph(*b));
        let (chars, para) = usual(all);
        if let Some(s) = out.styles.get_mut(&style) {
            s.chars = s.chars.overlay(&chars);
            s.para = s.para.overlay(&para);
        }
    }
    out
}

/// Gives headings that were only drawn a style that looks like them.
fn name_heading(doc: &mut Doc, name: &str, blocks: &[BlockId]) {
    let Some(p) = blocks.first().and_then(|b| doc.paragraph(*b)) else {
        return;
    };
    let style = doc.style_named(name).cloned();
    let Some(mut style) = style.or_else(|| doc.builtin_style(name)) else {
        return;
    };
    let run = doc.resolve_char(&p.format, &main_run(p));
    let look = doc.resolve_para(&p.format);
    style.chars = CharFormat {
        bold: Some(run.bold.unwrap_or(false)),
        bold_cs: Some(run.bold_cs.or(run.bold).unwrap_or(false)),
        italic: Some(run.italic.unwrap_or(false)),
        italic_cs: Some(run.italic_cs.or(run.italic).unwrap_or(false)),
        color: Some(run.color.clone().unwrap_or(Color::Auto)),
        spacing: run.spacing,
        underline: run.underline.clone(),
        ..letters(&run)
    };
    style.para = ParaFormat {
        outline: style.para.outline,
        keep_next: Some(true),
        borders: look.borders.clone(),
        shading: look.shading.clone(),
        ..spaces(&look)
    };
    let id = style.id.clone();
    doc.styles.insert(id.clone(), style);
    for b in blocks {
        let format = ParaFormat {
            style: Some(id.clone()),
            ..ParaFormat::default()
        };
        let _ = doc.apply(&DocOp::SetParaFormat { block: *b, format });
    }
}

/// How `like`, made by [`ready_to_copy`], looks.
pub fn look_of(like: &Doc) -> LookOf {
    let normal = default_id(like);
    let mut used: HashMap<&str, usize> = HashMap::new();
    for (_, p) in lines(like) {
        *used.entry(style_id(like, &p.format, &normal)).or_default() += 1;
    }
    let mut styles: Vec<StyleUse> = Vec::new();
    for (id, paragraphs) in used {
        let Some(s) = like.styles.get(id) else {
            continue;
        };
        let para = ParaFormat {
            style: Some(id.to_owned()),
            ..ParaFormat::default()
        };
        let e = like.effective_char(&like.resolve_char(&para, &CharFormat::default()));
        styles.push(StyleUse {
            name: s.name.clone(),
            paragraphs,
            font: e.font,
            size: e.size as f32 / 2.,
            bold: e.bold,
            italic: e.italic,
            color: e.color.filter(|c| *c != 0),
            level: like.outline_level(&para),
        });
    }
    styles.sort_by(|a, b| (b.paragraphs, &a.name).cmp(&(a.paragraphs, &b.name)));
    let section = main_section(like);
    let place = |kind| like.header_for(section, kind, HeaderPages::Default);
    let numbers = |place: Option<HeaderPlace>| {
        place.is_some_and(|p| {
            story(like, p).iter().any(|b| {
                let p = like.paragraph(*b);
                p.is_some_and(|p| p.text.objects.iter().any(|o| o.page_field().is_some()))
            })
        })
    };
    let (header, footer) = (place(HeaderKind::Header), place(HeaderKind::Footer));
    LookOf {
        styles,
        page: like.section_page(section).copied().unwrap_or(like.page),
        header: header.is_some(),
        footer: footer.is_some(),
        page_numbers: numbers(header) || numbers(footer),
        tables: like
            .body()
            .iter()
            .filter(|b| like.table(**b).is_some())
            .count(),
        theme: like.theme.clone(),
    }
}

/// The section with the most text: not the one of the cover.
fn main_section(doc: &Doc) -> Section {
    let mut sections = doc.sections().into_iter();
    let mut now = sections.next().unwrap_or(Section::Last);
    if now == Section::Last {
        return now;
    }
    let (mut best, mut most, mut here) = (now, 0, 0);
    for b in doc.body() {
        here += 1;
        if now == Section::EndedBy(*b) {
            if here > most {
                (best, most) = (now, here);
            }
            (now, here) = (sections.next().unwrap_or(Section::Last), 0);
        }
    }
    if here >= most { Section::Last } else { best }
}

/// The paragraphs of a header, those in its tables and shapes too.
fn story(doc: &Doc, place: HeaderPlace) -> Vec<BlockId> {
    let mut out = doc.blocks_within(Container::Header(place));
    let mut at = 0;
    while at < out.len() && out.len() < 10_000 {
        if let Some(p) = doc.paragraph(out[at]) {
            let shapes = p.text.objects.iter().filter_map(|o| match o {
                Inline::Shape(s) => Some(s.boxes()),
                _ => None,
            });
            let boxes: Vec<_> = shapes.flatten().collect();
            for b in boxes {
                out.extend(doc.blocks_within(Container::Box(b)));
            }
        }
        at += 1;
    }
    out
}

/// Whether a shape is drawn with nothing but lines and colors.
fn is_drawn(o: &Inline) -> bool {
    match o {
        Inline::Shape(s) => {
            let mut fine = s.fill != ShapeFill::Other;
            s.each_part(&mut |p| fine &= !matches!(p, Inline::Image(_)));
            fine
        }
        _ => false,
    }
}

fn is_word_part(c: char) -> bool {
    c.is_alphanumeric()
        || ('\u{900}'..='\u{97F}').contains(&c) && !matches!(c, '।' | '॥')
        || matches!(c, '\u{200C}' | '\u{200D}' | '@' | '\u{2019}')
}

/// The ranges of a line in a header that are words of its document. The
/// number of the page stays with the words that belong to it, and so do the
/// tabs that put it in its place.
fn words_in(p: &Paragraph) -> Vec<std::ops::Range<usize>> {
    let text = &p.text.text;
    let mut objects = p.text.objects.iter();
    let mut out = Vec::new();
    let mut from = 0;
    for part in text.split_inclusive('\t') {
        let start = from;
        from += part.len();
        let inner = part.trim_end_matches('\t');
        let mut fields = Vec::new();
        for (i, _) in inner.match_indices(OBJECT) {
            match objects.next() {
                Some(o) if o.page_field().is_some() => fields.push(i),
                Some(o) if is_drawn(o) => {}
                _ => out.push(start + i..start + i + OBJECT.len_utf8()),
            }
        }
        if fields.is_empty() {
            let mut run = None;
            for (i, c) in inner.char_indices().chain([(inner.len(), OBJECT)]) {
                match (run, c == OBJECT) {
                    (None, false) => run = Some(i),
                    (Some(a), true) => {
                        out.push(start + a..start + i);
                        run = None;
                    }
                    _ => {}
                }
            }
            continue;
        }
        // Words before and after the numbers go with the signs around them.
        let (first, last) = (fields[0], fields[fields.len() - 1] + OBJECT.len_utf8());
        let words = |a: usize, b: usize| {
            let mut found: Vec<(usize, usize)> = Vec::new();
            for (i, c) in inner[a..b].char_indices() {
                let i = a + i;
                match found.last_mut() {
                    Some(w) if w.1 == i && is_word_part(c) => w.1 = i + c.len_utf8(),
                    _ if is_word_part(c) => found.push((i, i + c.len_utf8())),
                    _ => {}
                }
            }
            found.retain(|w| !is_page_word(&inner[w.0..w.1]));
            found
        };
        if let Some(w) = words(0, first).last() {
            let rest = inner[w.1..first].find(is_word_part).unwrap_or(first - w.1);
            out.push(start..start + w.1 + rest);
        }
        for w in words(first, last) {
            out.push(start + w.0..start + w.1);
        }
        if let Some(w) = words(last, inner.len()).first() {
            let kept = inner[last..w.0].rfind(is_word_part);
            let kept = kept.map_or(last, |i| {
                last + i + inner[last + i..].chars().next().map_or(0, char::len_utf8)
            });
            out.push(start + kept..start + inner.len());
        }
    }
    out.retain(|r| !r.is_empty());
    out.sort_by_key(|r| r.start);
    // An object may be in a run of words too.
    let mut joined: Vec<std::ops::Range<usize>> = Vec::new();
    for r in out {
        match joined.last_mut() {
            Some(l) if r.start <= l.end => l.end = l.end.max(r.end),
            _ => joined.push(r),
        }
    }
    joined
}

/// Takes the words out of a header, and says whether anything can still be
/// seen in it.
fn without_words(doc: &mut Doc, place: HeaderPlace) -> bool {
    let mut seen = false;
    for b in story(doc, place) {
        let Some(p) = doc.paragraph(b) else {
            seen |= doc.table(b).is_some();
            continue;
        };
        for r in words_in(p).into_iter().rev() {
            let at = Pos::new(b, r.start);
            let _ = doc.apply(&DocOp::DeleteText { at, len: r.len() });
        }
        let Some(p) = doc.paragraph(b) else { continue };
        let look = doc.resolve_para(&p.format);
        seen |= !p.text.objects.is_empty() || look.borders.is_some() || look.shading.is_some();
    }
    seen
}

/// A theme that names no font for Devanagari keeps that of the old one.
pub fn with_own_nepali(mut new: Theme, old: &Theme) -> Theme {
    for (new, old) in [(&mut new.major, &old.major), (&mut new.minor, &old.minor)] {
        if new.cs.is_empty() && !new.scripts.contains_key("Deva") {
            new.cs.clone_from(&old.cs);
            let font = old.scripts.get("Deva").cloned();
            new.scripts.extend(font.map(|f| ("Deva".to_owned(), f)));
        }
    }
    new
}

/// Whether a header says something of its own.
fn has_words(doc: &Doc, place: HeaderPlace) -> bool {
    story(doc, place).iter().any(|b| {
        let p = doc.paragraph(*b);
        p.is_some_and(|p| {
            words_in(p).iter().any(|r| {
                let words = &p.text.text[r.clone()];
                words.chars().any(|c| is_word_part(c) || c == OBJECT)
            })
        })
    })
}

/// How a table looks that others shall look like.
struct TableModel {
    /// `tblPr` entries: name and markup.
    table: Vec<(&'static str, Option<String>)>,
    /// The `shd`, `tcBorders`, `tcMar` and `vAlign` of the first row, the
    /// one below it and the next.
    rows: [Vec<(&'static str, String)>; 3],
    /// The letters of the first row, when it has a color of its own.
    head: Option<CharFormat>,
    style: Option<String>,
}

const CELL_LOOK: [&str; 4] = ["tcBorders", "shd", "tcMar", "vAlign"];

fn style_of(t: &Table) -> Option<&str> {
    let root = markup::root(t.origin.as_deref()?)?;
    root.child("tblPr")?.child("tblStyle")?.attr("val")
}

/// A property as it stands in the markup of a cell or table.
fn property(origin: Option<&str>, of: &str, name: &str) -> Option<String> {
    let root = markup::root(origin?)?;
    let all = root.child(of)?;
    let one = all.child(name)?;
    let text = all.inner.get(one.whole)?;
    is_plain_markup(text).then(|| text.to_owned())
}

impl TableModel {
    /// The largest table with the style that most tables have.
    fn of(like: &Doc) -> Option<TableModel> {
        let tables = like.body().iter().filter_map(|b| like.table(*b));
        let tables: Vec<&Table> = tables.filter(|t| t.rows.len() > 1).collect();
        let mut count: BTreeMap<Option<&str>, usize> = BTreeMap::new();
        for t in &tables {
            *count.entry(style_of(t)).or_default() += 1;
        }
        let style = count.into_iter().max_by_key(|c| c.1)?.0;
        let alike = tables.into_iter().filter(|t| style_of(t) == style);
        let t = alike.max_by_key(|t| t.rows.len())?;
        let get = |name: &str| property(t.origin.as_deref(), "tblPr", name);
        let of_row = |r: usize| -> Vec<(&'static str, String)> {
            // The second cell: the first may be a heading of its own.
            let cells = t
                .rows
                .get(r)
                .map(|r| r.cells.as_slice())
                .unwrap_or_default();
            let Some(cell) = cells.get(1).or(cells.first()) else {
                return Vec::new();
            };
            let one = |n: &&'static str| Some((*n, property(cell.origin.as_deref(), "tcPr", n)?));
            CELL_LOOK.iter().filter_map(one).collect()
        };
        let rows = [of_row(0), of_row(1), of_row(2)];
        let head = rows[0].iter().any(|p| p.0 == "shd").then(|| {
            let cells = t.rows[0].cells.iter().flat_map(|c| &c.blocks);
            let mut text = cells.filter_map(|b| like.paragraph(*b));
            text.find(|p| !p.text.is_empty()).map(|p| {
                let f = like.resolve_char(&p.format, &main_run(p));
                CharFormat {
                    bold: f.bold,
                    bold_cs: f.bold_cs,
                    color: f.color,
                    ..CharFormat::default()
                }
            })
        });
        Some(TableModel {
            table: ["tblBorders", "tblCellMar", "tblLook"]
                .map(|n| (n, get(n)))
                .into(),
            rows,
            head: head.flatten(),
            style: style.map(str::to_owned),
        })
    }
}

/// Whether a shading or line is that of the whole row, and not a mark on
/// one cell.
fn is_of_row(t: &Table, row: usize, name: &str) -> bool {
    let get = |c: &ed_model::doc::Cell| property(c.origin.as_deref(), "tcPr", name);
    let mut cells = t.rows[row].cells.iter().map(get);
    let first = cells.next().flatten();
    cells.all(|c| c == first)
}

struct Taker<'d> {
    c: Carrier<'d>,
    notes: Vec<String>,
}

impl Taker<'_> {
    /// The styles worth having: those its text uses, those of the same name
    /// as one here and those it offers, with what they are based on.
    fn wanted(&self, more: impl Iterator<Item = String>) -> BTreeSet<String> {
        let (from, to) = (self.c.from, &*self.c.to);
        let names: HashSet<(StyleKind, String)> = to
            .styles
            .values()
            .map(|s| (s.kind, s.name.to_lowercase()))
            .collect();
        let mut out: BTreeSet<String> = more.collect();
        out.extend(
            from.default_style(StyleKind::Paragraph)
                .map(|s| s.id.clone()),
        );
        for id in from.blocks_in_order() {
            let Some(p) = from.paragraph(id) else {
                continue;
            };
            out.extend(p.format.style.clone());
        }
        let same = |s: &&Style| names.contains(&(s.kind, s.name.to_lowercase()));
        let all = from
            .styles
            .values()
            .filter(|s| s.kind != StyleKind::Numbering);
        let (same, others): (Vec<&Style>, Vec<&Style>) = all.partition(same);
        out.extend(same.iter().map(|s| s.id.clone()));
        let offered = others.iter().filter(|s| s.in_gallery);
        out.extend(offered.take(MOST_STYLES).map(|s| s.id.clone()));
        let chains = out.iter().flat_map(|id| from.style_chain(id));
        let chains: Vec<String> = chains.map(|s| s.id.clone()).collect();
        out.extend(chains);
        out.retain(|id| from.styles.contains_key(id));
        out
    }

    /// Gives the styles here the look of those there, and adds the others.
    fn styles(&mut self, wanted: &BTreeSet<String>) {
        let from = self.c.from;
        let mut taken: HashSet<String> = self.c.to.styles.keys().cloned().collect();
        for id in wanted {
            let theirs = &from.styles[id];
            let same = |s: &&Style| {
                s.kind == theirs.kind
                    && (s.name.eq_ignore_ascii_case(&theirs.name)
                        || s.is_default && theirs.is_default)
            };
            let own = self.c.to.styles.values().find(same).map(|s| s.id.clone());
            let new = own.unwrap_or_else(|| {
                let mut all = std::iter::once(id.clone()).chain((1..).map(|n| format!("{id}{n}")));
                all.find(|n| !taken.contains(n)).unwrap_or_default()
            });
            taken.insert(new.clone());
            self.c.styles.insert(id.clone(), Some(new));
        }
        // Those others are based on first.
        let mut order: Vec<&String> = wanted.iter().collect();
        order.sort_by_key(|id| from.style_chain(id).len());
        let mut again = Vec::new();
        for id in order {
            let Some(style) = self.restyled(&from.styles[id]) else {
                continue;
            };
            let id = style.id.clone();
            if self.c.to.styles.get(&id) == Some(&style) {
                continue;
            }
            let op = DocOp::SetStyle {
                id: id.clone(),
                style: Some(style.clone()),
            };
            if !self.c.add(op) {
                // The two documents base them on each other the other way
                // round: once all are here, it fits.
                let alone = Style {
                    based_on: None,
                    ..style.clone()
                };
                self.c.add(DocOp::SetStyle {
                    id,
                    style: Some(alone),
                });
                again.push(style);
            }
        }
        for style in again {
            let id = style.id.clone();
            self.c.add(DocOp::SetStyle {
                id,
                style: Some(style),
            });
        }
        self.number_styles();
    }

    fn restyled(&mut self, theirs: &Style) -> Option<Style> {
        let id = self.c.styles.get(&theirs.id).cloned().flatten()?;
        let own = self.c.to.styles.get(&id).cloned();
        let table = theirs.kind == StyleKind::Table;
        let origin = match table {
            true => {
                let markup = theirs.origin.clone();
                let markup = markup.filter(|o| self.c.markup && is_plain_markup(o));
                // What makes a table style is only in its markup.
                if theirs.origin.is_some() && markup.is_none() {
                    return None;
                }
                markup
            }
            false => own.as_ref().and_then(|s| s.origin.clone()),
        };
        let mut para = self.c.para_format(&theirs.para);
        para.style = None;
        let mut chars = self.c.chars(&theirs.chars);
        // The language is that of the words, which stay.
        let speaks = own.as_ref().map(|s| &s.chars);
        chars.language = speaks.and_then(|c| c.language.clone());
        chars.language_cs = speaks.and_then(|c| c.language_cs.clone());
        chars.no_proof = speaks.and_then(|c| c.no_proof);
        let based_on = theirs.based_on.as_deref().and_then(|b| self.c.style(b));
        let next = theirs.next.as_ref();
        let next = next.and_then(|n| self.c.styles.get(n).cloned().flatten());
        let first = self.c.to.default_style(theirs.kind).is_none();
        Some(Style {
            name: own.as_ref().map_or(&theirs.name, |s| &s.name).clone(),
            based_on: based_on.filter(|b| *b != id),
            next,
            is_default: own
                .as_ref()
                .map_or(theirs.is_default && first, |s| s.is_default),
            para,
            chars,
            origin,
            id,
            ..theirs.clone()
        })
    }

    /// Numbered headings: the list names the styles, as the styles do it.
    fn number_styles(&mut self) {
        let defs: Vec<(u32, u32)> = self.c.defs.iter().map(|d| (*d.0, *d.1)).collect();
        for (theirs, here) in defs {
            let from = self.c.from.numbering.abstracts.get(&theirs);
            let Some(mut def) = self.c.to.numbering.abstracts.get(&here).cloned() else {
                continue;
            };
            let mut linked = false;
            let levels = from.map(|d| d.levels.as_slice()).unwrap_or_default();
            for (l, theirs) in def.levels.iter_mut().zip(levels) {
                let style = theirs.style.as_ref();
                l.style = style.and_then(|s| self.c.styles.get(s).cloned().flatten());
                linked |= l.style.is_some();
            }
            if linked {
                let def = Some(def);
                self.c.add(DocOp::SetAbstractNum { id: here, def });
            }
        }
    }

    /// The dots of lists here become those of the lists there; numbers keep
    /// their kind, which may be Nepali, and stand where theirs do.
    fn lists(&mut self) {
        type Lists = BTreeMap<u32, usize>;
        fn used(doc: &Doc) -> (Lists, Lists) {
            let (mut dots, mut numbers) = (Lists::new(), Lists::new());
            for id in doc.blocks_in_order() {
                let num = doc.paragraph(id).and_then(|p| p.format.list);
                let num = num.and_then(|n| doc.numbering.nums.get(&n));
                let Some(num) = num else { continue };
                let def = doc.numbering.abstracts.get(&num.abstract_id);
                let Some(first) = def.and_then(|d| d.levels.first()) else {
                    continue;
                };
                let to = match first.format {
                    NumFormat::Bullet => &mut dots,
                    _ => &mut numbers,
                };
                *to.entry(num.abstract_id).or_default() += 1;
            }
            (dots, numbers)
        }
        let from = self.c.from;
        let theirs = used(from);
        let own = used(self.c.to);
        for (own, theirs, dots) in [(own.0, theirs.0, true), (own.1, theirs.1, false)] {
            let most = theirs.iter().max_by_key(|t| t.1).map(|t| *t.0);
            let Some(like) = most.and_then(|m| from.numbering.abstracts.get(&m)) else {
                continue;
            };
            for id in own.into_keys() {
                let Some(mut def) = self.c.to.numbering.abstracts.get(&id).cloned() else {
                    continue;
                };
                // A list of headings has the look of its styles.
                if def.levels.iter().any(|l| l.style.is_some()) {
                    continue;
                }
                for (l, theirs) in def.levels.iter_mut().zip(&like.levels) {
                    let mut look = theirs.chars.clone();
                    look.style = look.style.as_deref().and_then(|s| self.c.style(s));
                    look.origin = None;
                    if dots && theirs.format == NumFormat::Bullet {
                        l.text = theirs.text.clone();
                        l.chars = look;
                    } else if !dots {
                        let font = l.chars.font.clone();
                        let font_cs = l.chars.font_cs.clone();
                        l.chars = CharFormat {
                            font,
                            font_cs,
                            ..look
                        };
                    }
                    (l.align, l.end) = (theirs.align.clone(), theirs.end);
                    l.para.indent_left = theirs.para.indent_left;
                    l.para.indent_first = theirs.para.indent_first;
                    l.para.origin = None;
                }
                let same: Option<&AbstractNum> = self.c.to.numbering.abstracts.get(&id);
                if same != Some(&def) {
                    self.c.add(DocOp::SetAbstractNum { id, def: Some(def) });
                }
            }
        }
    }

    /// Paper, margins, columns, frame and color of the pages.
    fn pages(&mut self) {
        let from = self.c.from;
        let Some(theirs) = from.section_page(main_section(from)).copied() else {
            return;
        };
        let to = &*self.c.to;
        let main = to.section_page(main_section(to)).map(|p| p.landscape);
        let ops = to.set_all_pages(|own| {
            let mut new = PageSetup {
                start: own.start,
                first_number: own.first_number,
                number_format: own.number_format,
                line_numbers: own.line_numbers,
                first_page: own.first_page,
                even_and_odd: own.even_and_odd,
                background: from.page.background,
                ..theirs
            };
            // Beside pages that stand, one that lies has a reason.
            if Some(own.landscape) != main && own.landscape != new.landscape {
                (new.width, new.height) = (new.height, new.width);
                new.landscape = own.landscape;
            }
            if own.columns.count > 1 {
                new.columns = own.columns;
            }
            match new.is_valid() {
                true => new,
                false => *own,
            }
        });
        for op in ops {
            self.c.add(op);
        }
    }

    /// Headers and footers of `like`, whose words are taken out already;
    /// `seen` are those that still show something.
    fn headers(&mut self, seen: &[HeaderPlace]) {
        let from = self.c.from;
        let Some(first) = self.c.to.sections().first().copied() else {
            return;
        };
        let mut kept = false;
        let mut new_first = None;
        for place in seen {
            let here = HeaderPlace {
                section: first,
                ..*place
            };
            if has_words(self.c.to, here) {
                kept = true;
                continue;
            }
            let ids = from.children(Container::Header(*place));
            let ids = ids.unwrap_or_default().to_vec();
            let mut blocks = Fragment::default();
            blocks.top = self
                .c
                .blocks(&ids, &|id| from.block(id), &mut blocks.blocks);
            if blocks.top.is_empty() {
                continue;
            }
            for op in self.c.to.set_header(here, blocks) {
                self.c.add(op);
            }
            if place.pages == HeaderPages::First {
                new_first = Some(true);
            }
            if place.pages == HeaderPages::Even && !self.c.to.page.even_and_odd {
                let page = PageSetup {
                    even_and_odd: true,
                    ..self.c.to.page
                };
                self.c.add(DocOp::SetPage(page));
            }
        }
        if let (Some(on), Some(own)) = (new_first, self.c.to.section_page(first).copied())
            && own.first_page != on
        {
            let page = PageSetup {
                first_page: on,
                ..own
            };
            if let Some(op) = self.c.to.set_section_page(first, page) {
                self.c.add(op);
            }
        }
        if kept {
            self.notes.push(
                "A header or footer that has words of this document kept them, with the new letters."
                    .into(),
            );
        }
    }

    /// Paragraphs get the styles meant for them, and lose what they said
    /// against their style only because everything did.
    fn paragraphs(&mut self, meant: &HashMap<BlockId, String>, before: &Before) {
        let normal = default_id(self.c.to);
        for id in self.c.to.blocks_in_order() {
            let Some(p) = self.c.to.paragraph(id) else {
                continue;
            };
            let style = meant.get(&id);
            let in_table = !matches!(self.c.to.parent(id), Some(Container::Body));
            let is_plain = style_id(self.c.to, &p.format, &normal) == normal;
            let mut format = p.format.clone();
            if let Some(style) = style {
                format.style = Some(style.clone());
                format = ParaFormat {
                    align: None,
                    space_before: None,
                    space_after: None,
                    line_spacing: None,
                    indent_left: None,
                    indent_right: None,
                    indent_first: None,
                    borders: None,
                    shading: None,
                    outline: None,
                    ..format
                };
            } else {
                if let Some(text) = before.text.as_ref().filter(|_| is_plain && !in_table) {
                    format.style = Some(text.clone());
                }
                let usual = &before.para;
                fn drop_usual<T: PartialEq>(own: &mut Option<T>, usual: &Option<T>) {
                    if own.is_some() && own == usual {
                        *own = None;
                    }
                }
                drop_usual(&mut format.align, &usual.align);
                drop_usual(&mut format.space_before, &usual.space_before);
                drop_usual(&mut format.space_after, &usual.space_after);
                drop_usual(&mut format.line_spacing, &usual.line_spacing);
            }
            let mut at = 0;
            let all_bold = p.text.spans.iter().all(|s| {
                let text = &p.text.text[at..at + s.len];
                at += s.len;
                s.format.bold == Some(true) || text.trim().is_empty()
            });
            let mut spans: Vec<Span> = p.text.spans.clone();
            for s in &mut spans {
                let f = &mut s.format;
                let old = before.old_font(&p.format, f);
                if style.is_some() {
                    (f.font, f.font_east_asia, f.font_cs) = (None, None, None);
                    (f.size, f.size_cs, f.color) = (None, None, None);
                    if all_bold {
                        (f.bold, f.bold_cs) = (None, None);
                    }
                } else {
                    let usual = &before.chars;
                    if f.font == usual.font {
                        (f.font, f.font_east_asia) = (None, None);
                    }
                    if f.font_cs == usual.font_cs {
                        f.font_cs = None;
                    }
                    if f.size == usual.size {
                        f.size = None;
                    }
                    if f.size_cs == usual.size_cs {
                        f.size_cs = None;
                    }
                    if f.color == usual.color {
                        f.color = None;
                    }
                }
                if let Some(old) = old {
                    f.font = Some(FontRef::Name(old));
                }
            }
            let (new_format, new_spans) = (format != p.format, spans != p.text.spans);
            if new_format {
                self.c.add(DocOp::SetParaFormat { block: id, format });
            }
            if new_spans {
                let at = Pos::new(id, 0);
                self.c.add(DocOp::SetSpans { at, spans });
            }
        }
    }

    fn tables(&mut self, model: Option<&TableModel>, old_width: i32) {
        let width = self.c.to.page.text_width();
        let p = prefix(self.c.to);
        for id in self.c.to.body().to_vec() {
            let Some(old) = self.c.to.table(id).cloned() else {
                continue;
            };
            let mut new = old.clone();
            if let Some(m) = model {
                self.dress(&mut new, m, &p);
            }
            // One that filled the old page fills the new one.
            let whole: i32 = new.grid.iter().sum();
            if whole > width || (whole - old_width).abs() < old_width / 20 {
                scale(&mut new, width, &p);
            }
            if new == old {
                continue;
            }
            if let Some(m) = model {
                self.head_letters(&new, m);
            }
            for op in swap(self.c.to, id, new) {
                self.c.add(op);
            }
        }
    }

    fn dress(&mut self, t: &mut Table, m: &TableModel, p: &str) {
        let style = m.style.as_deref().and_then(|s| self.c.style(s));
        let style = style.map(|s| format!("<{p}tblStyle {p}val=\"{s}\"/>"));
        let entries = std::iter::once(("tblStyle", style)).chain(m.table.iter().cloned());
        for (name, new) in entries {
            if name != "tblStyle" && !self.c.markup {
                continue;
            }
            let origin = with_property(
                t.origin.as_deref(),
                p,
                ("tbl", "tblPr"),
                &TABLE_ORDER,
                name,
                new.as_deref(),
            );
            t.origin = Some(origin.into());
        }
        if !self.c.markup {
            return;
        }
        for r in 0..t.rows.len() {
            let role = match r {
                0 => 0,
                r if m.rows[2].is_empty() || t.rows.len() < 3 => 1.min(r),
                r => 2 - r % 2,
            };
            for name in CELL_LOOK {
                let new = m.rows[role].iter().find(|x| x.0 == name);
                if new.is_none() && !is_of_row(t, r, name) {
                    continue;
                }
                for cell in &mut t.rows[r].cells {
                    if new.is_none() && cell.origin.is_none() {
                        continue;
                    }
                    let of = ("tc", "tcPr");
                    let origin = cell.origin.as_deref();
                    let new = new.map(|n| n.1.as_str());
                    cell.origin = Some(with_property(origin, p, of, &CELL_ORDER, name, new).into());
                }
            }
        }
    }

    /// Light letters on a dark first row, where the letters say so and not
    /// the style.
    fn head_letters(&mut self, t: &Table, m: &TableModel) {
        let Some(look) = &m.head else { return };
        let blocks = t.rows.first().into_iter().flat_map(|r| &r.cells);
        for b in blocks.flat_map(|c| c.blocks.clone()) {
            let Some(p) = self.c.to.paragraph(b) else {
                continue;
            };
            let mut spans = p.text.spans.clone();
            for s in &mut spans {
                let f = &mut s.format;
                f.color = look.color.clone();
                (f.bold, f.bold_cs) = (look.bold, look.bold_cs);
            }
            if spans != p.text.spans {
                let at = Pos::new(b, 0);
                self.c.add(DocOp::SetSpans { at, spans });
            }
        }
    }
}

/// How the text looked before anything was changed.
struct Before {
    doc: Doc,
    chars: CharFormat,
    para: ParaFormat,
    /// The style here for plain text, when the other document has another
    /// one for it than the usual.
    text: Option<String>,
}

impl Before {
    /// The font of before Unicode a run was in, which it has to keep.
    fn old_font(&self, para: &ParaFormat, run: &CharFormat) -> Option<String> {
        let direct = match &run.font {
            Some(FontRef::Name(n)) => Some(n.clone()),
            Some(FontRef::Theme(_)) => return None,
            None => None,
        };
        let font = direct.unwrap_or_else(|| {
            let f = self.doc.resolve_char(para, run);
            self.doc.effective_char(&f).font
        });
        (is_old_nepali(&font) || is_sign_font(&font)).then_some(font)
    }
}

/// Makes a table `width` twips wide.
fn scale(t: &mut Table, width: i32, p: &str) {
    let whole: i32 = t.grid.iter().sum();
    if whole <= 0 || whole == width || t.grid.is_empty() {
        return;
    }
    let to = |w: i32| ((i64::from(w) * i64::from(width) / i64::from(whole)) as i32).max(1);
    t.grid.iter_mut().for_each(|w| *w = to(*w));
    for c in t.rows.iter_mut().flat_map(|r| &mut r.cells) {
        c.width = c.width.map(to);
    }
    let get = property(t.origin.as_deref(), "tblPr", "tblW");
    let fixed = get.as_deref().and_then(markup::root);
    if fixed.is_some_and(|w| w.attr("type") == Some("dxa")) {
        let new = format!("<{p}tblW {p}w=\"{width}\" {p}type=\"dxa\"/>");
        let of = ("tbl", "tblPr");
        let origin = t.origin.as_deref();
        t.origin = Some(with_property(origin, p, of, &TABLE_ORDER, "tblW", Some(&new)).into());
    }
}

/// Puts `new` in the place of a table with the same cells.
fn swap(doc: &Doc, id: BlockId, new: Table) -> Vec<DocOp> {
    fn collect(doc: &Doc, t: &Table, out: &mut Vec<(BlockId, Block)>) {
        let cells = t.rows.iter().flat_map(|r| &r.cells);
        for b in cells.flat_map(|c| &c.blocks) {
            let Some(block) = doc.block(*b) else { continue };
            if let Block::Table(t) = block {
                collect(doc, t, out);
            }
            out.push((*b, block.clone()));
        }
    }
    let Some(index) = doc.index_of(id) else {
        return Vec::new();
    };
    let after = index.checked_sub(1).map(|i| doc.body()[i]);
    let mut blocks = Vec::new();
    collect(doc, &new, &mut blocks);
    blocks.push((id, Block::Table(new)));
    vec![
        DocOp::DeleteBlocks {
            first: id,
            count: 1,
        },
        DocOp::InsertBlocks {
            parent: Container::Body,
            after,
            blocks: Fragment {
                top: vec![id],
                blocks,
            },
        },
    ]
}

/// The style most plain text of a document has, if not the usual one.
fn text_style(like: &Doc) -> Option<String> {
    let normal = default_id(like);
    let mut count: BTreeMap<&str, usize> = BTreeMap::new();
    for (_, p) in lines(like) {
        let is_list = p.format.list.is_some_and(|l| l != 0);
        if !is_list && like.outline_level(&p.format).is_none() {
            let id = style_id(like, &p.format, &normal);
            *count.entry(id).or_default() += p.text.len();
        }
    }
    let most = count.into_iter().max_by_key(|c| c.1)?.0;
    let named = like.styles.get(most)?;
    let special = ["title", "subtitle"].contains(&named.name.to_lowercase().as_str());
    (most != normal && !special && named.para.list.is_none()).then(|| most.to_owned())
}

/// What makes `own` look like `like`, which [`ready_to_copy`] made. `meant`
/// says which paragraphs here get which style there, by its name; headings
/// that are only drawn as such are found when nothing is said.
pub fn take_look(own: &Doc, like: &Doc, meant: &[(BlockId, String)]) -> Looked {
    let mut like = like.clone();
    let main = main_section(&like);
    let page = like.section_page(main).copied().unwrap_or(like.page);
    let mut seen = Vec::new();
    for kind in [HeaderKind::Header, HeaderKind::Footer] {
        for pages in [HeaderPages::Default, HeaderPages::First, HeaderPages::Even] {
            let used = match pages {
                HeaderPages::Default => true,
                HeaderPages::First => page.first_page,
                HeaderPages::Even => like.page.even_and_odd,
            };
            let place = like.header_for(main, kind, pages).filter(|_| used);
            seen.extend(place.filter(|p| without_words(&mut like, *p)));
        }
    }
    let like = &like;
    let model = TableModel::of(like);
    let text = text_style(like);

    let mut to = own.clone();
    let old_width = own.page.text_width();
    let mut t = Taker {
        c: Carrier::new(like, &mut to, (false, false)),
        notes: Vec::new(),
    };
    let theme = with_own_nepali(like.theme.clone(), &own.theme);
    if theme != own.theme {
        t.c.add(DocOp::SetTheme(Box::new(theme)));
    }

    // Which paragraphs get which style there, by its id.
    let mut styles: HashMap<BlockId, String> = HashMap::new();
    let mut unknown = BTreeSet::new();
    let named = |name: &str| {
        let name = name.trim();
        let all = || {
            like.styles
                .values()
                .filter(|s| s.kind == StyleKind::Paragraph)
        };
        let by_name = all().find(|s| s.name.eq_ignore_ascii_case(name));
        let found = by_name.or_else(|| all().find(|s| s.id.eq_ignore_ascii_case(name)));
        found.map(|s| s.id.clone())
    };
    for (block, name) in meant {
        match named(name) {
            _ if own.paragraph(*block).is_none() => {
                unknown.insert(format!("block {}", block.0));
            }
            Some(id) => {
                styles.insert(*block, id);
            }
            None => {
                unknown.insert(format!("the style \u{201c}{}\u{201d}", name.trim()));
            }
        }
    }
    if meant.is_empty() {
        for (block, level) in drawn_headings(own) {
            let levels = LEVELS[..=level].iter().rev();
            let mut fitting = levels.filter_map(|n| named(n));
            if let Some(id) = fitting.next() {
                styles.insert(block, id);
            }
        }
    }
    if !unknown.is_empty() {
        let all: Vec<String> = unknown.into_iter().take(10).collect();
        t.notes.push(format!("Not found: {}.", all.join(", ")));
    }

    let more = styles.values().cloned().chain(text.clone());
    let more = more.chain(model.as_ref().and_then(|m| m.style.clone()));
    let wanted = t.wanted(more.collect::<Vec<_>>().into_iter());
    t.styles(&wanted);
    let mut defaults = like.defaults.clone();
    (defaults.para.origin, defaults.chars.origin) = (None, None);
    defaults.chars.language = own.defaults.chars.language.clone();
    defaults.chars.language_cs = own.defaults.chars.language_cs.clone();
    let mut before = own.defaults.clone();
    (before.para.origin, before.chars.origin) = (None, None);
    if defaults != before {
        t.c.add(DocOp::SetDefaults(defaults));
    }
    t.lists();
    t.pages();
    t.headers(&seen);

    let normal = default_id(own);
    let plain = lines(own).map(|l| l.1);
    let plain = plain.filter(|p| style_id(own, &p.format, &normal) == normal);
    let (chars, para) = usual(plain);
    let here = |id: &String| t.c.styles.get(id).cloned().flatten();
    let meant: HashMap<BlockId, String> = styles
        .iter()
        .filter_map(|(b, id)| Some((*b, here(id)?)))
        .collect();
    let before = Before {
        chars,
        para,
        text: text.as_ref().and_then(here),
        doc: own.clone(),
    };
    t.paragraphs(&meant, &before);
    t.tables(model.as_ref(), old_width);
    Looked {
        ops: t.c.ops,
        notes: t.notes,
    }
}
