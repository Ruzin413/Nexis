//! Text from other programs and for them: what [`ed_html`] read becomes a
//! part of the document, and the selection becomes what it writes.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write;
use std::sync::Arc;

use ed_html::{Block as Out, Content, Line, LineKind, ListItem, Para, Row as OutRow, Upright};
use ed_model::doc::{
    Align, Block, BlockId, Cell, CellId, CharFormat, Color, Container, Doc, Fragment, Inline,
    Level, LineSpacing, OBJECT, ParaFormat, Paragraph, RichText, Row, Table, Twips, VMerge,
};
use ed_model::doc_ops::DocOp;
use ed_model::history::Document;
use ed_text::Shaper;

use super::DocEditor;
use super::format::Clip;
use super::look::{Place, TableLook, VAlign};
use super::objects_edit::units;
use super::table_design::prefix;
use crate::picture::picture_size;

/// How text of another program looks here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PasteLook {
    /// As it was there.
    Theirs,
    /// As the text here, but bold, italic, headings, lists and tables stay.
    Ours,
}

/// The most columns of a table in Word.
const MOST_COLUMNS: usize = 63;
const LEAST_COLUMN: Twips = 180;
const LINK_STYLE: &str = "Hyperlink";
/// The colors that programs give to links.
const LINK_COLORS: [u32; 6] = [0x0000FF, 0x0000EE, 0x0563C1, 0x467886, 0x1155CC, 0x0066CC];

/// What had to be added to the document first, by what it was called there.
struct Brought {
    lists: Vec<Option<u32>>,
    media: HashMap<String, String>,
    look: PasteLook,
    /// Between the margins.
    width: Twips,
    prefix: String,
}

fn font_name(f: &Option<ed_model::doc::FontRef>) -> Option<&str> {
    match f {
        Some(ed_model::doc::FontRef::Name(n)) => Some(n),
        _ => None,
    }
}

impl Brought {
    /// `f` without what the paragraph's style says already.
    fn letters(&self, doc: &Doc, para: &ParaFormat, f: &CharFormat) -> CharFormat {
        let style = f.link.as_ref().map(|_| LINK_STYLE.to_string());
        let style = style.filter(|s| doc.styles.contains_key(s));
        let plain = CharFormat {
            style: style.clone(),
            ..CharFormat::default()
        };
        let base = doc.effective_char(&doc.resolve_char(para, &plain));
        let differs = |v: Option<bool>, b: bool| v.filter(|v| *v != b);
        let mut out = CharFormat {
            style,
            bold: differs(f.bold, base.bold),
            bold_cs: differs(f.bold_cs, base.bold_cs),
            italic: differs(f.italic, base.italic),
            italic_cs: differs(f.italic_cs, base.italic_cs),
            underline: f.underline.clone().filter(|u| *u != base.underline),
            strike: differs(f.strike, base.strike),
            vertical: f.vertical,
            link: f.link.clone(),
            ..CharFormat::default()
        };
        if out.link.is_some() && out.underline == Some(ed_model::doc::Underline::None) {
            out.underline = None;
        }
        if self.look == PasteLook::Ours {
            return out;
        }
        out.font = f
            .font
            .clone()
            .filter(|_| font_name(&f.font) != Some(&base.font));
        out.font_cs = f
            .font_cs
            .clone()
            .filter(|_| font_name(&f.font_cs) != Some(&base.font_cs));
        out.size = f.size.filter(|s| *s != base.size);
        out.size_cs = f.size_cs.filter(|s| *s != base.size_cs);
        out.highlight = f.highlight;
        out.raise = f.raise;
        out.spacing = f.spacing.filter(|s| *s != base.spacing);
        out.color = f.color.clone().filter(|c| match (c, base.color) {
            (Color::Rgb(c), _) if out.link.is_some() && LINK_COLORS.contains(c) => false,
            (Color::Rgb(c), Some(b)) => *c != b,
            // Black is the color that text without one has.
            (Color::Rgb(0) | Color::Auto, None) => false,
            _ => true,
        });
        out
    }

    fn paragraph(&self, doc: &Doc, p: &Para) -> Paragraph {
        let named = p.style.as_ref().and_then(|n| doc.style_named(n));
        let list = p
            .list
            .and_then(|l| Some((self.lists.get(l.list).copied()??, l.level)));
        let styled = ParaFormat {
            style: named.map(|s| s.id.clone()),
            list: list.map(|l| l.0),
            list_level: list.map(|l| l.1),
            ..ParaFormat::default()
        };
        let base = doc.resolve_para(&styled);
        let f = &p.text.format;
        let mut format = styled;
        let near =
            |a: Option<Twips>, b: Option<Twips>| a.filter(|a| (a - b.unwrap_or(0)).abs() > 1);
        let align = base.align.clone().unwrap_or(Align::Left);
        format.align = f.align.clone().filter(|a| *a != align);
        if self.look == PasteLook::Theirs {
            format.space_before = near(f.space_before, base.space_before);
            format.space_after = near(f.space_after, base.space_after);
            let line = base.line_spacing.unwrap_or(LineSpacing::Auto(240));
            format.line_spacing = f.line_spacing.filter(|l| *l != line);
            format.indent_left = near(f.indent_left, base.indent_left);
            format.indent_right = near(f.indent_right, base.indent_right);
            format.indent_first = near(f.indent_first, base.indent_first);
            format.tabs = f.tabs.clone();
            format.keep_next = f.keep_next.filter(|k| Some(*k) != base.keep_next);
            format.keep_lines = f.keep_lines.filter(|k| Some(*k) != base.keep_lines);
            format.page_break_before = f.page_break_before;
            format.shading = f.shading.clone();
        }
        format.borders = f.borders.clone();
        let mut text = p.text.text.clone();
        for s in &mut text.spans {
            s.format = self.letters(doc, &format, &s.format);
        }
        text.normalize();
        for o in &mut text.objects {
            if let Inline::Image(i) = o {
                self.fit(doc, i);
            }
        }
        Paragraph { text, format }
    }

