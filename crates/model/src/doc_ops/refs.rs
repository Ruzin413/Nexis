//! Edits of bookmarks, cross-references, captions and tables of contents,
//! as operations to apply in order as one transaction.
//!
//! The pages come from whoever lays the document out: `pages` gives the
//! number to show for the page a place is on, or `None` while that is not
//! known, which leaves the number there is.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use crate::doc::*;

use super::DocOp;

mod authorities;
mod dates;
mod index;
mod info;
mod sources;

pub use authorities::{AUTHORITIES, Citation};
pub use dates::{ENGLISH_DATES, NEPALI_DATES, date_code, format_moment};
pub use index::IndexMark;
pub use info::PROPERTY_FIELDS;

const MARK: usize = OBJECT.len_utf8();

/// The number to show for the page that a place is on.
pub type PageLabels<'a> = &'a dyn Fn(Pos) -> Option<String>;

/// The paragraphs a field shows as its result.
type FieldLines = Vec<(ParaFormat, RichText)>;

/// What a cross-reference points to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RefTarget {
    Bookmark(String),
    /// A heading, a numbered item or the whole caption.
    Paragraph(BlockId),
    /// Only the label and number of a caption, such as `Figure 1`.
    Caption(BlockId),
}

/// What a cross-reference shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefShows {
    /// The text that it points to.
    Text,
    /// The number of the paragraph, such as `2.1`.
    Number,
    Page,
}

/// Every place gets a number that grows in reading order.
struct Order(HashMap<BlockId, usize>);

impl Order {
    fn new(doc: &Doc) -> Self {
        let blocks = doc.stories().into_iter().flat_map(|s| doc.blocks_within(s));
        Order(blocks.enumerate().map(|(i, b)| (b, i)).collect())
    }

    fn key(&self, p: Pos) -> (usize, usize) {
        (self.0.get(&p.block).copied().unwrap_or(0), p.offset)
    }
}

/// A line of a table of contents.
struct Entry {
    level: u8,
    text: String,
    /// The paragraph it stands for.
    block: BlockId,
    /// The bookmark there.
    anchor: String,
}

/// What a table of contents shows, from its code.
struct TocKind {
    levels: Range<u8>,
    /// Paragraphs with an outline level but no heading style too.
    outline: bool,
    /// Other styles by name in lower case, with their levels.
    styles: Vec<(String, u8)>,
    /// A table of the captions with this label instead.
    label: Option<String>,
    links: bool,
    /// Levels without page numbers.
    bare: Range<u8>,
    separator: Option<String>,
}

/// `1-3` as a range.
fn levels(s: &str) -> Range<u8> {
    let mut n = s.split('-').map(|n| n.trim().parse::<u8>().ok());
    match (n.next().flatten(), n.next().flatten()) {
        (Some(a), Some(b)) => a..b.saturating_add(1),
        (Some(a), None) => a..a.saturating_add(1),
        _ => 1..10,
    }
}

impl TocKind {
    /// `None` for a table made in a way we do not know.
    fn parse(args: &FieldArgs) -> Option<Self> {
        if ['a', 'b', 'd', 'f', 'l', 's']
            .iter()
            .any(|c| args.switch(*c).is_some())
        {
            return None;
        }
        let mut styles = Vec::new();
        if let Some(list) = args.switch('t') {
            let mut parts = list.split([',', ';']);
            while let (Some(name), Some(level)) = (parts.next(), parts.next()) {
                styles.push((name.trim().to_lowercase(), level.trim().parse().ok()?));
            }
        }
        let label = args.switch('c').map(str::to_string);
        let outline = args.switch('u').is_some();
        Some(TocKind {
            levels: match args.switch('o') {
                Some(o) => levels(o),
                None if outline || (styles.is_empty() && label.is_none()) => 1..10,
                None => 0..0,
            },
            outline,
            styles,
            label,
            links: args.switch('h').is_some(),
            bare: args.switch('n').map_or(0..0, levels),
            separator: args.switch('p').map(str::to_string),
        })
    }
}

/// The number format a field asks for with `\*`.
fn number_format(args: &FieldArgs) -> NumFormat {
    let formats = args.switches.iter().filter(|(c, _)| *c == '*');
    for (_, f) in formats {
        let lower = f.starts_with(char::is_lowercase);
        return match f.to_lowercase().as_str() {
            "roman" if lower => NumFormat::LowerRoman,
            "roman" => NumFormat::UpperRoman,
            "alphabetic" if lower => NumFormat::LowerLetter,
            "alphabetic" => NumFormat::UpperLetter,
            "ordinal" => NumFormat::Ordinal,
            "hindiarabic" => NumFormat::Devanagari,
            "arabic" => NumFormat::Decimal,
            _ => continue,
        };
    }
    NumFormat::Decimal
}

fn field_text(code: &str, result: &str, format: &CharFormat) -> RichText {
    let mut out = RichText::default();
    out.push_object(Inline::field_start(code), format.clone());
    out.push_str(&clean_text(result), format.clone());
    out.push_object(Inline::field_end(), format.clone());
    out
}

