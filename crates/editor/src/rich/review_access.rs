//! What makes a document hard to read for people who listen to it, or who
//! do not see it well, and the changes that mend it.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use ed_model::doc::{
    Block, BlockId, CharProp, Color, Container, Doc, Inline, OBJECT, Paragraph, Pos, ShapeFill,
    StyleKind, Table, Twips,
};
use ed_model::doc_ops::DocOp;
use ed_text::Shaper;

use super::edit::Plan;
use super::look::{TableLook, columns};
use super::markup;
use super::table_design::prefix;
use super::tools::link_address;
use super::{Core, DocEditor, Selection};

const EXCERPT: usize = 80;
/// Letters stand out enough from what is behind them from here on, and
/// large ones from the second number on (WCAG 2.1, 1.4.3).
const CONTRAST: [f32; 2] = [4.5, 3.0];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AccessKind {
    /// A picture or shape without a description.
    NoDescription,
    /// A table that does not say which row has the headings.
    NoHeaderRow,
    /// Text too much like what is behind it.
    HardToRead,
    /// A heading more than one level below the one before.
    SkippedLevel,
    /// A paragraph that only looks like a heading.
    LooksLikeHeading,
    /// A link that does not say where it goes.
    LinkText,
    /// A table with merged cells.
    MergedCells,
    /// A picture or shape beside the text, not in it.
    Floating,
}

impl AccessKind {
    pub const ALL: [AccessKind; 8] = [
        AccessKind::NoDescription,
        AccessKind::NoHeaderRow,
        AccessKind::HardToRead,
        AccessKind::SkippedLevel,
        AccessKind::LooksLikeHeading,
        AccessKind::LinkText,
        AccessKind::MergedCells,
        AccessKind::Floating,
    ];

    pub fn title(self) -> &'static str {
        match self {
            AccessKind::NoDescription => "Pictures without a description",
            AccessKind::NoHeaderRow => "Tables without a header row",
            AccessKind::HardToRead => "Text that is hard to see",
            AccessKind::SkippedLevel => "Headings that skip a level",
            AccessKind::LooksLikeHeading => "Bold lines that are no headings",
            AccessKind::LinkText => "Links that do not say where they go",
            AccessKind::MergedCells => "Tables with merged cells",
            AccessKind::Floating => "Pictures beside the text",
        }
    }

    pub fn why(self) -> &'static str {
        match self {
            AccessKind::NoDescription => {
                "People who cannot see a picture hear its description instead."
            }
            AccessKind::NoHeaderRow => {
                "With a header row, people hear which column a value belongs to. \
                 The row also shows again on every page."
            }
            AccessKind::HardToRead => "The colour of the text is too close to the one behind it.",
            AccessKind::SkippedLevel => {
                "People go from heading to heading and miss a level that is not there."
            }
            AccessKind::LooksLikeHeading => {
                "As real headings these lines are in the navigation and the table of contents."
            }
            AccessKind::LinkText => "A list of links is read aloud without the text around them.",
            AccessKind::MergedCells => "Cells may be read in the wrong order.",
            AccessKind::Floating => "Pictures that stand in the text are read at the right place.",
        }
    }

    /// The label of the button that mends it.
    pub fn fix(self) -> &'static str {
        match self {
            AccessKind::NoDescription => "Add description",
            AccessKind::NoHeaderRow => "Use the first row",
            AccessKind::HardToRead => "Use a clearer colour",
            AccessKind::SkippedLevel => "Close the gap",
            AccessKind::LooksLikeHeading => "Make it a heading",
            AccessKind::LinkText => "Change the text",
            AccessKind::MergedCells => "Split the cells",
            AccessKind::Floating => "Put it in the text",
        }
    }

    /// What the user has to write for it, if anything.
    pub fn asks(self) -> Option<&'static str> {
        match self {
            AccessKind::NoDescription => Some("What does it show?"),
            AccessKind::LinkText => Some("Where does it go?"),
            _ => None,
        }
    }

    /// Worth a thought, but not always wrong.
    pub fn is_hint(self) -> bool {
        matches!(self, AccessKind::MergedCells | AccessKind::Floating)
    }
}