    /// The name that a picture has here, and a size where none was told.
    fn fit(&self, doc: &Doc, i: &mut ed_model::doc::Image) {
        if let Some(key) = self.media.get(&i.media) {
            i.media.clone_from(key);
        }
        let bytes = doc.media.get(&i.media).map(|m| &m.bytes[..]);
        let (w, h) = bytes.and_then(picture_size).unwrap_or((300, 200));
        let (w, h) = (units(w as f32).max(1), units(h as f32).max(1));
        let part = |a: i64, b: i64, c: i64| (a as f64 * b as f64 / c as f64).round() as i64;
        (i.width, i.height) = match (i.width, i.height) {
            (0, 0) => (w, h),
            (0, own) => (part(own, w, h), own),
            (own, 0) => (own, part(own, h, w)),
            both => both,
        };
        let most = i64::from(self.width) * 635;
        if i.width > most {
            i.height = part(i.height, most, i.width).max(1);
            i.width = most;
        }
    }

    // ---- Tables ----

    fn table(&self, doc: &Doc, t: &ed_html::Table, ids: &mut Ids, depth: usize) -> Block {
        let count = t.columns.len().max(1);
        let known: Twips = t.columns.iter().flatten().sum();
        let missing = t.columns.iter().filter(|c| c.is_none()).count() as Twips;
        let room = (self.width / (depth as Twips + 1)).max(LEAST_COLUMN);
        let rest = match missing {
            0 => 0,
            n => ((room - known) / n).max(room / count as Twips / 2),
        };
        let mut grid: Vec<Twips> = t.columns.iter().map(|c| c.unwrap_or(rest)).collect();
        grid.resize(count, rest);
        let sum: i64 = grid.iter().map(|w| i64::from(*w)).sum();
        for w in &mut grid {
            if sum > i64::from(room) {
                *w = (i64::from(*w) * i64::from(room) / sum) as Twips;
            }
            *w = (*w).max(LEAST_COLUMN);
        }
        let mut rows = Vec::with_capacity(t.rows.len());
        // For each column where a cell from above starts: the rows it still
        // covers, and its columns.
        let mut above = vec![(0usize, 1usize); count];
        let mut looks: Vec<Option<Arc<str>>> = vec![None; count];
        for row in &t.rows {
            let mut cells = Vec::new();
            let mut next = row.cells.iter().peekable();
            let mut at = 0;
            while at < count {
                while next.next_if(|c| c.column < at).is_some() {}
                if above[at].0 > 0 {
                    let span = above[at].1;
                    above[at].0 -= 1;
                    let mut cell = self.blank(ids, span, &grid[at..at + span]);
                    cell.v_merge = Some(VMerge::Continue);
                    // Its part of the lines and the color.
                    cell.origin = looks[at].clone();
                    cells.push(cell);
                    at += span;
                    continue;
                }
                let free = (at..count).take_while(|c| above[*c].0 == 0).count();
                match next.next_if(|c| c.column == at) {
                    Some(c) => {
                        let span = c.columns.clamp(1, free);
                        let mut cell = self.blank(ids, span, &grid[at..at + span]);
                        if c.rows > 1 {
                            cell.v_merge = Some(VMerge::Restart);
                            above[at] = (c.rows - 1, span);
                        }
                        self.fill(doc, c, &mut cell, ids, depth);
                        looks[at] = cell.origin.clone();
                        cells.push(cell);
                        at += span;
                    }
                    None => {
                        cells.push(self.blank(ids, 1, &grid[at..=at]));
                        at += 1;
                    }
                }
            }
            rows.push(Row {
                cells,
                origin: self.row_markup(row),
            });
        }
        Block::Table(Table {
            grid,
            rows,
            origin: Some(self.table_markup(t)),
        })
    }

    fn blank(&self, ids: &mut Ids, span: usize, grid: &[Twips]) -> Cell {
        let id = ids.fresh();
        let format = ParaFormat {
            space_after: Some(0),
            line_spacing: Some(LineSpacing::Auto(240)),
            ..ParaFormat::default()
        };
        ids.blocks
            .push((id, Block::Paragraph(Paragraph::new("", format))));
        Cell {
            blocks: vec![id],
            span: span as u32,
            width: Some(grid.iter().sum()),
            ..Cell::new(CellId(id.0))
        }
    }