/// The `SEQ` identifier for a caption label.
fn sequence_name(label: &str) -> String {
    let name = label
        .trim()
        .replace(|c: char| c.is_whitespace() || c == '"' || c == '\\', "_");
    if name.is_empty() {
        "Figure".into()
    } else {
        name
    }
}

impl Doc {
    // -----------------------------------------------------------------------
    // Bookmarks

    fn next_bookmark_id(&self) -> u32 {
        let mut last = 0;
        for story in self.stories() {
            for b in self.blocks_within(story) {
                let objects = self.paragraph(b).into_iter().flat_map(|p| &p.text.objects);
                for o in objects {
                    if let Some(BookmarkEdge::Start(id, _) | BookmarkEdge::End(id)) =
                        o.bookmark_edge()
                    {
                        last = last.max(id.min(0x3FFF_FFFF));
                    }
                }
            }
        }
        last + 1
    }

    fn insert_edge(&self, at: Pos, edge: BookmarkEdge) -> DocOp {
        let mut text = RichText::default();
        text.push_object(edge.inline(), self.anchor_format(at));
        DocOp::InsertText { at, text }
    }

    fn bookmark_ops(&self, name: &str, id: u32, start: Pos, end: Pos) -> [DocOp; 2] {
        // The end first, so that the start's offset still holds.
        [
            self.insert_edge(end, BookmarkEdge::End(id)),
            self.insert_edge(start, BookmarkEdge::Start(id, name.into())),
        ]
    }

    /// Names the text between two positions. As in Word a bookmark that
    /// already has the name moves here.
    pub fn insert_bookmark(
        &self,
        name: &str,
        start: Pos,
        end: Pos,
    ) -> Result<Vec<DocOp>, DocError> {
        if !is_bookmark_name(name) {
            return Err(DocError::BadBookmark(name.into()));
        }
        let segments = self.segments(start, end)?;
        let (first, last) = (segments[0], segments[segments.len() - 1]);
        let start = Pos::new(first.block, first.from);
        let end = Pos::new(last.block, last.to);
        let mut ops: Vec<DocOp> = self
            .bookmark_ops(name, self.next_bookmark_id(), start, end)
            .into();
        // The old markers have moved by what was put in before them.
        for op in self.remove_bookmark(name) {
            let DocOp::DeleteText { mut at, len } = op else {
                continue;
            };
            let old = at.offset;
            for new in [start, end] {
                if new.block == at.block && new.offset <= old {
                    at.offset += MARK;
                }
            }
            ops.push(DocOp::DeleteText { at, len });
        }
        Ok(ops)
    }

    /// Takes a bookmark off its text. Nothing if there is no such.
    pub fn remove_bookmark(&self, name: &str) -> Vec<DocOp> {
        let Some(b) = self.bookmark(name) else {
            return Vec::new();
        };
        let mut ops = Vec::new();
        let end = self.paragraph(b.end.block);
        let end = end.and_then(|p| p.text.object_at(b.end.offset)?.bookmark_edge());
        if matches!(end, Some(BookmarkEdge::End(id)) if id == b.id) {
            ops.push(DocOp::DeleteText {
                at: b.end,
                len: MARK,
            });
        }
        ops.push(DocOp::DeleteText {
            at: Pos::new(b.start.block, b.start.offset - MARK),
            len: MARK,
        });
        ops
    }

    // -----------------------------------------------------------------------
    // Fields

    /// Puts a field into the text. Its result is `result` until
    /// [`Doc::update_fields`].
    pub fn insert_field(&self, at: Pos, code: &str, result: &str) -> Result<Vec<DocOp>, DocError> {
        self.check_pos(at)?;
        let text = field_text(code, result, &self.anchor_format(at));
        Ok(vec![DocOp::InsertText { at, text }])
    }

    /// Puts a cross-reference into the text, and a hidden bookmark at its
    /// target if there is none yet.
    pub fn insert_cross_reference(
        &self,
        at: Pos,
        target: &RefTarget,
        shows: RefShows,
        pages: PageLabels,
    ) -> Result<Vec<DocOp>, DocError> {
        self.check_pos(at)?;
        let bookmarks = self.bookmarks();
        let mut ops = Vec::new();
        let fields = self.fields();
        let (name, start, end) = match target {
            RefTarget::Bookmark(name) => {
                let b = self.bookmark(name);
                let b = b.ok_or_else(|| DocError::BadBookmark(name.clone()))?;
                (b.name, b.start, b.end)
            }
            RefTarget::Paragraph(block) | RefTarget::Caption(block) => {
                let len = self.check_pos(Pos::new(*block, 0))?.text.len();
                let number = fields
                    .iter()
                    .find(|f| f.start.block == *block && f.name() == "SEQ")
                    .filter(|_| matches!(target, RefTarget::Caption(_)));
                let to = match number {
                    Some(f) if f.simple => f.end.offset,
                    Some(f) => f.end.offset + MARK,
                    None => len,
                };
                let (start, end) = (Pos::new(*block, 0), Pos::new(*block, to));
                // One around the same text, whatever markers are there too.
                let same = |b: &&Bookmark| {
                    let blank = |a: Pos, b: Pos| {
                        a.block == b.block && {
                            let r = a.offset.min(b.offset)..a.offset.max(b.offset);
                            self.only_markers(a.block, r)
                        }
                    };
                    b.name.starts_with("_Ref") && blank(b.start, start) && blank(b.end, end)
                };
                match bookmarks.iter().find(same) {
                    Some(b) => (b.name.clone(), b.start, b.end),
                    None => {
                        let name = free_name("_Ref", &bookmarks);
                        ops.extend(self.bookmark_ops(&name, self.next_bookmark_id(), start, end));
                        (name, start, end)
                    }
                }
            }
        };
        let values = Values::new(self, &fields, &bookmarks, pages);
        let (code, result) = match shows {
            RefShows::Text => ("REF", values.text(start, end)),
            RefShows::Number => ("REF", Some(values.number(start.block))),
            RefShows::Page => ("PAGEREF", pages(start)),
        };
        let switches = if shows == RefShows::Number {
            " \\r"
        } else {
            ""
        };
        let code = format!("{code} {name}{switches} \\h");
        // Markers at the target may stand before `at`.
        let new = [start, end].into_iter().filter(|_| !ops.is_empty());
        let shift = new
            .filter(|p| p.block == at.block && p.offset <= at.offset)
            .count();
        let format = self.anchor_format(at);
        ops.push(DocOp::InsertText {
            at: Pos::new(at.block, at.offset + shift * MARK),
            text: field_text(&code, &result.unwrap_or_else(|| "1".into()), &format),
        });
        Ok(ops)
    }