/// One thing to mend.
#[derive(Clone, Debug, PartialEq)]
pub struct AccessFinding {
    pub kind: AccessKind,
    /// The text it is about, or what it is.
    pub text: String,
    /// In a table: the start of its first cell.
    pub start: Pos,
    pub end: Pos,
}

/// The first words of a text, or `other` where there are none.
fn excerpt(text: &str, other: &str) -> String {
    let words = text.split(|c: char| c.is_whitespace() || c == OBJECT);
    let mut out = String::new();
    for w in words.filter(|w| !w.is_empty()) {
        if out.len() + w.len() > EXCERPT {
            if out.is_empty() {
                out.extend(w.chars().take(EXCERPT / 4));
            }
            out.push('…');
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(w);
    }
    if out.is_empty() {
        out.push_str(other);
    }
    out
}

fn channels(rgb: u32) -> [f32; 3] {
    [16, 8, 0].map(|s| (rgb >> s & 255) as f32 / 255.0)
}

/// Relative luminance as WCAG defines it.
fn luminance(rgb: u32) -> f32 {
    let [r, g, b] = channels(rgb).map(|c| match c <= 0.04045 {
        true => c / 12.92,
        false => ((c + 0.055) / 1.055).powf(2.4),
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// How much two colours differ, from 1 to 21.
fn contrast(a: u32, b: u32) -> f32 {
    let (a, b) = (luminance(a) + 0.05, luminance(b) + 0.05);
    a.max(b) / a.min(b)
}

/// The colour nearest to `color` that can be read on `back`: the same one,
/// darker or lighter.
fn clearer(color: u32, back: u32, need: f32) -> u32 {
    let from = channels(color);
    let toward = |to: f32, step: u32| {
        let part = step as f32 / 32.0;
        from.iter().fold(0, |rgb, c| {
            let c = c + (to - c) * part;
            rgb << 8 | (c * 255.0).round() as u32
        })
    };
    // Black or white is far enough from any colour.
    let mut steps = (1..=32).flat_map(|s| [toward(0.0, s), toward(1.0, s)]);
    let best = steps.find(|c| contrast(*c, back) >= need);
    best.unwrap_or(0)
}

/// Whether the text of a link says nothing about where it leads.
fn says_nothing(text: &str) -> bool {
    const EMPTY: [&str; 18] = [
        "click here",
        "click",
        "here",
        "this",
        "link",
        "this link",
        "this page",
        "more",
        "read more",
        "learn more",
        "see more",
        "details",
        "यहाँ",
        "यहाँ क्लिक गर्नुहोस्",
        "लिंक",
        "थप",
        "यहाँ क्लिक करें",
        "यहां क्लिक करें",
    ];
    let text = text.trim().trim_end_matches(['.', '।', '…', ':']);
    let text = text.to_lowercase();
    let address =
        !text.contains(char::is_whitespace) && (text.contains("://") || text.starts_with("www."));
    address || EMPTY.contains(&text.as_str())
}

/// Levels of headings with the gap before the one at `at` closed: it and
/// the ones below it move up together.
fn close_gap(levels: &mut [u8], at: usize) {
    let before = match at.checked_sub(1) {
        Some(b) => levels[b],
        None => return,
    };
    let mut top = levels[at];
    for l in &mut levels[at..] {
        top = top.min(*l);
        let gap = top.saturating_sub(before + 1);
        if gap == 0 {
            break;
        }
        *l -= gap;
    }
}

/// What the whole search needs only once.
struct Search<'a> {
    doc: &'a Doc,
    looks: HashMap<BlockId, TableLook>,
    /// What is behind the text of a box, where that is known.
    boxes: HashMap<Container, Option<u32>>,
    out: Vec<AccessFinding>,
}

impl<'a> Search<'a> {
    /// The colour behind a paragraph and the one its table gives its text.
    /// `None` when something else than a colour is behind it.
    fn around(&mut self, block: BlockId, story: Container) -> Option<(u32, Option<u32>)> {
        let mut own = None;
        let mut at = block;
        while let Some(Container::Cell(c)) = self.doc.parent(at) {
            let id = self.doc.cell_table(c)?;
            let t = self.doc.table(id)?;
            let look = self
                .looks
                .entry(id)
                .or_insert_with(|| TableLook::of(self.doc, t));
            let (r, k) = t.locate(c)?;
            let cell = look.cells.get(r)?.get(k)?;
            let color = look
                .under
                .get(cell.under)
                .and_then(|u| u.chars.color.clone());
            own = own.or(color.filter(|c| *c != Color::Auto));
            if let Some(fill) = cell.fill {
                return Some((fill, own.map(|c| self.doc.color_rgb(&c))));
            }
            at = id;
        }
        let back = match story {
            Container::Box(_) => self.boxes.get(&story).copied().flatten()?,
            _ => 0xFF_FFFF,
        };
        Some((back, own.map(|c| self.doc.color_rgb(&c))))
    }

    fn paragraph(&mut self, block: BlockId, p: &Paragraph, story: Container) {
        for (at, o) in p.text.objects_at() {
            // A decorative one is passed over by those who hear the text.
            let (description, what, floating) = match o {
                Inline::Image(i) if i.decorative => continue,
                Inline::Shape(s) if s.decorative && s.text.is_none() => continue,
                Inline::Image(i) => (&i.description, "Picture", i.placement.is_some()),
                // Text in a shape is read, and a line says nothing.
                Inline::Shape(s) if s.text.is_none() && !s.form.contains("line") => {
                    (&s.description, "Shape", s.placement.is_some())
                }
                Inline::Shape(s) => (
                    &s.form,
                    "Text box",
                    s.text.is_some() && s.placement.is_some(),
                ),
                _ => continue,
            };
            let start = Pos::new(block, at);
            let end = Pos::new(block, at + OBJECT.len_utf8());
            let mut add = |kind, text| {
                self.out.push(AccessFinding {
                    kind,
                    text,
                    start,
                    end,
                })
            };
            let near = || excerpt(&p.text.text, "alone on its line");
            if description.trim().is_empty() {
                add(AccessKind::NoDescription, format!("{what}: {}", near()));
            }
            if floating {
                let name = match what {
                    "Text box" => near(),
                    _ => excerpt(description, &near()),
                };
                add(AccessKind::Floating, format!("{what}: {name}"));
            }
        }
        self.colors(block, p, story);
        self.links(block, p);
    }

    fn colors(&mut self, block: BlockId, p: &Paragraph, story: Container) {
        let mut around = None;
        let mut last: Option<usize> = None;
        let mut at = 0;
        for span in &p.text.spans {
            let range = at..at + span.len;
            at = range.end;
            let text = &p.text.text[range.clone()];
            if span.format.deleted.is_some()
                || text.chars().all(|c| c.is_whitespace() || c == OBJECT)
            {
                continue;
            }
            let format = self.doc.resolve_char(&p.format, &span.format);
            let look = self.doc.effective_char(&format);
            if look.color.is_none() && look.highlight.is_none() && story == Container::Body {
                // By far the most: black, unless a table says otherwise.
                if !matches!(self.doc.parent(block), Some(Container::Cell(_))) {
                    continue;
                }
            }
            let around = match around {
                Some(a) => a,
                None => *around.insert(self.around(block, story)),
            };
            let Some((back, under)) = around else {
                return;
            };
            let back = look.highlight.unwrap_or(back);
            // Text without a colour of its own is black or white, as needed.
            let Some(color) = look.color.or(under) else {
                continue;
            };
            let large = look.size >= 36 || (look.size >= 28 && look.bold);
            // Colours are whole numbers, so a hair below counts as reached.
            if contrast(color, back) + 0.01 >= CONTRAST[large as usize] {
                continue;
            }
            // Text side by side is one finding.
            if let Some(f) = last.and_then(|i| self.out.get_mut(i))
                && f.end == Pos::new(block, range.start)
            {
                f.end.offset = range.end;
                f.text = excerpt(&p.text.text[f.start.offset..range.end], "");
                continue;
            }
            last = Some(self.out.len());
            self.out.push(AccessFinding {
                kind: AccessKind::HardToRead,
                text: excerpt(text, ""),
                start: Pos::new(block, range.start),
                end: Pos::new(block, range.end),
            });
        }
    }

    fn links(&mut self, block: BlockId, p: &Paragraph) {
        let mut at = 0;
        let mut spans = p.text.spans.iter().peekable();
        while let Some(span) = spans.next() {
            let start = at;
            at += span.len;
            let Some(link) = &span.format.link else {
                continue;
            };
            while let Some(more) = spans.next_if(|s| s.format.link.as_ref() == Some(link)) {
                at += more.len;
            }
            // Others cannot be given another text, see `set_link`.
            let known = link.url.as_deref().and_then(link_address);
            let text = &p.text.text[start..at];
            if known.is_some_and(|k| !k.starts_with('#')) && says_nothing(text) {
                self.out.push(AccessFinding {
                    kind: AccessKind::LinkText,
                    text: excerpt(text, ""),
                    start: Pos::new(block, start),
                    end: Pos::new(block, at),
                });
            }
        }
    }

    fn table(&mut self, t: &Table) {
        let first = t.rows.iter().flat_map(|r| &r.cells).flat_map(|c| &c.blocks);
        let mut inside = first.filter_map(|b| Some((*b, self.doc.paragraph(*b)?)));
        let Some((block, _)) = inside.clone().next() else {
            return;
        };
        let text = inside.find_map(|(_, p)| {
            let text = excerpt(&p.text.text, "");
            (!text.is_empty()).then_some(text)
        });
        let text = text.unwrap_or_else(|| "Empty table".into());
        let mut add = |kind| {
            self.out.push(AccessFinding {
                kind,
                text: text.clone(),
                start: Pos::new(block, 0),
                end: Pos::new(block, 0),
            })
        };
        let first = t.rows.first().and_then(|r| r.origin.as_deref());
        let first = first.and_then(markup::root);
        let header = first
            .and_then(|r| Some(r.child("trPr")?.on("tblHeader")))
            .unwrap_or(false);
        // A table of one row or column has no headings: it is there for looks.
        let grid = t.rows.len() > 1 && t.rows.iter().any(|r| r.cells.len() > 1);
        if grid && !header {
            add(AccessKind::NoHeaderRow);
        }
        if !t.is_simple() && merged(t) {
            add(AccessKind::MergedCells);
        }
    }

    /// Bold or large lines alone above some text, with their size.
    fn like_headings(&self) -> Vec<(BlockId, u32)> {
        let doc = self.doc;
        let normal =
            doc.effective_char(&doc.resolve_char(&Default::default(), &Default::default()));
        let look = |b: BlockId| -> Option<u32> {
            let p = doc.paragraph(b)?;
            let text = p.text.text.trim();
            if text.is_empty()
                || text.len() > 300
                || text.chars().count() > 90
                || text.contains(OBJECT)
                || text.ends_with(['.', ',', ';', ':', '!', '?', '।', '…', '-', '–'])
                || !text.chars().any(char::is_alphabetic)
            {
                return None;
            }
            let style = p.format.style.as_deref().and_then(|s| doc.styles.get(s));
            let plain = style.is_none_or(|s| {
                let name = s.name.to_lowercase();
                !["title", "subtitle", "caption"].contains(&name.as_str())
                    && !name.starts_with("toc")
            });
            let f = doc.resolve_para(&p.format);
            if !plain || f.list.is_some_and(|l| l != 0) || doc.outline_level(&p.format).is_some() {
                return None;
            }
            let mut size = None;
            let mut at = 0;
            for s in &p.text.spans {
                let part = &p.text.text[at..at + s.len];
                at += s.len;
                if part.trim().is_empty() {
                    continue;
                }
                let e = doc.effective_char(&doc.resolve_char(&p.format, &s.format));
                // Devanagari has a size and a weight of its own.
                let own = part.chars().any(|c| ('\u{900}'..='\u{97F}').contains(&c));
                let (bold, now, usual) = match own {
                    true => (e.bold_cs || e.bold, e.size_cs, normal.size_cs),
                    false => (e.bold, e.size, normal.size),
                };
                if !(bold && now >= usual || now * 5 >= usual * 6) || e.link.is_some() {
                    return None;
                }
                size = size.max(Some(now));
            }
            size
        };
        let body = doc.body();
        let mut out = Vec::new();
        let mut next = None;
        for b in body.iter().rev() {
            let now = look(*b);
            let filled = |b: &BlockId| {
                doc.paragraph(*b)
                    .is_none_or(|p| !p.text.text.trim().is_empty())
            };
            // Several in a row are an address or a cover, no headings.
            if let (Some(size), Some(None)) = (now, next) {
                out.push((*b, size));
            }
            if filled(b) {
                next = Some(now);
            }
        }
        out.reverse();
        out
    }
}

fn merged(t: &Table) -> bool {
    let mut cells = t.rows.iter().flat_map(|r| &r.cells);
    cells.any(|c| c.span > 1 || c.v_merge.is_some())
}

impl<S: Shaper> Core<S> {
    fn access(&self) -> Vec<AccessFinding> {
        let doc = &self.doc;
        let mut s = Search {
            doc,
            looks: HashMap::new(),
            boxes: HashMap::new(),
            out: Vec::new(),
        };
        // Headers and footers are not read aloud on every page.
        let mut stories = doc.stories();
        stories.retain(|s| !matches!(s, Container::Comment(_) | Container::Header(_)));
        let mut order = HashMap::new();
        for story in stories {
            for id in doc.blocks_within(story) {
                order.insert(id, order.len());
                match doc.block(id) {
                    Some(Block::Paragraph(p)) => {
                        for (_, o) in p.text.objects_at() {
                            if let Inline::Shape(shape) = o
                                && let Some(text) = shape.text
                            {
                                let back = match &shape.fill {
                                    ShapeFill::Solid(c) => Some(doc.color_rgb(c)),
                                    // The page, or whatever it lies on.
                                    ShapeFill::None | ShapeFill::Gradient(_) | ShapeFill::Other => {
                                        None
                                    }
                                };
                                s.boxes.insert(Container::Box(text), back);
                            }
                        }
                        s.paragraph(id, p, story);
                    }
                    Some(Block::Table(t)) => s.table(t),
                    _ => {}
                }
            }
        }
        let headings = doc.headings();
        let mut before = None;
        for h in headings.iter().filter(|h| !h.text.is_empty()) {
            if before.is_some_and(|b| h.level > b + 1) {
                let len = self.para_text(h.block).len();
                s.out.push(AccessFinding {
                    kind: AccessKind::SkippedLevel,
                    text: excerpt(&h.text, ""),
                    start: Pos::new(h.block, 0),
                    end: Pos::new(h.block, len),
                });
            }
            before = Some(h.level);
        }
        for (block, _) in s.like_headings() {
            let text = self.para_text(block);
            s.out.push(AccessFinding {
                kind: AccessKind::LooksLikeHeading,
                text: excerpt(text, ""),
                start: Pos::new(block, 0),
                end: Pos::new(block, text.len()),
            });
        }
        let mut out = s.out;
        out.sort_by_key(|f| (f.kind, order.get(&f.start.block).copied(), f.start.offset));
        out
    }

    /// Makes paragraphs headings of these levels, with the styles for it.
    fn heading_ops(&self, all: &[(BlockId, u8)]) -> Vec<DocOp> {
        let levels: BTreeSet<u8> = all.iter().map(|a| a.1).collect();
        let mut ops = Vec::new();
        for level in levels {
            let name = format!("heading {level}");
            let own = self.doc.style_named(&name);
            let id = match own.filter(|s| s.kind == StyleKind::Paragraph) {
                Some(s) => s.id.clone(),
                None => {
                    let Some(style) = self.doc.builtin_style(&name) else {
                        continue;
                    };
                    let id = style.id.clone();
                    ops.push(DocOp::SetStyle {
                        id: id.clone(),
                        style: Some(style),
                    });
                    id
                }
            };
            let blocks = all.iter().filter(|a| a.1 == level).map(|a| a.0);
            let restyled = self.restyle_these(blocks.collect(), &id);
            ops.extend(self.track_formats(restyled));
        }
        ops
    }

    /// The table that a finding about one is in.
    fn found_table(&self, f: &AccessFinding) -> Option<BlockId> {
        match self.doc.parent(f.start.block)? {
            Container::Cell(c) => self.doc.cell_table(c),
            _ => None,
        }
    }

    fn header_row_ops(&self, id: BlockId) -> Option<Vec<DocOp>> {
        let mut t = self.doc.table(id)?.clone();
        let p = prefix(&self.doc);
        let row = t.rows.first_mut()?;
        let new = format!("<{p}tblHeader/>");
        let origin = row.origin.as_deref();
        let of = ("tr", "trPr");
        let new = markup::with_property(origin, &p, of, &[], "tblHeader", Some(&new));
        row.origin = Some(Arc::from(new));
        Some(self.swap_table(id, t, Vec::new()))
    }

    fn split_all_ops(&mut self, id: BlockId) -> Option<Vec<DocOp>> {
        let mut t = self.doc.table(id)?.clone();
        let mut fresh = Vec::new();
        for r in 0..t.rows.len() {
            let starts = columns(&t.rows[r]);
            let mut cells = Vec::new();
            for (mut cell, start) in std::mem::take(&mut t.rows[r].cells).into_iter().zip(starts) {
                let span = cell.span.max(1) as usize;
                cell.v_merge = None;
                cell.span = 1;
                let width = |k: usize| t.grid.get(start + k).copied().filter(|w| *w > 0);
                let mut new = Vec::new();
                for k in 1..span {
                    let mut c = self.new_cell(&cell, &mut fresh);
                    c.width = width(k).or(cell.width.map(|w| w / span as Twips));
                    new.push(c);
                }
                if span > 1 {
                    cell.width = width(0).or(cell.width.map(|w| w / span as Twips));
                }
                cells.push(cell);
                cells.extend(new);
            }
            t.rows[r].cells = cells;
        }
        Some(self.swap_table(id, t, fresh))
    }

    /// The changes that make pictures and shapes decorative.
    fn decorative_ops(&self, found: &[AccessFinding]) -> Option<Vec<DocOp>> {
        let mut ops = Vec::new();
        for f in found.iter().rev() {
            let mut object = self.doc.object_at(f.start)?.clone();
            match &mut object {
                Inline::Image(i) => i.decorative = true,
                Inline::Shape(s) => s.decorative = true,
                _ => return None,
            }
            ops.extend(self.doc.replace_object(f.start, object).ok()?);
        }
        Some(ops)
    }

    /// The changes that mend all of `found`, which are of one kind.
    fn mend_ops(&mut self, found: &[AccessFinding], text: &str) -> Option<Vec<DocOp>> {
        let kind = found.first()?.kind;
        let mut ops = Vec::new();
        match kind {
            AccessKind::NoDescription | AccessKind::Floating => {
                // From the end, as each one takes the place of another.
                for f in found.iter().rev() {
                    let mut object = self.doc.object_at(f.start)?.clone();
                    match (&mut object, kind) {
                        (Inline::Image(i), AccessKind::Floating) => i.placement = None,
                        (Inline::Shape(s), AccessKind::Floating) => s.placement = None,
                        (Inline::Image(i), _) => i.description = text.trim().into(),
                        (Inline::Shape(s), _) => s.description = text.trim().into(),
                        _ => return None,
                    }
                    ops.extend(self.doc.replace_object(f.start, object).ok()?);
                }
            }
            AccessKind::NoHeaderRow | AccessKind::MergedCells => {
                let mut done = HashSet::new();
                // Inner tables come after the ones around them.
                for f in found.iter().rev() {
                    let id = self.found_table(f)?;
                    if !done.insert(id) {
                        continue;
                    }
                    ops.extend(match kind {
                        AccessKind::NoHeaderRow => self.header_row_ops(id)?,
                        _ => self.split_all_ops(id)?,
                    });
                }
            }
            AccessKind::HardToRead => {
                for f in found {
                    ops.extend(self.clearer_ops(f)?);
                }
            }
            AccessKind::SkippedLevel => {
                let all = self.doc.headings();
                let all: Vec<_> = all.iter().filter(|h| !h.text.is_empty()).collect();
                let mut levels: Vec<u8> = all.iter().map(|h| h.level).collect();
                let these: HashSet<BlockId> = found.iter().map(|f| f.start.block).collect();
                for (i, h) in all.iter().enumerate() {
                    if these.contains(&h.block) {
                        close_gap(&mut levels, i);
                    }
                }
                let new = all.iter().zip(levels).filter(|(h, l)| h.level != *l);
                let new: Vec<_> = new.map(|(h, l)| (h.block, l)).collect();
                ops = self.heading_ops(&new);
                // It stays the same heading: a colour of its own does too.
                ops.retain(|op| !matches!(op, DocOp::FormatText { .. }));
            }
            AccessKind::LooksLikeHeading => ops = self.heading_ops(&self.new_levels(found)),
            AccessKind::LinkText => return None,
        }
        Some(ops)
    }

    /// The levels for lines that become headings: below the heading before
    /// them, or by size in a document without any.
    fn new_levels(&self, found: &[AccessFinding]) -> Vec<(BlockId, u8)> {
        let search = Search {
            doc: &self.doc,
            looks: HashMap::new(),
            boxes: HashMap::new(),
            out: Vec::new(),
        };
        let all = search.like_headings();
        let mut sizes: Vec<u32> = all.iter().map(|a| a.1).collect();
        sizes.sort_unstable_by(|a, b| b.cmp(a));
        sizes.dedup();
        let sizes: HashMap<BlockId, usize> = all
            .iter()
            .map(|(b, s)| (*b, sizes.iter().position(|x| x == s).unwrap_or(0)))
            .collect();
        let these: HashSet<BlockId> = found.iter().map(|f| f.start.block).collect();
        let headings: HashMap<BlockId, u8> = self
            .doc
            .headings()
            .iter()
            .map(|h| (h.block, h.level))
            .collect();
        let mut out = Vec::new();
        let mut above = 0;
        for b in self.doc.body() {
            if let Some(l) = headings.get(b) {
                above = *l;
            }
            if these.contains(b) {
                let rank = sizes.get(b).copied().unwrap_or(0).min(2) as u8;
                // Without a heading before it, no level may be skipped.
                let last = out.last().map_or(0, |o: &(BlockId, u8)| o.1);
                let level = match above {
                    0 => (rank + 1).min(last + 1),
                    a => a + 1 + rank.min(last.saturating_sub(a)),
                };
                out.push((*b, level.clamp(1, 9)));
            }
        }
        out
    }

    fn clearer_ops(&self, f: &AccessFinding) -> Option<Vec<DocOp>> {
        let p = self.doc.paragraph(f.start.block)?;
        let story = self.doc.story(f.start.block)?;
        let mut boxes = HashMap::new();
        if let Container::Box(id) = story {
            let at = self.doc.box_shapes().get(&id).copied()?;
            if let Some(Inline::Shape(s)) = self.doc.object_at(at)
                && let ShapeFill::Solid(c) = &s.fill
            {
                boxes.insert(story, Some(self.doc.color_rgb(c)));
            }
        }
        let mut search = Search {
            doc: &self.doc,
            looks: HashMap::new(),
            boxes,
            out: Vec::new(),
        };
        let (back, under) = search.around(f.start.block, story)?;
        let mut ops = Vec::new();
        let mut at = 0;
        for span in &p.text.spans {
            let (s, e) = (at.max(f.start.offset), (at + span.len).min(f.end.offset));
            at += span.len;
            if s >= e {
                continue;
            }
            let look = self.doc.resolve_char(&p.format, &span.format);
            let look = self.doc.effective_char(&look);
            let back = look.highlight.unwrap_or(back);
            let Some(color) = look.color.or(under) else {
                continue;
            };
            // Enough for small letters too: the size may change later.
            let new = Color::Rgb(clearer(color, back, CONTRAST[0]));
            let (a, b) = (Pos::new(f.start.block, s), Pos::new(f.start.block, e));
            ops.extend(self.char_ops(a, b, &[CharProp::Color(Some(new))]));
        }
        Some(ops)
    }
}

impl<S: Shaper> DocEditor<S> {
    /// Everything in the document that makes it hard to use for some
    /// people, by kind and in reading order. This goes through the whole
    /// document: ask again after a pause in typing, not at every key.
    pub fn access_findings(&self) -> Vec<AccessFinding> {
        self.core.access()
    }

    /// Goes to what a finding is about and selects it.
    pub fn go_to_finding(&mut self, f: &AccessFinding) -> bool {
        let len = |b| self.core.doc.paragraph(b).map(|p| p.text.len());
        if len(f.start.block).is_none_or(|l| l < f.end.offset) {
            return false;
        }
        self.core.go_to_story_of(f.start.block);
        self.core.sync();
        self.select(Selection {
            anchor: f.start,
            head: f.end,
        });
        true
    }

    /// Mends one finding, with the user's `text` where its kind asks for
    /// one. False when that is not possible, or it is not there any more.
    pub fn fix_finding(&mut self, f: &AccessFinding, text: &str) -> bool {
        if f.kind.asks().is_some() && text.trim().is_empty() || !self.access_findings().contains(f)
        {
            return false;
        }
        if f.kind == AccessKind::LinkText {
            let link = self.core.link_at(f.start).map(|l| l.0);
            let Some(url) = link.and_then(|l| l.url) else {
                return false;
            };
            return self.go_to_finding(f) && self.set_link(text, &url);
        }
        self.mend(std::slice::from_ref(f), text)
    }

    /// Mends everything of a kind that needs no words from the user, as one
    /// undo step, and says how much that was.
    pub fn fix_findings(&mut self, kind: AccessKind) -> usize {
        if kind.asks().is_some() {
            return 0;
        }
        let mut found = self.access_findings();
        found.retain(|f| f.kind == kind);
        if self.mend(&found, "") {
            found.len()
        } else {
            0
        }
    }

    fn mend(&mut self, found: &[AccessFinding], text: &str) -> bool {
        let Some(kind) = found.first().map(|f| f.kind) else {
            return false;
        };
        self.core.settle();
        let ops = self.core.mend_ops(found, text);
        self.mend_with(kind.fix(), ops)
    }

    /// Says of pictures and shapes without a description that they only
    /// decorate, so that they need none: of `these`, or of all of them.
    pub fn make_decorative(&mut self, these: Option<&AccessFinding>) -> usize {
        let mut found = self.access_findings();
        found.retain(|f| {
            f.kind == AccessKind::NoDescription && these.is_none_or(|these| these == f)
        });
        self.core.settle();
        let ops = self.core.decorative_ops(&found);
        match self.mend_with("Decorative", ops) {
            true => found.len(),
            false => 0,
        }
    }

    fn mend_with(&mut self, label: &str, ops: Option<Vec<DocOp>>) -> bool {
        let Some(ops) = ops.filter(|ops| !ops.is_empty()) else {
            return false;
        };
        self.core.composition = None;
        self.history.end_merge();
        let after = self.core.sel;
        let done = self.run(label, None, Plan::new(ops, after)).is_ok();
        self.history.end_merge();
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contrast_is_that_of_the_guidelines() {
        // Values of the WebAIM contrast checker.
        let same = |a: f32, b: f32| assert!((a - b).abs() < 0.01, "{a} {b}");
        same(contrast(0, 0xFF_FFFF), 21.0);
        same(contrast(0x77_7777, 0xFF_FFFF), 4.48);
        same(contrast(0x76_7676, 0xFF_FFFF), 4.54);
        same(contrast(0xFF_0000, 0xFF_FFFF), 4.0);
        same(contrast(0xFF_FF00, 0xFF_FFFF), 1.07);
    }

    #[test]
    fn a_clearer_colour_keeps_its_hue_and_can_be_read() {
        for back in [0xFF_FFFF, 0, 0x80_8080, 0xFF_FF00, 0x44_72C4] {
            for color in [0xFF_FF00, 0xBF_BFBF, 0x12_3456, 0x80_8080] {
                assert!(contrast(clearer(color, back, 4.5), back) >= 4.5);
            }
        }
        let [r, g, b] = channels(clearer(0xFF_FF00, 0xFF_FFFF, 4.5));
        assert!(r == g && b == 0.0);
    }

    #[test]
    fn closing_a_gap_moves_what_is_below_it_along() {
        let mut levels = [1, 3, 4, 3, 2, 1];
        close_gap(&mut levels, 1);
        assert_eq!(levels, [1, 2, 3, 2, 2, 1]);
        let mut levels = [2, 5, 5, 6, 1];
        close_gap(&mut levels, 1);
        assert_eq!(levels, [2, 3, 3, 4, 1]);
    }

    #[test]
    fn links_that_say_nothing() {
        for t in [
            "Click here",
            " here. ",
            "https://example.com/a",
            "www.a.np",
            "यहाँ क्लिक गर्नुहोस्।",
        ] {
            assert!(says_nothing(t), "{t}");
        }
        for t in [
            "Budget of 2026",
            "नियमावली हेर्नुहोस्",
            "ann@example.com",
            "here is why",
        ] {
            assert!(!says_nothing(t), "{t}");
        }
    }
}