    fn fill(&self, doc: &Doc, c: &ed_html::Cell, cell: &mut Cell, ids: &mut Ids, depth: usize) {
        cell.origin = self.cell_markup(c);
        let mut blocks = Vec::new();
        for b in &c.blocks {
            let id = ids.fresh();
            let block = match b {
                Out::Para(p) => {
                    let mut p = p.clone();
                    let f = &mut p.text.format;
                    // Between the paragraphs of a cell there is no space
                    // that nobody asked for.
                    f.space_after.get_or_insert(0);
                    f.space_before.get_or_insert(0);
                    f.line_spacing.get_or_insert(LineSpacing::Auto(240));
                    f.align = f.align.take().or(c.align.clone());
                    Block::Paragraph(self.paragraph(doc, &p))
                }
                Out::Table(t) => self.table(doc, t, ids, depth + 1),
            };
            ids.blocks.push((id, block));
            blocks.push(id);
        }
        // The last thing in a cell is a paragraph.
        if matches!(c.blocks.last(), Some(Out::Para(_))) {
            let old = std::mem::replace(&mut cell.blocks, blocks);
            ids.blocks.retain(|b| !old.contains(&b.0));
        } else {
            blocks.append(&mut cell.blocks);
            cell.blocks = blocks;
        }
    }

    fn cell_markup(&self, c: &ed_html::Cell) -> Option<Arc<str>> {
        let p = &self.prefix;
        let mut x = String::new();
        if c.lines.iter().any(Option::is_some) {
            let _ = write!(x, "<{p}tcBorders>");
            let [left, right, top, bottom] = c.lines;
            for (name, line) in [
                ("top", top),
                ("left", left),
                ("bottom", bottom),
                ("right", right),
            ] {
                let _ = match line {
                    Some(l) => {
                        let color = l.color.map_or("auto".into(), |c| format!("{c:06X}"));
                        write!(
                            x,
                            "<{p}{name} {p}val=\"{}\" {p}sz=\"{}\" {p}space=\"0\" {p}color=\"{color}\"/>",
                            line_name(l.kind),
                            l.width.clamp(2, 96)
                        )
                    }
                    None => write!(x, "<{p}{name} {p}val=\"nil\"/>"),
                };
            }
            let _ = write!(x, "</{p}tcBorders>");
        }
        if let Some(f) = c.fill {
            let _ = write!(
                x,
                "<{p}shd {p}val=\"clear\" {p}color=\"auto\" {p}fill=\"{:06X}\"/>",
                f & 0xFF_FFFF
            );
        }
        if c.no_wrap {
            let _ = write!(x, "<{p}noWrap/>");
        }
        if c.padding.iter().any(Option::is_some) {
            let _ = write!(x, "<{p}tcMar>");
            let [left, right, top, bottom] = c.padding;
            for (name, pad) in [
                ("top", top),
                ("left", left),
                ("bottom", bottom),
                ("right", right),
            ] {
                if let Some(v) = pad {
                    let v = v.clamp(0, 31_680);
                    let _ = write!(x, "<{p}{name} {p}w=\"{v}\" {p}type=\"dxa\"/>");
                }
            }
            let _ = write!(x, "</{p}tcMar>");
        }
        match c.upright {
            Some(Upright::Middle) => {
                let _ = write!(x, "<{p}vAlign {p}val=\"center\"/>");
            }
            Some(Upright::Bottom) => {
                let _ = write!(x, "<{p}vAlign {p}val=\"bottom\"/>");
            }
            _ => {}
        }
        (!x.is_empty()).then(|| Arc::from(format!("<{p}tc><{p}tcPr>{x}</{p}tcPr></{p}tc>")))
    }

    fn row_markup(&self, row: &OutRow) -> Option<Arc<str>> {
        let p = &self.prefix;
        let mut x = String::new();
        if let Some(h) = row.height {
            let _ = write!(x, "<{p}trHeight {p}val=\"{}\"/>", h.clamp(1, 31_680));
        }
        if row.header {
            let _ = write!(x, "<{p}tblHeader/>");
        }
        (!x.is_empty()).then(|| Arc::from(format!("<{p}tr><{p}trPr>{x}</{p}trPr></{p}tr>")))
    }

    fn table_markup(&self, t: &ed_html::Table) -> Arc<str> {
        let p = &self.prefix;
        let mut x = format!("<{p}tblW {p}w=\"0\" {p}type=\"auto\"/>");
        match t.align {
            Some(Align::Center) => {
                let _ = write!(x, "<{p}jc {p}val=\"center\"/>");
            }
            Some(Align::Right) => {
                let _ = write!(x, "<{p}jc {p}val=\"right\"/>");
            }
            _ if t.indent != 0 => {
                let _ = write!(x, "<{p}tblInd {p}w=\"{}\" {p}type=\"dxa\"/>", t.indent);
            }
            _ => {}
        }
        let _ = write!(x, "<{p}tblLook {p}val=\"04A0\"/>");
        Arc::from(format!("<{p}tbl><{p}tblPr>{x}</{p}tblPr></{p}tbl>"))
    }
}

fn line_name(kind: LineKind) -> &'static str {
    match kind {
        LineKind::Solid | LineKind::Hair => "single",
        LineKind::Double => "double",
        LineKind::Dotted => "dotted",
        LineKind::Dashed => "dashed",
        LineKind::DotDash => "dotDash",
        LineKind::DotDotDash => "dotDotDash",
    }
}