    fn only_markers(&self, block: BlockId, range: Range<usize>) -> bool {
        self.paragraph(block).is_some_and(|p| {
            let count = p.text.objects_at();
            let count = count.filter(|(at, o)| range.contains(at) && o.is_marker());
            count.count() * MARK == range.len()
        })
    }

    /// Works out again what captions, cross-references, page references and
    /// tables of contents show. Only what differs is changed; other fields
    /// are left alone. One pass over the document: for a command such as
    /// "Update fields", or before printing.
    pub fn update_fields(&self, pages: PageLabels) -> Vec<DocOp> {
        let fields = self.fields();
        if fields.is_empty() {
            return Vec::new();
        }
        let mut bookmarks = self.bookmarks();
        let order = Order::new(self);
        let mut ops = Vec::new();
        // Up to where a field, or a table that is made anew, has been dealt
        // with; what is in its result goes with it.
        let mut done = (0, 0);
        let mut edits: Vec<(&Field, String)> = Vec::new();
        let mut tables = Vec::new();
        let values = Values::new(self, &fields, &bookmarks, pages);
        for (i, f) in fields.iter().enumerate() {
            if order.key(f.start) < done {
                continue;
            }
            let new = match f.name().as_str() {
                "TOC" if !f.simple => {
                    if let Some(kind) = TocKind::parse(&f.args()) {
                        tables.push((f, kind));
                    }
                    continue;
                }
                _ => values.new.get(&i).cloned(),
            };
            if let Some(new) = new {
                done = order.key(f.end);
                edits.push((f, new));
            }
        }
        let mut names = Vec::new();
        let mut new_ids = 0;
        for (f, kind) in tables {
            let entries = self.toc_entries(&kind, &fields, &mut bookmarks, &mut names, &values);
            if let Some(new) = self.rebuild_toc(f, &kind, &entries, &fields, pages, &mut new_ids) {
                let inside =
                    |p: Pos| order.key(f.start) < order.key(p) && order.key(p) < order.key(f.end);
                edits.retain(|(e, _)| !inside(e.start));
                ops.push((f.start, new));
            }
        }
        // From the end of the document to its start, so that places stay
        // valid.
        for (f, new) in edits {
            ops.push((f.start, self.set_result(f, &new)));
        }
        for (at, op) in names {
            ops.push((at, vec![op]));
        }
        ops.sort_by_key(|(at, _)| std::cmp::Reverse(order.key(*at)));
        ops.into_iter().flat_map(|(_, ops)| ops).collect()
    }

    /// Puts `new` in place of the result of a field, unless it is there.
    pub(super) fn set_result(&self, f: &Field, new: &str) -> Vec<DocOp> {
        let Some(p) = self.paragraph(f.start.block) else {
            return Vec::new();
        };
        let new = clean_text(new);
        if f.simple {
            let shown = match p.text.object_at(f.start.offset) {
                Some(Inline::Opaque(o)) => &o.text,
                _ => return Vec::new(),
            };
            if *shown == new {
                return Vec::new();
            }
            let format = p.text.format_at(f.start.offset).cloned();
            return vec![
                DocOp::DeleteText {
                    at: f.start,
                    len: MARK,
                },
                DocOp::InsertText {
                    at: f.start,
                    text: field_text(&f.code, &new, &format.unwrap_or_default()),
                },
            ];
        }
        // A result of several paragraphs is left alone.
        if f.end.block != f.start.block {
            return Vec::new();
        }
        let old = f.result.offset..f.end.offset;
        if p.text.text[old.clone()] == new {
            return Vec::new();
        }
        let at = if old.is_empty() { f.start } else { f.result };
        let format = p.text.format_at(at.offset).cloned().unwrap_or_default();
        let mut ops = Vec::new();
        if !old.is_empty() {
            ops.push(DocOp::DeleteText {
                at: f.result,
                len: old.len(),
            });
        }
        if !new.is_empty() {
            ops.push(DocOp::insert_text(f.result, &new, format));
        }
        ops
    }