/// Numbers for blocks that get others when they are pasted.
#[derive(Default)]
struct Ids {
    last: u64,
    blocks: Vec<(BlockId, Block)>,
}

impl Ids {
    fn fresh(&mut self) -> BlockId {
        self.last += 1;
        BlockId(self.last)
    }
}

/// The styles and lists that text uses, also in tables.
fn used(blocks: &[Out], styles: &mut Vec<String>, lists: &mut HashSet<usize>, links: &mut bool) {
    for b in blocks {
        match b {
            Out::Para(p) => {
                if let Some(s) = p.style.as_ref().filter(|s| !styles.contains(s)) {
                    styles.push(s.clone());
                }
                lists.extend(p.list.map(|l| l.list));
                *links |= p.text.text.spans.iter().any(|s| s.format.link.is_some());
            }
            Out::Table(t) => {
                for c in t.rows.iter().flat_map(|r| &r.cells) {
                    used(&c.blocks, styles, lists, links);
                }
            }
        }
    }
}

/// Tables that a page cannot have, and all of them where only text can
/// stand, as lines with tabs.
fn without_tables(blocks: &[Out], all: bool) -> Vec<Out> {
    let mut out = Vec::new();
    for b in blocks {
        let Out::Table(t) = b else {
            out.push(b.clone());
            continue;
        };
        if !all && t.columns.len() <= MOST_COLUMNS {
            out.push(b.clone());
            continue;
        }
        let lone = Content {
            blocks: vec![b.clone()],
            ..Content::default()
        };
        let lines = lone.plain();
        out.extend(lines.split('\n').map(|l| {
            Out::Para(Para {
                text: Paragraph::new(l, ParaFormat::default()),
                ..Para::default()
            })
        }));
    }
    out
}

impl<S: Shaper> DocEditor<S> {
    /// Pastes text of another program as one undo step. Returns false when
    /// there was nothing in it or it cannot be put here.
    pub fn paste_content(&mut self, content: &Content, look: PasteLook) -> bool {
        if content.is_empty() {
            return false;
        }
        self.history.end_merge();
        let at = self.core.ordered().0;
        let inside = self.core.sibling_index(at.block);
        let inside = inside.is_none_or(|(parent, _)| matches!(parent, Container::Cell(_)));
        let blocks = without_tables(&content.blocks, inside);
        let mut undo = Vec::new();
        let (first, brought) = self.bring(content, &blocks, look, &mut undo);
        let clip = self.clip_of(&blocks, content, &brought);
        let mut plan = self.core.plan_paste(&clip);
        // The document as it was; the step adds all of it again.
        for op in undo.iter().rev() {
            let _ = self.core.doc.apply(op);
        }
        plan.ops.splice(0..0, first);
        let done = self.run("Paste", None, plan).is_ok();
        self.core.composition = None;
        self.history.end_merge();
        done
    }

    /// Adds the pictures, styles and lists of `content` to the document and
    /// returns how. `undo` takes them out, from its last on.
    fn bring(
        &mut self,
        content: &Content,
        blocks: &[Out],
        look: PasteLook,
        undo: &mut Vec<DocOp>,
    ) -> (Vec<DocOp>, Brought) {
        let doc = &mut self.core.doc;
        let mut ops = Vec::new();
        let mut add = |doc: &mut Doc, op: DocOp| {
            if let Ok(back) = doc.apply(&op) {
                undo.push(back);
                ops.push(op);
                return true;
            }
            false
        };
        let (mut styles, mut lists, mut links) = (Vec::new(), HashSet::new(), false);
        used(blocks, &mut styles, &mut lists, &mut links);
        for name in &styles {
            if doc.style_named(name).is_none()
                && let Some(s) = doc.builtin_style(name)
                && !doc.styles.contains_key(&s.id)
            {
                let (id, style) = (s.id.clone(), Some(s));
                add(doc, DocOp::SetStyle { id, style });
            }
        }
        if links && !doc.styles.contains_key(LINK_STYLE) {
            let chars = CharFormat {
                color: Some(Color::Rgb(0x0563C1)),
                underline: Some(ed_model::doc::Underline::Single),
                ..CharFormat::default()
            };
            let style = ed_model::doc::Style {
                chars,
                ..ed_model::doc::Style::new(
                    LINK_STYLE,
                    LINK_STYLE,
                    ed_model::doc::StyleKind::Character,
                )
            };
            let (id, style) = (LINK_STYLE.to_string(), Some(style));
            add(doc, DocOp::SetStyle { id, style });
        }
        let mut numbers = vec![None; content.lists.len()];
        let mut lists: Vec<usize> = lists.into_iter().collect();
        lists.sort_unstable();
        for i in lists {
            let Some(levels) = content.lists.get(i) else {
                continue;
            };
            let (num, new) = doc.add_list(levels.clone());
            if new.into_iter().all(|op| add(doc, op)) {
                numbers[i] = Some(num);
            }
        }
        let mut media = HashMap::new();
        for (name, m) in &content.media {
            let ending = m.content_type.rsplit('/').next().unwrap_or("png");
            let key = doc.new_media_key(ending, 0);
            let set = DocOp::SetMedia {
                key: key.clone(),
                media: Some(m.clone()),
            };
            if add(doc, set) {
                media.insert(name.clone(), key);
            }
        }
        let prefix = prefix(doc);
        let brought = Brought {
            lists: numbers,
            media,
            look,
            width: self.core.column_twips(),
            prefix,
        };
        (ops, brought)
    }

    fn clip_of(&self, blocks: &[Out], content: &Content, brought: &Brought) -> Clip {
        let doc = &self.core.doc;
        let mut ids = Ids::default();
        let (mut top, mut paragraphs) = (Vec::new(), Vec::new());
        let tables = blocks.iter().any(|b| matches!(b, Out::Table(_)));
        for b in blocks {
            let block = match b {
                Out::Para(p) => Block::Paragraph(brought.paragraph(doc, p)),
                Out::Table(t) => brought.table(doc, t, &mut ids, 0),
            };
            if let Block::Paragraph(p) = &block
                && !tables
            {
                paragraphs.push(p.clone());
                continue;
            }
            let id = ids.fresh();
            ids.blocks.push((id, block));
            top.push(id);
        }
        let blank = || Paragraph::new("", ParaFormat::default());
        let whole = !content.open || matches!(blocks.last(), Some(Out::Table(_)));
        if tables && whole {
            let id = ids.fresh();
            ids.blocks.push((id, Block::Paragraph(blank())));
            top.push(id);
        } else if whole {
            paragraphs.push(blank());
        }
        Clip {
            text: content.plain(),
            paragraphs,
            blocks: tables.then_some(Fragment {
                top,
                blocks: ids.blocks,
            }),
            own_notes: false,
        }
    }

    // ---- For other programs ----

    /// What was copied with [`DocEditor::copy`], as other programs can read
    /// it: every look is said, as they do not know the styles here.
    pub fn content_of(&self, clip: &Clip) -> Content {
        leaving(&self.core.doc, clip)
    }
}

/// The same for [`DocEditor::copy_along`].
pub fn content_of_part(part: &Doc) -> Content {
    leaving(part, &super::carry::clip_of_part(part))
}

fn leaving(doc: &Doc, clip: &Clip) -> Content {
    let mut w = Leaving {
        doc,
        lists: HashMap::new(),
        out: Content::default(),
    };
    let blocks = match &clip.blocks {
        Some(f) => {
            let all: HashMap<BlockId, &Block> = f.blocks.iter().map(|b| (b.0, &b.1)).collect();
            w.blocks(&f.top, &all)
        }
        None => {
            let paras = clip.paragraphs.iter();
            paras.map(|p| Out::Para(w.para(p, None))).collect()
        }
    };
    w.out.blocks = blocks;
    // The last paragraph was not copied with its end.
    let last = w.out.blocks.last();
    w.out.open = matches!(last, Some(Out::Para(_)));
    if w.out.open && w.out.blocks.len() > 1 && is_blank(w.out.blocks.last()) {
        w.out.blocks.pop();
        w.out.open = false;
    }
    w.out
}

fn is_blank(b: Option<&Out>) -> bool {
    matches!(b, Some(Out::Para(p)) if p.text.text.is_empty())
}

struct Leaving<'d> {
    doc: &'d Doc,
    lists: HashMap<u32, usize>,
    out: Content,
}