    // -----------------------------------------------------------------------
    // Captions

    /// The labels that captions in the document have, such as `Figure`.
    pub fn caption_labels(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for f in self.fields() {
            let args = f.args();
            if let Some(w) = args.words.first().filter(|_| args.name == "SEQ")
                && !out.contains(w)
            {
                out.push(w.clone());
            }
        }
        out
    }

    /// A caption such as `Figure 1` and `text` in a paragraph of its own
    /// above or below the block `near`. Later captions with the label get
    /// their new numbers from [`Doc::update_fields`].
    pub fn insert_caption(
        &mut self,
        near: BlockId,
        below: bool,
        label: &str,
        format: &NumFormat,
        text: &str,
    ) -> Result<(BlockId, Vec<DocOp>), DocError> {
        let parent = self.parent(near).ok_or(DocError::NoBlock(near))?;
        let index = self.index_of(near).unwrap_or(0);
        let siblings = self.children(parent).unwrap_or_default();
        let before = index.checked_sub(1).map(|i| siblings[i]);
        let name = sequence_name(label);
        let code = match format {
            NumFormat::UpperRoman => "ROMAN",
            NumFormat::LowerRoman => "roman",
            NumFormat::UpperLetter => "ALPHABETIC",
            NumFormat::LowerLetter => "alphabetic",
            NumFormat::Devanagari => "HINDIARABIC",
            _ => "ARABIC",
        };
        let code = format!("SEQ {name} \\* {code}");
        let order = Order::new(self);
        let fields = self.fields();
        let here = (order.key(Pos::new(near, 0)).0 + usize::from(below), 0);
        let numbers = self.sequences(&fields);
        let earlier = fields.iter().enumerate().rev().find(|(_, f)| {
            let args = f.args();
            let same = args
                .words
                .first()
                .is_some_and(|w| w.eq_ignore_ascii_case(&name));
            args.name == "SEQ" && same && order.key(f.start) < here
        });
        let n = earlier.and_then(|(i, _)| numbers.get(&i)).copied();
        let number = format_number(
            n.unwrap_or(0).saturating_add(1),
            &number_format(&FieldArgs::parse(&code)),
        );

        let mut ops = Vec::new();
        let style = self.need_style("caption", &mut ops);
        let plain = CharFormat::default();
        let mut line = RichText::plain(&format!("{} ", clean_text(label.trim())), plain.clone());
        line.append(field_text(&code, &number, &plain));
        line.push_str(&clean_text(text), plain);
        let paragraph = Paragraph {
            text: line,
            format: ParaFormat {
                style,
                ..ParaFormat::default()
            },
        };
        let id = self.new_block_id();
        let after = if below { Some(near) } else { before };
        ops.push(DocOp::insert_paragraph(parent, after, id, paragraph));
        Ok((id, ops))
    }

    /// The number of every `SEQ` field, by its index in `fields`.
    fn sequences(&self, fields: &[Field]) -> HashMap<usize, u32> {
        let mut out = HashMap::new();
        let mut counts: HashMap<String, (u32, Option<usize>)> = HashMap::new();
        // Which heading comes before a field, for `\s`.
        let mut headings: Option<(Order, Vec<(usize, u8)>)> = None;
        for (i, f) in fields.iter().enumerate() {
            let args = f.args();
            let Some(name) = args.words.first().filter(|_| args.name == "SEQ") else {
                continue;
            };
            let count = counts.entry(name.to_lowercase()).or_default();
            if let Some(level) = args.switch('s').and_then(|s| s.parse::<u8>().ok()) {
                let (order, list) = headings.get_or_insert_with(|| {
                    let order = Order::new(self);
                    let list = self.headings().into_iter();
                    let list = list.map(|h| (order.key(Pos::new(h.block, 0)).0, h.level));
                    let list = list.collect();
                    (order, list)
                });
                let at = order.key(f.start).0;
                let last = list.iter().rev().find(|(b, l)| *b <= at && *l <= level);
                let last = last.map(|(b, _)| *b);
                if last != count.1 {
                    *count = (0, last);
                }
            }
            let n = match args.switch('r').and_then(|r| r.parse().ok()) {
                Some(n) => n,
                None if args.switch('c').is_some() => count.0,
                None => count.0.saturating_add(1),
            };
            count.0 = n;
            out.insert(i, n);
        }
        out
    }

    // -----------------------------------------------------------------------
    // Tables of contents

    /// The code for a table of contents of headings of these levels.
    pub fn toc_code(levels: std::ops::RangeInclusive<u8>) -> String {
        format!(
            "TOC \\o \"{}-{}\" \\h \\z \\u",
            levels.start(),
            levels.end()
        )
    }

    /// The code for a table of the captions with a label.
    pub fn figures_code(label: &str) -> String {
        format!("TOC \\h \\z \\c \"{}\"", sequence_name(label))
    }