impl Leaving<'_> {
    fn blocks(&mut self, ids: &[BlockId], all: &HashMap<BlockId, &Block>) -> Vec<Out> {
        let mut out = Vec::new();
        for id in ids {
            match all.get(id) {
                Some(Block::Paragraph(p)) => out.push(Out::Para(self.para(p, None))),
                Some(Block::Table(t)) => out.push(Out::Table(self.table(t, all))),
                _ => {}
            }
        }
        out
    }

    fn list(&mut self, num: u32, level: u8) -> Option<ListItem> {
        self.doc.list_level(num, level)?;
        let next = self.out.lists.len();
        let list = *self.lists.entry(num).or_insert(next);
        if list == next {
            let levels = (0..9).map_while(|l| self.doc.list_level(num, l));
            let levels: Vec<Level> = levels.cloned().collect();
            self.out.lists.push(levels);
        }
        Some(ListItem { list, level })
    }

    /// `under` is the look that a table gives to the text in it.
    fn para(&mut self, p: &Paragraph, under: Option<(&CharFormat, Option<u32>)>) -> Para {
        let mut format = self.doc.resolve_para(&p.format);
        let style = format.style.take().and_then(|s| self.doc.styles.get(&s));
        let style = style
            .filter(|s| !s.is_default)
            .map(|s| s.name.to_lowercase());
        let level = format.list_level.take().unwrap_or(0);
        let list = format.list.take().filter(|n| *n != 0);
        let list = list.and_then(|n| self.list(n, level));
        format.shading = match format.shading.take() {
            None | Some(Color::Auto) => None,
            Some(c) => Some(Color::Rgb(self.doc.color_rgb(&c))),
        };
        (format.mark, format.change, format.comment) = (None, None, None);
        let mut text = RichText::default();
        let (mut at, mut object) = (0, 0);
        for s in &p.text.spans {
            let run = &p.text.text[at..at + s.len];
            at += s.len;
            let objects = run.chars().filter(|c| *c == OBJECT).count();
            let own = &p.text.objects[object..object + objects];
            object += objects;
            if s.format.deleted.is_some() {
                continue;
            }
            let look = self.letters(&p.format, &s.format, under);
            let mut own = own.iter();
            let mut rest = run;
            while let Some(i) = rest.find(OBJECT) {
                text.push_str(&rest[..i], look.clone());
                rest = &rest[i + OBJECT.len_utf8()..];
                match own.next() {
                    Some(Inline::Image(image)) => {
                        if let Some(m) = self.doc.media.get(&image.media) {
                            self.out.media.insert(image.media.clone(), m.clone());
                            text.push_object(Inline::Image(image.clone()), look.clone());
                        }
                    }
                    // An equation in words.
                    Some(o) => {
                        if let Some(e) = o.equation() {
                            text.push_str(&e.text, look.clone());
                        }
                    }
                    None => {}
                }
            }
            text.push_str(rest, look);
        }
        Para {
            style,
            list,
            text: Paragraph { text, format },
        }
    }

    fn letters(
        &self,
        para: &ParaFormat,
        f: &CharFormat,
        under: Option<(&CharFormat, Option<u32>)>,
    ) -> CharFormat {
        let mut all = self.doc.resolve_char(para, f);
        if let Some((u, _)) = under {
            all.bold = f.bold.or(u.bold).or(all.bold);
            all.bold_cs = f.bold_cs.or(u.bold_cs).or(all.bold_cs);
            all.italic = f.italic.or(u.italic).or(all.italic);
            all.italic_cs = f.italic_cs.or(u.italic_cs).or(all.italic_cs);
            all.color = f.color.clone().or(u.color.clone()).or(all.color);
        }
        let e = self.doc.effective_char(&all);
        let ink = under.and_then(|u| u.1);
        let name = |n: String| Some(ed_model::doc::FontRef::Name(n));
        let on = |v: bool| v.then_some(true);
        CharFormat {
            bold: on(e.bold),
            bold_cs: Some(e.bold_cs).filter(|b| *b || e.bold),
            italic: on(e.italic),
            italic_cs: Some(e.italic_cs).filter(|b| *b || e.italic),
            strike: on(e.strike || e.double_strike),
            underline: Some(e.underline).filter(|u| *u != ed_model::doc::Underline::None),
            font: name(e.font),
            font_cs: name(e.font_cs),
            size: Some(e.size),
            size_cs: Some(e.size_cs),
            color: e.color.or(ink).map(Color::Rgb),
            highlight: all.highlight,
            vertical: all.vertical,
            raise: Some(e.raise).filter(|r| *r != 0),
            spacing: Some(e.spacing).filter(|s| *s != 0),
            language_cs: all.language_cs,
            link: e.link.filter(|l| l.url.is_some()),
            ..CharFormat::default()
        }
    }

    fn table(&mut self, t: &Table, all: &HashMap<BlockId, &Block>) -> ed_html::Table {
        let look = TableLook::of(self.doc, t);
        let twips = |px: f32| (px * 15.0).round() as Twips;
        let wide = t
            .rows
            .iter()
            .map(|r| r.cells.iter().map(|c| c.span as usize).sum::<usize>());
        let wide = wide.max().unwrap_or(0).max(t.grid.len());
        let mut out = ed_html::Table {
            columns: t.grid.iter().map(|w| Some(*w)).collect(),
            ..ed_html::Table::default()
        };
        out.columns.resize(wide, None);
        match look.place {
            Place::Left(x) => out.indent = twips(x),
            Place::Center => out.align = Some(Align::Center),
            Place::Right => out.align = Some(Align::Right),
        }
        // The cell that began a merged one, by its column: row and place.
        let mut began: BTreeMap<usize, (usize, usize)> = BTreeMap::new();
        for (r, row) in t.rows.iter().enumerate() {
            let mut cells: Vec<ed_html::Cell> = Vec::new();
            let mut column = 0;
            for (c, cell) in row.cells.iter().enumerate() {
                let span = cell.span.max(1) as usize;
                let at = column;
                column += span;
                if cell.v_merge == Some(VMerge::Continue)
                    && let Some((r0, c0)) = began.get(&at).copied()
                {
                    let first: &mut ed_html::Cell = &mut out.rows[r0].cells[c0];
                    first.rows = r - r0 + 1;
                    if let Some(l) = look.cells.get(r).and_then(|l| l.get(c)) {
                        first.lines[3] = l.edges[2].map(line_of);
                    }
                    continue;
                }
                began.remove(&at);
                if cell.v_merge == Some(VMerge::Restart) {
                    began.insert(at, (r, cells.len()));
                }
                let l = look.cells.get(r).and_then(|l| l.get(c));
                let under = l.and_then(|l| look.under.get(l.under));
                let under = under.map(|u| (&u.chars, u.ink));
                let mut blocks = Vec::new();
                for id in &cell.blocks {
                    match all.get(id) {
                        Some(Block::Paragraph(p)) => blocks.push(Out::Para(self.para(p, under))),
                        Some(Block::Table(t)) => blocks.push(Out::Table(self.table(t, all))),
                        _ => {}
                    }
                }
                let mut new = ed_html::Cell {
                    column: at,
                    columns: span,
                    rows: 1,
                    width: cell.width,
                    blocks,
                    ..ed_html::Cell::default()
                };
                if let Some(l) = l {
                    let [top, right, bottom, left] = l.edges;
                    new.lines = [left, right, top, bottom].map(|e| e.map(line_of));
                    let [top, right, bottom, left] = l.pad;
                    new.padding = [left, right, top, bottom].map(|p| Some(twips(p)));
                    new.fill = l.fill;
                    new.upright = Some(match l.v_align {
                        VAlign::Top => Upright::Top,
                        VAlign::Middle => Upright::Middle,
                        VAlign::Bottom => Upright::Bottom,
                    });
                }
                cells.push(new);
            }
            out.rows.push(OutRow {
                height: look.rows.get(r).and_then(|l| l.height).map(|h| twips(h.0)),
                header: r < look.headers,
                cells,
            });
        }
        out
    }
}