    /// Puts a table of contents after a block of the body, or at its start,
    /// with a title above it if there is one. `code` is from
    /// [`Doc::toc_code`] or [`Doc::figures_code`]. Returns its first
    /// paragraph too.
    pub fn insert_toc(
        &mut self,
        after: Option<BlockId>,
        title: Option<&str>,
        code: &str,
        pages: PageLabels,
    ) -> Result<(BlockId, Vec<DocOp>), DocError> {
        if let Some(b) = after
            && self.parent(b) != Some(Container::Body)
        {
            return Err(DocError::NotInContainer(b));
        }
        let kind = TocKind::parse(&FieldArgs::parse(code));
        let kind = kind.ok_or_else(|| DocError::BadBookmark(code.into()))?;
        let fields = self.fields();
        let mut bookmarks = self.bookmarks();
        let mut names = Vec::new();
        let values = Values::new(self, &fields, &bookmarks.clone(), pages);
        let entries = self.toc_entries(&kind, &fields, &mut bookmarks, &mut names, &values);
        let mut ops: Vec<DocOp> = Vec::new();
        let lines = self.toc_lines(&kind, &entries, &HashMap::new(), after, pages, &mut ops);
        let blocks = self.field_blocks(title, code, lines, &mut ops);
        let first = blocks.top[0];
        // The headings first: nothing of theirs has moved yet.
        let order = Order::new(self);
        names.sort_by_key(|(at, _)| std::cmp::Reverse(order.key(*at)));
        ops.extend(names.into_iter().map(|(_, op)| op));
        ops.push(DocOp::InsertBlocks {
            parent: Container::Body,
            after,
            blocks,
        });
        Ok((first, ops))
    }

    /// New paragraphs for a field whose result is `lines`, below a title.
    fn field_blocks(
        &mut self,
        title: Option<&str>,
        code: &str,
        lines: Vec<(ParaFormat, RichText)>,
        ops: &mut Vec<DocOp>,
    ) -> Fragment {
        let mut out = Vec::new();
        if let Some(title) = title {
            let style = self.need_style("TOC Heading", ops);
            let format = ParaFormat {
                style,
                ..ParaFormat::default()
            };
            out.push(Paragraph::new(&clean_text(title), format));
        }
        for (i, (format, text)) in lines.into_iter().enumerate() {
            let mut line = RichText::default();
            if i == 0 {
                line.push_object(Inline::field_start(code), CharFormat::default());
            }
            line.append(text);
            out.push(Paragraph { text: line, format });
        }
        let mut last = Paragraph::default();
        last.text
            .push_object(Inline::field_end(), CharFormat::default());
        out.push(last);
        let mut blocks = Fragment::default();
        for p in out {
            let id = self.new_block_id();
            blocks.top.push(id);
            blocks.blocks.push((id, Block::Paragraph(p)));
        }
        blocks
    }

    /// What a table of contents lists. Bookmarks that are missing go to
    /// `names` as operations and to `bookmarks`.
    fn toc_entries(
        &self,
        kind: &TocKind,
        fields: &[Field],
        bookmarks: &mut Vec<Bookmark>,
        names: &mut Vec<(Pos, DocOp)>,
        values: &Values,
    ) -> Vec<Entry> {
        let mut found: Vec<(BlockId, u8, String)> = Vec::new();
        if let Some(label) = &kind.label {
            let mut seen = HashSet::new();
            for f in fields {
                let args = f.args();
                let same = args
                    .words
                    .first()
                    .is_some_and(|w| w.eq_ignore_ascii_case(label));
                if args.name == "SEQ" && same && seen.insert(f.start.block) {
                    let len = self.paragraph(f.start.block).map_or(0, |p| p.text.len());
                    let all = (Pos::new(f.start.block, 0), Pos::new(f.start.block, len));
                    found.push((
                        f.start.block,
                        1,
                        values.text(all.0, all.1).unwrap_or_default(),
                    ));
                }
            }
        } else {
            let by_name = |style: Option<&Style>| {
                let name = style?.name.to_lowercase();
                kind.styles
                    .iter()
                    .find(|(n, _)| *n == name)
                    .map(|(_, l)| *l)
            };
            let mut headings: HashMap<BlockId, Heading> =
                self.headings().into_iter().map(|h| (h.block, h)).collect();
            let has_styles = !kind.styles.is_empty();
            let blocks: Vec<BlockId> = match has_styles {
                true => self.blocks_in_order(),
                false => {
                    let order = self.blocks_in_order();
                    order
                        .into_iter()
                        .filter(|b| headings.contains_key(b))
                        .collect()
                }
            };
            for b in blocks {
                let Some(p) = self.paragraph(b) else { continue };
                let style = p.format.style.as_deref().and_then(|s| self.styles.get(s));
                let heading = headings.remove(&b);
                let level = by_name(style).or_else(|| {
                    let built_in = style.is_some_and(|s| s.heading().is_some());
                    let level = heading.as_ref()?.level;
                    ((kind.outline || built_in) && kind.levels.contains(&level)).then_some(level)
                });
                let Some(level) = level else { continue };
                let text = match heading {
                    Some(h) if !values.results.contains_key(&b) => h.text,
                    _ => {
                        let all = values.text(Pos::new(b, 0), Pos::new(b, p.text.len()));
                        all.unwrap_or_default().trim().to_string()
                    }
                };
                found.push((b, level.clamp(1, 9), text));
            }
        }
        let mut named: HashMap<BlockId, String> = HashMap::new();
        for b in bookmarks.iter().filter(|b| b.name.starts_with("_Toc")) {
            named.entry(b.start.block).or_insert_with(|| b.name.clone());
        }
        let mut id = None;
        let mut out = Vec::new();
        for (block, level, text) in found {
            if text.trim().is_empty() {
                continue;
            }
            let anchor = named.entry(block).or_insert_with(|| {
                let id = id.get_or_insert_with(|| self.next_bookmark_id() + names.len() as u32);
                let name = free_name("_Toc", bookmarks);
                let len = self.paragraph(block).map_or(0, |p| p.text.len());
                let (start, end) = (Pos::new(block, 0), Pos::new(block, len));
                let [last, first] = self.bookmark_ops(&name, *id, start, end);
                names.push((end, last));
                names.push((start, first));
                bookmarks.push(Bookmark {
                    name: name.clone(),
                    start,
                    end,
                    id: *id,
                });
                *id += 1;
                name
            });
            let text = match values.labels().get(&block) {
                Some(l) if kind.label.is_none() && !l.is_empty() => format!("{l}\t{text}"),
                _ => text,
            };
            out.push(Entry {
                level,
                text,
                block,
                anchor: anchor.clone(),
            });
        }
        out
    }

    /// The paragraphs of a table of contents. `old` has the page numbers it
    /// showed, by bookmark.
    fn toc_lines(
        &self,
        kind: &TocKind,
        entries: &[Entry],
        old: &HashMap<String, String>,
        near: Option<BlockId>,
        pages: PageLabels,
        ops: &mut Vec<DocOp>,
    ) -> Vec<(ParaFormat, RichText)> {
        if entries.is_empty() {
            let text = match kind.label {
                Some(_) => "No table of figures entries found.",
                None => "No table of contents entries found.",
            };
            let text = RichText::plain(text, CharFormat::default());
            return vec![(ParaFormat::default(), text)];
        }
        let near = near.or(self.body().first().copied());
        let page = near.and_then(|b| self.section_page(self.section_of(b)?));
        let page = page.copied().unwrap_or(self.page);
        let width = page.columns.layout(page.text_width());
        let width = width.first().map_or(page.text_width(), |c| c.width);
        let mut styles: HashMap<u8, Option<String>> = HashMap::new();
        entries
            .iter()
            .map(|e| {
                let name = match kind.label {
                    Some(_) => "table of figures".into(),
                    None => format!("toc {}", e.level),
                };
                let style = styles.entry(e.level);
                let style = style.or_insert_with(|| self.need_style(&name, ops)).clone();
                let mut tabs = Vec::new();
                if kind.label.is_none() && e.text.contains('\t') {
                    tabs.push(TabStop {
                        pos: 440 * Twips::from(e.level),
                        ..TabStop::default()
                    });
                }
                let plain = CharFormat {
                    link: kind.links.then(|| Link {
                        anchor: Some(e.anchor.clone()),
                        ..Link::default()
                    }),
                    ..CharFormat::default()
                };
                let mut text = RichText::plain(&e.text, plain.clone());
                if !kind.bare.contains(&e.level) {
                    match &kind.separator {
                        Some(s) => text.push_str(&clean_text(s), plain.clone()),
                        None => {
                            text.push_str("\t", plain.clone());
                            tabs.push(TabStop {
                                pos: width,
                                align: TabAlign::Right,
                                leader: TabLeader::Dot,
                            });
                        }
                    }
                    let page = pages(Pos::new(e.block, 0));
                    let page = page.or_else(|| old.get(&e.anchor).cloned());
                    let code = format!("PAGEREF {} \\h", e.anchor);
                    text.append(field_text(
                        &code,
                        &page.unwrap_or_else(|| "1".into()),
                        &plain,
                    ));
                }
                let format = ParaFormat {
                    style,
                    tabs: (!tabs.is_empty()).then(|| Arc::from(tabs)),
                    ..ParaFormat::default()
                };
                (format, text)
            })
            .collect()
    }