fn line_of(e: super::look::Edge) -> Line {
    Line {
        kind: if e.double {
            LineKind::Double
        } else {
            LineKind::Solid
        },
        // Pixels to eighths of a point; half a point is 0.67 pixels.
        width: ((e.width * 6.0) as u32).clamp(2, 96),
        color: Some(e.color).filter(|c| *c != 0),
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::editor as text;
    use super::*;
    use ed_html::{Kind, read, unwrap, wrap, write};
    use ed_model::doc::{Highlight, Pos, Underline};

    type Ed = DocEditor<ed_text::FakeShaper>;

    fn office(name: &str) -> Content {
        let data = concat!(env!("CARGO_MANIFEST_DIR"), "/../html/tests/data/");
        let bytes = std::fs::read(format!("{data}{name}")).unwrap();
        read(&unwrap(&bytes).unwrap(), &mut |_| None)
    }

    fn page(html: &str) -> Content {
        read(html, &mut |_| Some(b"\x89PNG\r\n\x1a\nrest".to_vec()))
    }

    fn words(e: &Ed) -> Vec<String> {
        let paragraph = |b: &BlockId| e.doc().paragraph(*b).map(|p| p.text.text.clone());
        let all = e.doc().body().iter();
        all.map(|b| paragraph(b).unwrap_or_else(|| "[table]".into()))
            .collect()
    }

    /// The look of `word`, with all that styles say.
    fn look(e: &Ed, word: &str) -> ed_model::doc::EffectiveChar {
        let doc = e.doc();
        for p in doc.body().iter().filter_map(|b| doc.paragraph(*b)) {
            if let Some(at) = p.text.text.find(word) {
                let f = p.text.format_at(at).unwrap();
                return doc.effective_char(&doc.resolve_char(&p.format, f));
            }
        }
        panic!("no {word}")
    }

    #[test]
    fn text_of_word_keeps_its_look() {
        let mut e: Ed = text(&["before", "after"]);
        let clean = e.doc().clone();
        let first = e.doc().body()[0];
        e.select_range(Pos::new(first, 6), Pos::new(first, 6));
        assert!(e.paste_content(&office("word.html"), PasteLook::Theirs));
        let all = words(&e);
        assert_eq!(all[0], "beforeHeading of the text");
        assert_eq!(all[1], "Plain bold italic red marked small नेपाली शब्द link");
        assert_eq!(
            &all[2..9],
            ["One", "Two", "Inner", "Three", "Dot", "Right side", "End"]
        );
        assert_eq!(
            (all[9].as_str(), all.last().unwrap().as_str()),
            ("[table]", "after")
        );
        assert!(look(&e, "bold").bold && !look(&e, "Plain").bold);
        assert!(look(&e, "italic").italic);
        assert_eq!(look(&e, "red").color, Some(0xFF0000));
        assert_eq!(look(&e, "marked").highlight, Highlight::Yellow.rgb());
        let small = look(&e, "small");
        assert_eq!(
            (small.size, small.font.as_str(), small.underline),
            (16, "Georgia", Underline::Single)
        );
        let link = look(&e, "link").link.unwrap();
        assert_eq!(link.url.as_deref(), Some("https://example.com/a?b=1&c=2"));
        // The items count in one list. In that file Word has the inner one
        // as number 3 of the same level, only further in.
        let doc = e.doc();
        let item = |i: usize| {
            let f = &doc.paragraph(doc.body()[i]).unwrap().format;
            (f.list.filter(|l| *l != 0), f.list_level.unwrap_or(0))
        };
        assert!(item(2).0.is_some());
        assert_eq!([item(3), item(5)], [item(2), item(2)]);
        assert_eq!(item(4), item(2));
        let inner = &doc.paragraph(doc.body()[4]).unwrap().format;
        assert_eq!(inner.indent_left, Some(1080));
        assert_ne!(item(6).0, item(2).0);
        let table = doc.table(doc.body()[9]).unwrap();
        assert_eq!(
            table.rows.iter().map(|r| r.cells.len()).collect::<Vec<_>>(),
            [2, 3, 3]
        );
        assert_eq!(table.rows[2].cells[2].v_merge, Some(VMerge::Continue));
        // The lines go around all of a merged cell.
        let look = TableLook::of(doc, table);
        let edges = |r: usize| look.cells[r][2].edges.map(|e| e.is_some());
        assert!(
            edges(1)[1] && edges(2)[1] && edges(2)[2],
            "{:?} {:?}",
            edges(1),
            edges(2)
        );
        assert_eq!(table.rows[0].cells[0].span, 2);
        // All of it is one step.
        e.undo();
        assert_eq!(*e.doc(), clean);
        e.redo();
        assert_eq!(words(&e), all);
    }

    #[test]
    fn text_can_take_the_look_of_the_place() {
        let mut e: Ed = text(&["before"]);
        let first = e.doc().body()[0];
        let own = look(&e, "before");
        e.select_range(Pos::new(first, 6), Pos::new(first, 6));
        e.paste_content(&office("word.html"), PasteLook::Ours);
        let small = look(&e, "small");
        assert_eq!((small.size, &small.font), (own.size, &own.font));
        assert_eq!(look(&e, "red").color, own.color);
        assert!(look(&e, "bold").bold);
        assert!(look(&e, "link").link.is_some());
    }

    #[test]
    fn a_word_of_a_page_goes_into_the_line() {
        let mut e: Ed = text(&["ab"]);
        let first = e.doc().body()[0];
        e.select_range(Pos::new(first, 1), Pos::new(first, 1));
        e.paste_content(&page("<b>x</b>"), PasteLook::Theirs);
        assert_eq!(words(&e), ["axb"]);
        assert!(look(&e, "x").bold && !look(&e, "b").bold);
        e.type_text("y");
        assert_eq!(words(&e), ["axyb"]);
    }

    #[test]
    fn pictures_come_with_their_size() {
        let mut e: Ed = text(&["ab"]);
        e.paste_content(
            &page("<p>a<img src=x width=40 height=20></p>"),
            PasteLook::Theirs,
        );
        assert_eq!(e.doc().media.len(), 1);
        let p = e.doc().paragraph(e.doc().body()[0]).unwrap();
        let Inline::Image(i) = &p.text.objects[0] else {
            panic!()
        };
        assert_eq!((i.width, i.height), (381_000, 190_500));
        assert!(e.doc().media.contains_key(&i.media));
    }

    #[test]
    fn a_table_in_a_cell_becomes_lines() {
        let mut e: Ed = text(&["ab"]);
        e.paste_content(&page("<table><tr><td>a<td>b</table>"), PasteLook::Theirs);
        let table = e
            .doc()
            .body()
            .iter()
            .find_map(|b| e.doc().table(*b))
            .unwrap();
        let cell = table.rows[0].cells[0].blocks[0];
        e.select_range(Pos::new(cell, 1), Pos::new(cell, 1));
        e.paste_content(
            &page("<table><tr><td>c<td>d<tr><td>e</table>"),
            PasteLook::Theirs,
        );
        let table = e
            .doc()
            .body()
            .iter()
            .find_map(|b| e.doc().table(*b))
            .unwrap();
        let blocks = &table.rows[0].cells[0].blocks;
        let texts: Vec<_> = blocks
            .iter()
            .map(|b| e.doc().paragraph(*b).unwrap().text.text.clone())
            .collect();
        assert_eq!(texts[0], "ac\td");
        assert!(texts[1].starts_with('e'), "{texts:?}");
    }

    /// What is copied here and pasted from the HTML that others get is the
    /// same again.
    #[test]
    fn what_goes_out_comes_back() {
        let mut e: Ed = text(&["x"]);
        e.paste_content(&office("word.html"), PasteLook::Theirs);
        let before = words(&e);
        e.select_all();
        let content = e.content_of(&e.copy().unwrap());
        assert!(!content.open || content.blocks.len() > 1);
        let html = write(&content, Kind::Text, &mut |_, _| None);
        let back = read(&unwrap(&wrap(&html)).unwrap(), &mut |_| None);
        let mut other: Ed = text(&["y"]);
        other.select_all();
        other.paste_content(&back, PasteLook::Theirs);
        let after = words(&other);
        assert_eq!(after[..10], before[..10]);
        for word in [
            "Heading",
            "Plain",
            "bold",
            "italic",
            "red",
            "marked",
            "small",
            "नेपाली",
        ] {
            let (a, b) = (look(&e, word), look(&other, word));
            assert_eq!(
                (b.bold, b.italic, b.color, b.highlight),
                (a.bold, a.italic, a.color, a.highlight),
                "{word}"
            );
            assert_eq!(
                (b.size, b.font, b.underline),
                (a.size, a.font, a.underline),
                "{word}"
            );
        }
    }

    proptest::proptest! {
        #[test]
        fn no_page_breaks_the_document(parts in proptest::collection::vec(proptest::sample::select(vec![
            "<table>", "<tr>", "<td colspan=3>", "<td rowspan=2>", "</table>", "<p>", "</p>", "<ul>", "</ul>",
            "<ol>", "<li>", "<b>", "a", " ", "<br>", "<h1>", "</h1>", "<img src=x>", "\u{905}", "<a href='http://a'>", "</a>",
        ]), 0..40), at in 0usize..6) {
            let mut e: Ed = text(&["abc", "de"]);
            let clean = e.doc().clone();
            let first = e.doc().body()[0];
            e.select_range(Pos::new(first, at.min(3)), Pos::new(first, 3));
            let content = page(&parts.concat());
            for look in [PasteLook::Theirs, PasteLook::Ours] {
                if e.paste_content(&content, look) {
                    e.display_list();
                    e.undo();
                }
                proptest::prop_assert_eq!(e.doc(), &clean);
            }
        }
    }
}