    /// Operations that make the lines of a table of contents anew, or
    /// `None` when at most its page numbers differ.
    fn rebuild_toc(
        &self,
        f: &Field,
        kind: &TocKind,
        entries: &[Entry],
        fields: &[Field],
        pages: PageLabels,
        new_ids: &mut u64,
    ) -> Option<Vec<DocOp>> {
        let parent = self.parent(f.start.block)?;
        if self.parent(f.end.block) != Some(parent) {
            return None;
        }
        let siblings = self.children(parent)?;
        let first = self.index_of(f.start.block)?;
        let last = self.index_of(f.end.block)?;
        let mut numbers: HashMap<BlockId, Vec<&Field>> = HashMap::new();
        for p in fields.iter().filter(|p| !p.simple && p.name() == "PAGEREF") {
            numbers.entry(p.start.block).or_default().push(p);
        }
        // What each line says apart from the page: level by style, text and
        // bookmark.
        let mut old_pages = HashMap::new();
        let mut was = Vec::new();
        for (i, b) in siblings[first..=last].iter().enumerate() {
            let Some(p) = self.paragraph(*b) else {
                was.push(None);
                continue;
            };
            let from = if i == 0 { f.result.offset } else { 0 };
            let to = match first + i == last {
                true => f.end.offset,
                false => p.text.len(),
            };
            if i > 0 && first + i == last && from == to {
                break;
            }
            let page = numbers
                .get(b)
                .and_then(|l| l.iter().find(|p| p.start.offset >= from));
            let page = page.filter(|p| p.end.block == *b && p.end.offset <= to);
            let target = page.and_then(|p| p.target());
            let text = match page {
                Some(p2) => {
                    let number = p.text.shown(p2.result.offset..p2.end.offset);
                    old_pages.insert(target.clone().unwrap_or_default(), number);
                    p.text.shown(from..p2.start.offset)
                }
                None => p.text.shown(from..to),
            };
            // With text of its own the first one keeps its look.
            let own = i > 0 || self.only_markers(*b, 0..f.start.offset);
            let style = own.then(|| p.format.style.clone());
            was.push(Some((style, text, target)));
        }
        let mut ops = Vec::new();
        let lines = self.toc_lines(
            kind,
            entries,
            &old_pages,
            Some(f.start.block),
            pages,
            &mut ops,
        );
        let own = matches!(was.first(), Some(Some((Some(_), _, _))));
        let now = lines.iter().enumerate().map(|(i, (format, text))| {
            let end = text.objects_at().next().map_or(text.len(), |(at, _)| at);
            let page = end < text.len();
            let anchor = entries.get(i).filter(|_| page).map(|e| e.anchor.clone());
            let style = (own || i > 0).then(|| format.style.clone());
            Some((style, text.text[..end].to_string(), anchor))
        });
        if now.eq(was.iter().cloned()) {
            return None;
        }

        self.replace_lines(f, lines, new_ids, &mut ops)?;
        Some(ops)
    }

    /// Puts `lines` in place of a result of one or more paragraphs.
    /// `new_ids` counts the ids taken for the same transaction.
    fn replace_lines(
        &self,
        f: &Field,
        lines: Vec<(ParaFormat, RichText)>,
        new_ids: &mut u64,
        ops: &mut Vec<DocOp>,
    ) -> Option<()> {
        let parent = self.parent(f.start.block)?;
        if self.parent(f.end.block) != Some(parent) {
            return None;
        }
        let siblings = self.children(parent)?;
        let first = self.index_of(f.start.block)?;
        let last = self.index_of(f.end.block)?;
        let mut new_id = || {
            *new_ids += 1;
            self.unused_block_id(BlockId(*new_ids))
        };
        // The first paragraph stays for the code and what is before it, the
        // last for the end and what follows it. Work from the end.
        let mut end = f.end;
        let mut between = first + 1..last;
        if first == last {
            let new_id = new_id();
            let format = self.paragraph(f.start.block)?.format.clone();
            ops.push(DocOp::Split {
                at: f.end,
                new_id,
                format: Some(ParaFormat {
                    style: None,
                    tabs: None,
                    ..format
                }),
            });
            end = Pos::new(new_id, 0);
            between = first..first;
        }
        if end.offset > 0 {
            ops.push(DocOp::DeleteText {
                at: Pos::new(end.block, 0),
                len: end.offset,
            });
        }
        if !between.is_empty() {
            ops.push(DocOp::DeleteBlocks {
                first: siblings[between.start],
                count: between.len(),
            });
        }
        let p = self.paragraph(f.start.block)?;
        let to = match first == last {
            true => f.end.offset,
            false => p.text.len(),
        };
        if to > f.result.offset {
            ops.push(DocOp::DeleteText {
                at: f.result,
                len: to - f.result.offset,
            });
        }
        let mut lines = lines.into_iter();
        let (format, text) = lines.next()?;
        ops.push(DocOp::InsertText { at: f.result, text });
        // Text before the table keeps the look of its paragraph.
        if self.only_markers(f.start.block, 0..f.start.offset) {
            ops.push(DocOp::SetParaFormat {
                block: f.start.block,
                format: ParaFormat {
                    mark: p.format.mark.clone(),
                    ..format
                },
            });
        }
        let mut blocks = Fragment::default();
        for (format, text) in lines {
            let id = new_id();
            blocks.top.push(id);
            blocks
                .blocks
                .push((id, Block::Paragraph(Paragraph { text, format })));
        }
        if !blocks.top.is_empty() {
            ops.push(DocOp::InsertBlocks {
                parent,
                after: Some(f.start.block),
                blocks,
            });
        }
        Some(())
    }

    /// The id of a style, which `ops` make if the document lacks it.
    pub(crate) fn need_style(&self, name: &str, ops: &mut Vec<DocOp>) -> Option<String> {
        if let Some(s) = self.style_named(name) {
            return Some(s.id.clone());
        }
        let mut style = self.builtin_style(name)?;
        // Another style may have the id.
        while self.styles.contains_key(&style.id) {
            style.id.push('0');
        }
        let id = style.id.clone();
        let made = |op: &DocOp| matches!(op, DocOp::SetStyle { id: i, .. } if *i == id);
        if !ops.iter().any(made) {
            ops.push(DocOp::SetStyle {
                id: id.clone(),
                style: Some(style),
            });
        }
        Some(id)
    }
}

/// `prefix` and a number that no bookmark has.
fn free_name(prefix: &str, bookmarks: &[Bookmark]) -> String {
    let numbers = bookmarks.iter();
    let numbers = numbers.filter_map(|b| b.name.strip_prefix(prefix)?.parse::<u64>().ok());
    let last = numbers.max().unwrap_or(0).max(100_000_000);
    format!("{prefix}{}", last.saturating_add(1))
}

/// What fields show now.
struct Values<'a> {
    doc: &'a Doc,
    bookmarks: HashMap<String, (Pos, Pos)>,
    /// Of numbers and references, by index in the list of fields.
    new: HashMap<usize, String>,
    /// The same by paragraph: (from, to, new text) of each result, in order.
    results: HashMap<BlockId, Vec<(usize, usize, String)>>,
    labels: std::cell::OnceCell<HashMap<BlockId, String>>,
    pages: PageLabels<'a>,
}

impl<'a> Values<'a> {
    fn new(doc: &'a Doc, fields: &[Field], bookmarks: &[Bookmark], pages: PageLabels<'a>) -> Self {
        let bookmarks = bookmarks.iter();
        let bookmarks = bookmarks.map(|b| (b.name.to_lowercase(), (b.start, b.end)));
        let mut values = Values {
            doc,
            bookmarks: bookmarks.collect(),
            new: HashMap::new(),
            results: HashMap::new(),
            labels: std::cell::OnceCell::new(),
            pages,
        };
        for (i, n) in doc.sequences(fields) {
            let args = fields[i].args();
            let hidden = args.switch('h').is_some() && args.switch('*').is_none();
            let text = match hidden {
                true => String::new(),
                false => format_number(n, &number_format(&args)),
            };
            values.set(i, &fields[i], text);
        }
        // What a reference shows can be in the text that another one shows
        // or in a table: first those that depend on nothing.
        for name in ["PAGEREF", "REF"] {
            for (i, f) in fields.iter().enumerate().filter(|(_, f)| f.name() == name) {
                let text = match name {
                    "REF" => values.reference(f),
                    _ => values.page(f),
                };
                if let Some(text) = text {
                    values.set(i, f, text);
                }
            }
        }
        values
    }

    fn set(&mut self, i: usize, f: &Field, text: String) {
        if f.start.block == f.end.block {
            let from = if f.simple { f.start } else { f.result };
            let all = self.results.entry(f.start.block).or_default();
            let at = all.partition_point(|(a, _, _)| *a < from.offset);
            all.insert(at, (from.offset, f.end.offset, text.clone()));
        }
        self.new.insert(i, text);
    }

    fn labels(&self) -> &HashMap<BlockId, String> {
        self.labels.get_or_init(|| self.doc.list_labels())
    }

    /// The text between two places of one paragraph, with new numbers in
    /// captions.
    fn text(&self, start: Pos, end: Pos) -> Option<String> {
        if start.block != end.block {
            return None;
        }
        let p = self.doc.paragraph(start.block)?;
        let mut out = String::new();
        let mut at = start.offset;
        for (from, to, new) in self.results.get(&start.block).into_iter().flatten() {
            if *from >= at && *to <= end.offset {
                out.push_str(&p.text.shown(at..*from));
                out.push_str(new);
                at = *to;
            }
        }
        out.push_str(&p.text.shown(at..end.offset));
        Some(out)
    }

    /// The number of a paragraph as a cross-reference shows it.
    fn number(&self, block: BlockId) -> String {
        let label = self.labels().get(&block).map(|l| l.trim_end_matches('.'));
        label.filter(|l| !l.is_empty()).unwrap_or("0").to_string()
    }

    fn target(&self, f: &Field) -> Option<(Pos, Pos)> {
        self.bookmarks.get(&f.target()?.to_lowercase()).copied()
    }

    fn page(&self, f: &Field) -> Option<String> {
        let (start, _) = self.target(f)?;
        // Another switch asks for more than the number.
        let plain = f
            .args()
            .switches
            .iter()
            .all(|(c, _)| *c == 'h' || *c == '*');
        plain.then(|| (self.pages)(start)).flatten()
    }

    fn reference(&self, f: &Field) -> Option<String> {
        let args = f.args();
        let known = |c: &char| matches!(c, 'h' | 'n' | 'r' | 'w' | '*');
        if !args.switches.iter().all(|(c, _)| known(c)) {
            return None;
        }
        let (start, end) = self.target(f)?;
        let number = ['n', 'r', 'w'].iter().any(|c| args.switch(*c).is_some());
        let mut text = match number {
            true => self.number(start.block),
            false => self.text(start, end)?,
        };
        for (_, how) in args.switches.iter().filter(|(c, _)| *c == '*') {
            text = match how.to_lowercase().as_str() {
                "upper" => text.to_uppercase(),
                "lower" => text.to_lowercase(),
                "charformat" | "mergeformat" => text,
                _ => return None,
            };
        }
        Some(text)
    }
}
