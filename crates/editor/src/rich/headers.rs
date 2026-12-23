//! Going from header to header, which pages have their own, and page numbers.

use ed_model::doc::{
    Align, Block, BlockId, BoxId, Container, Doc, DocError, Fragment, HeaderKind, HeaderPages,
    HeaderPlace, Inline, PageField, PageNumbers, PageSetup, ParaFormat, Paragraph, Pos, RichText,
    Section, Twips,
};
use ed_model::doc_ops::DocOp;
use ed_text::Shaper;

use super::core::Core;
use super::edit::Plan;
use super::{DocEditor, EdOp, Selection};

/// How a page number is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumberLook {
    /// 1
    Plain,
    /// - 1 -
    Dashes,
    /// Page 1
    Page,
    /// Page 1 of 5
    OfTotal,
    /// 1 / 5
    Slash,
}

impl NumberLook {
    pub const ALL: [NumberLook; 5] = [
        NumberLook::Plain,
        NumberLook::Dashes,
        NumberLook::Page,
        NumberLook::OfTotal,
        NumberLook::Slash,
    ];

    /// What stands before, between and after the number and the count.
    fn words(self) -> [&'static str; 3] {
        match self {
            NumberLook::Plain => ["", "", ""],
            NumberLook::Dashes => ["- ", "", " -"],
            NumberLook::Page => ["Page ", "", ""],
            NumberLook::OfTotal => ["Page ", " of ", ""],
            NumberLook::Slash => ["", " / ", ""],
        }
    }

    fn text(self) -> RichText {
        let format = Default::default;
        let [before, between, after] = self.words();
        let mut text = RichText::plain(before, format());
        text.push_object(PageField::Page.inline(), format());
        if !between.is_empty() {
            text.push_str(between, format());
            text.push_object(PageField::PageCount.inline(), format());
        }
        text.push_str(after, format());
        text
    }

    /// The look of a paragraph that is a page number and nothing else.
    fn of(p: &Paragraph) -> Option<Self> {
        let fields: Vec<_> = p.text.objects.iter().map(Inline::page_field).collect();
        Self::ALL.into_iter().find(|look| {
            let [before, between, after] = look.words();
            let mark = ed_model::doc::OBJECT;
            let (text, wanted) = match between {
                "" => (
                    format!("{before}{mark}{after}"),
                    &[Some(PageField::Page)][..],
                ),
                _ => (
                    format!("{before}{mark}{between}{mark}{after}"),
                    &[Some(PageField::Page), Some(PageField::PageCount)][..],
                ),
            };
            p.text.text == text && fields == wanted
        })
    }
}

/// The header or footer being edited, for the tab with its options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeaderLook {
    pub kind: HeaderKind,
    /// The pages of the section it is for.
    pub pages: HeaderPages,
    /// The section, from 1, where the document has several.
    pub section: Option<usize>,
    /// It is the one of the section before; `None` for the first section.
    pub linked: Option<bool>,
    pub first_page: bool,
    pub even_and_odd: bool,
    /// Header from the top of the paper and footer from its bottom.
    pub distance: [Twips; 2],
}

/// A page number on its own line, for the list that offers them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NumberPlace {
    pub kind: HeaderKind,
    pub align: Align,
    pub look: NumberLook,
}

/// The paragraphs of a header that are nothing but a page number.
fn numbers(doc: &Doc, place: HeaderPlace) -> Vec<BlockId> {
    let blocks = doc.children(Container::Header(place)).unwrap_or_default();
    let is_number = |b: &&BlockId| doc.paragraph(**b).and_then(NumberLook::of).is_some();
    blocks.iter().filter(is_number).copied().collect()
}

/// Copies of blocks with ids of their own, and operations for the text of
/// the shapes in them.
fn copies(
    doc: &mut Doc,
    ids: &[BlockId],
    out: &mut Vec<(BlockId, Block)>,
    boxes: &mut Vec<DocOp>,
) -> Vec<BlockId> {
    let mut top = Vec::new();
    for id in ids {
        let Some(mut block) = doc.block(*id).cloned() else {
            continue;
        };
        match &mut block {
            Block::Table(t) => {
                for cell in t.rows.iter_mut().flat_map(|r| &mut r.cells) {
                    cell.id = doc.new_cell_id();
                    cell.blocks = copies(doc, &cell.blocks, out, boxes);
                }
            }
            Block::Paragraph(p) => {
                for o in &mut p.text.objects {
                    if let Inline::Shape(s) = o
                        && let Some((id, op)) = s.text.and_then(|id: BoxId| doc.copy_box(id))
                    {
                        s.text = Some(id);
                        boxes.push(op);
                    }
                }
            }
            Block::Opaque(_) => {}
        }
        let new = doc.new_block_id();
        top.push(new);
        out.push((new, block));
    }
    top
}

impl<S: Shaper> Core<S> {
    /// What the header or footer of a page is called while it is edited.
    pub(crate) fn header_label(&self, page: usize, kind: HeaderKind) -> String {
        let mut label = String::from(match kind {
            HeaderKind::Header => "Header",
            HeaderKind::Footer => "Footer",
        });
        let own = self.header_place(page, kind);
        label += match own.pages {
            HeaderPages::First => " of the first page",
            HeaderPages::Even => " of even pages",
            HeaderPages::Default if self.doc.page.even_and_odd => " of odd pages",
            HeaderPages::Default => "",
        };
        let parts = self.body_parts();
        if parts.len() > 1 {
            let nth = parts.iter().filter(|p| p.paper.first <= page).count();
            label += &format!(", section {nth}");
            let shown = self.header_at(page, kind);
            if nth > 1 && shown.is_some_and(|s| s.section != own.section) {
                label += ", same as previous";
            }
        }
        label
    }
}

impl<S: Shaper> DocEditor<S> {
    /// The header being edited and its page.
    fn header_here(&self) -> Option<(usize, HeaderPlace)> {
        let editing = self.core.editing?;
        Some((editing.page, editing.header()?))
    }

    /// What the options of the open header or footer are.
    pub fn header_look(&self) -> Option<HeaderLook> {
        let (page, place) = self.header_here()?;
        let core = &self.core;
        let own = core.header_place(page, place.kind);
        let parts = core.body_parts();
        let nth = parts.iter().rposition(|p| p.paper.first <= page)?;
        let setup = core.doc.section_page(own.section)?;
        Some(HeaderLook {
            kind: place.kind,
            pages: place.pages,
            section: (parts.len() > 1).then_some(nth + 1),
            linked: (nth > 0).then_some(own.section != place.section),
            first_page: setup.first_page,
            even_and_odd: core.doc.page.even_and_odd,
            distance: [setup.header, setup.footer],
        })
    }

    /// Changes the page setup of the section whose header is open; without
    /// one, of the caret's section. The header that the page has then is
    /// open afterwards.
    fn change_header_page(&mut self, change: impl Fn(&PageSetup) -> PageSetup) {
        let here = self.header_here();
        let section = match here {
            Some((page, place)) => self.core.header_place(page, place.kind).section,
            None => match self.core.doc.section_of(self.core.sel.head.block) {
                Some(section) => section,
                None => return,
            },
        };
        let doc = &self.core.doc;
        let Some(old) = doc.section_page(section) else {
            return;
        };
        let new = change(old);
        if new == *old {
            return;
        }
        let ops: Vec<_> = doc.set_section_page(section, new).into_iter().collect();
        self.change_headers("Header options", ops);
    }

    /// Applies `ops`, none of which takes the open header away, and opens
    /// the header that its page has then.
    fn change_headers(&mut self, label: &str, ops: Vec<DocOp>) {
        let here = self.header_here();
        if self.apply_ops(label, ops).is_ok()
            && let Some((page, place)) = here
            && self.core.header_at(page, place.kind) != Some(place)
        {
            let steps = self.history.steps();
            self.edit_header(page, place.kind);
            // A header made for that page is part of the same step.
            if self.history.steps() > steps {
                self.history.join_steps(steps - 1, label);
                self.made_header = None;
            }
            self.core.reveal();
        }
    }

    /// The first page of the section has a header and footer of its own.
    pub fn set_first_page_header(&mut self, on: bool) {
        self.change_header_page(|p| PageSetup {
            first_page: on,
            ..*p
        });
    }

    /// How page numbers are written in the section whose header is open, or
    /// that the caret is in, and the number of its first page if it does not
    /// go on from the section before.
    pub fn page_numbering(&self) -> (PageNumbers, Option<u32>) {
        let here = self.header_here();
        let section = match here {
            Some((page, place)) => Some(self.core.header_place(page, place.kind).section),
            None => self.core.doc.section_of(self.core.sel.head.block),
        };
        let page = section.and_then(|s| self.core.doc.section_page(s));
        page.map_or_else(Default::default, |p| (p.number_format, p.first_number))
    }

    /// See [`Self::page_numbering`].
    pub fn set_page_numbering(&mut self, look: PageNumbers, first: Option<u32>) {
        self.change_header_page(|p| PageSetup {
            number_format: look,
            first_number: first,
            ..*p
        });
    }

    /// Pages with even numbers have headers and footers of their own, in the
    /// whole document.
    pub fn set_even_and_odd(&mut self, on: bool) {
        let page = PageSetup {
            even_and_odd: on,
            ..self.core.doc.page
        };
        if page != self.core.doc.page {
            self.change_headers("Header options", vec![DocOp::SetPage(page)]);
        }
    }

    /// How far a header is from the top of the paper, or a footer from its
    /// bottom.
    pub fn set_header_distance(&mut self, kind: HeaderKind, distance: Twips) {
        self.change_header_page(|p| match kind {
            HeaderKind::Header => PageSetup {
                header: distance,
                ..*p
            },
            HeaderKind::Footer => PageSetup {
                footer: distance,
                ..*p
            },
        });
    }

    /// Whether the open header is that of the section before it. One that
    /// is not any more starts as a copy.
    pub fn link_header(&mut self, on: bool) {
        let linked = self.header_look().and_then(|l| l.linked);
        let Some((page, place)) = self.header_here() else {
            return;
        };
        if linked != Some(!on) {
            return;
        }
        let own = self.core.header_place(page, place.kind);
        let head = self.core.sel.head;
        let doc = &mut self.core.doc;
        let from = doc.children(Container::Header(place));
        let from = from.unwrap_or_default().to_vec();
        // The caret stays at the same letter.
        let same = |blocks: &[BlockId]| {
            let nth = from.iter().position(|b| *b == head.block);
            let there = nth.and_then(|n| blocks.get(n));
            there.map(|b| Pos::new(*b, head.offset))
        };
        let after;
        let ops = if on {
            let sections = doc.sections();
            let nth = sections.iter().position(|s| *s == own.section);
            let shown = nth
                .and_then(|n| sections.get(n.checked_sub(1)?))
                .and_then(|s| doc.header_for(*s, own.kind, own.pages))
                .and_then(|p| doc.children(Container::Header(p)));
            after = same(shown.unwrap_or_default());
            doc.remove_header(own)
        } else {
            let mut blocks = Fragment::default();
            let mut ops = Vec::new();
            blocks.top = copies(doc, &from, &mut blocks.blocks, &mut ops);
            if blocks.top.is_empty() {
                let id = doc.new_block_id();
                blocks.top.push(id);
                let empty = Block::Paragraph(Paragraph::default());
                blocks.blocks.push((id, empty));
            }
            after = same(&blocks.top);
            ops.splice(0..0, doc.set_header(own, blocks));
            ops
        };
        self.apply_outside("Link to previous", ops);
        self.edit_header(page, place.kind);
        if let Some(head) = after {
            let head = self.core.valid(head);
            self.core.sel = Selection { anchor: head, head };
        }
        self.core.reveal();
    }

    /// Applies operations that may take the open header away, from the text
    /// of the page. Undo goes back to where the selection is now.
    fn apply_outside(&mut self, label: &str, ops: Vec<DocOp>) {
        if self.check_protection().is_err() {
            return;
        }
        let before = self.core.sel;
        let outside = match self.core.editing {
            Some(_) => self.core.body_sel,
            None => before,
        };
        self.core.composition = None;
        self.history.end_merge();
        let done = self.history.transact(&mut self.core, label, |tx| {
            tx.apply(&EdOp::Select(before))?;
            tx.apply(&EdOp::Select(outside))?;
            for op in ops {
                tx.apply(&EdOp::Doc(Box::new(op)))?;
            }
            Ok::<_, DocError>(())
        });
        self.changes += u64::from(done.is_ok());
        self.history.end_merge();
        self.core.pending = None;
        self.core.sync();
        self.core.repair_positions();
    }

    /// Goes from the open header to the next that differs, or to the one
    /// before. False when there is none.
    pub fn next_header(&mut self, forward: bool) -> bool {
        let Some((page, place)) = self.header_here() else {
            return false;
        };
        let to = self.header_beside(page, place.kind, forward);
        if let Some(to) = to {
            self.edit_header(to, place.kind);
            self.core.reveal();
        }
        to.is_some()
    }

    fn header_beside(&self, page: usize, kind: HeaderKind, forward: bool) -> Option<usize> {
        let core = &self.core;
        let own = |p: usize| core.header_place(p, kind);
        let total = core.pages_total();
        // The first three pages of a section have all its headers.
        let mut stops: Vec<usize> = Vec::new();
        for part in core.body_parts() {
            for p in (part.paper.first..total).take(3) {
                if !stops.iter().any(|s| own(*s) == own(p)) {
                    stops.push(p);
                }
            }
        }
        let at = stops.iter().position(|s| own(*s) == own(page))?;
        let to = if forward { at + 1 } else { at.checked_sub(1)? };
        stops.get(to).copied()
    }

    /// Whether [`Self::next_header`] has somewhere to go, back and forward.
    pub fn headers_beside(&self) -> [bool; 2] {
        let Some((page, place)) = self.header_here() else {
            return [false; 2];
        };
        [false, true].map(|f| self.header_beside(page, place.kind, f).is_some())
    }

    /// Puts a page number on a line of its own on every page of the
    /// section, or changes the one that is there. The first page has none
    /// if it has a header of its own.
    pub fn number_pages(&mut self, number: NumberPlace) {
        let page = match self.header_here() {
            Some((page, _)) => page,
            None => self.page_info().0 - 1,
        };
        let section = self.core.header_place(page, number.kind).section;
        let doc = &mut self.core.doc;
        let mut pages = vec![HeaderPages::Default];
        if doc.page.even_and_odd {
            pages.push(HeaderPages::Even);
        }
        let first = doc.sections().first().copied().unwrap_or(Section::Last);
        let mut ops = Vec::new();
        for pages in pages {
            // The one on the page, which may be an earlier section's.
            let place = doc
                .header_for(section, number.kind, pages)
                .unwrap_or(HeaderPlace::new(first, number.kind, pages));
            let parent = Container::Header(place);
            let there = doc.children(parent).unwrap_or_default().to_vec();
            let empty = |b: &BlockId| doc.paragraph(*b).is_some_and(|p| p.text.is_empty());
            let old = match numbers(doc, place).first() {
                Some(old) => Some(*old),
                None if there.len() == 1 => there.first().copied().filter(empty),
                None => None,
            };
            let mut format = old
                .and_then(|b| doc.paragraph(b))
                .map_or_else(ParaFormat::default, |p| p.format.clone());
            format.align = Some(number.align.clone());
            let text = number.look.text();
            if let Some(old) = old {
                let len = doc.paragraph(old).map_or(0, |p| p.text.len());
                let at = Pos::new(old, 0);
                if len > 0 {
                    ops.push(DocOp::DeleteText { at, len });
                }
                ops.push(DocOp::InsertText { at, text });
                ops.push(DocOp::SetParaFormat { block: old, format });
                continue;
            }
            let after = match number.kind {
                HeaderKind::Header => None,
                HeaderKind::Footer => there.last().copied(),
            };
            let id = doc.new_block_id();
            let paragraph = Paragraph { text, format };
            ops.push(DocOp::insert_paragraph(parent, after, id, paragraph));
        }
        let _ = self.apply_ops("Page numbers", ops);
    }

    /// Whether the document has lines with nothing but a page number.
    pub fn has_page_numbers(&self) -> bool {
        let doc = &self.core.doc;
        doc.headers().iter().any(|p| !numbers(doc, *p).is_empty())
    }

    /// Takes away every such line in headers and footers.
    pub fn remove_page_numbers(&mut self) {
        let kind = self.header_here();
        let doc = &self.core.doc;
        let ops = doc.headers().into_iter().flat_map(|p| numbers(doc, p));
        let ops = ops.map(|first| DocOp::DeleteBlocks { first, count: 1 });
        let ops: Vec<_> = ops.collect();
        self.apply_outside("Remove page numbers", ops);
        if let Some((page, place)) = kind {
            self.edit_header(page, place.kind);
        }
    }

    /// An empty page at the caret, which is on it afterwards.
    pub fn blank_page(&mut self) {
        if self.core.story != Container::Body {
            return;
        }
        self.history.end_merge();
        let (a, b) = self.core.ordered();
        let mut ops = self.core.delete_range(a, b);
        let format = self.core.typing_format(a);
        let format = self.core.fresh(&format);
        let blank = self.core.doc.new_block_id();
        let rest = self.core.doc.new_block_id();
        for id in [rest, blank] {
            ops.extend(self.core.split_ops(a, id, None));
        }
        let head = Pos::new(blank, 0);
        let page = RichText::plain(&ed_model::doc::PAGE_BREAK.to_string(), format);
        for at in [a, head] {
            let text = page.clone();
            ops.push(DocOp::InsertText { at, text });
        }
        let after = Selection { anchor: head, head };
        let _ = self.run("Blank page", None, Plan::new(ops, after));
        self.history.end_merge();
    }
}

#[cfg(test)]
mod tests {
    use super::super::header_tests::{doc, editor, printed};
    use super::*;
    use ed_model::doc::SectionStart;
    use ed_render::{Glyph, Item};

    type Ed = DocEditor<ed_text::FakeShaper>;

    /// The lines printed on each page that are not text of the body.
    fn others(e: &mut Ed) -> Vec<Vec<String>> {
        e.lay_out_all();
        let pages = printed(e).into_iter();
        let mine = |l: (i32, String)| Some(l.1).filter(|t| !t.starts_with("Body"));
        pages
            .map(|p| p.into_iter().filter_map(mine).collect())
            .collect()
    }

    /// Two sections of three pages each, the caret in the second.
    fn two_sections() -> Ed {
        let mut e = editor(doc(220));
        let middle = e.doc().body()[110];
        e.select_range(Pos::new(middle, 0), Pos::new(middle, 0));
        assert!(e.insert_section_break(SectionStart::NextPage));
        e.lay_out_all();
        e
    }

    #[test]
    fn a_page_number_is_on_every_page_and_changes_its_look() {
        let mut e = editor(doc(120));
        let before = e.doc().clone();
        let place = |align, look| NumberPlace {
            kind: HeaderKind::Footer,
            align,
            look,
        };
        assert!(!e.has_page_numbers());
        e.number_pages(place(Align::Center, NumberLook::Plain));
        assert!(e.has_page_numbers());
        let total = e.page_list().len();
        assert!(total > 2);
        for (i, page) in others(&mut e).iter().enumerate() {
            assert_eq!(*page, [format!("{}", i + 1)]);
        }
        // Another one takes its place instead of coming below it.
        e.number_pages(place(Align::Right, NumberLook::Slash));
        assert_eq!(
            others(&mut e)[1].concat().len(),
            format!("2 / {total}").len()
        );
        let footer = e.doc().headers()[0];
        let blocks = e
            .doc()
            .children(Container::Header(footer))
            .unwrap()
            .to_vec();
        assert_eq!(blocks.len(), 1);
        let p = e.doc().paragraph(blocks[0]).unwrap();
        assert_eq!(p.format.align, Some(Align::Right));
        e.remove_page_numbers();
        assert!(!e.has_page_numbers() && e.doc().headers().is_empty());
        for _ in 0..3 {
            e.undo();
        }
        assert_eq!(*e.doc(), before);
    }

    #[test]
    fn a_page_number_leaves_the_text_of_the_header_alone() {
        let mut e = editor(doc(3));
        e.open_header(HeaderKind::Header);
        e.type_text("प्रतिवेदन");
        e.number_pages(NumberPlace {
            kind: HeaderKind::Header,
            align: Align::Left,
            look: NumberLook::Page,
        });
        e.close_header();
        let place = e.doc().headers()[0];
        let blocks = e.doc().children(Container::Header(place)).unwrap();
        let text = |b: &BlockId| e.doc().paragraph(*b).unwrap().text.text.clone();
        let texts: Vec<_> = blocks.iter().map(text).collect();
        assert_eq!(texts, ["Page \u{FFFC}", "प्रतिवेदन"]);
    }

    #[test]
    fn a_section_shows_the_header_before_it_until_it_gets_its_own() {
        let mut e = two_sections();
        e.open_header(HeaderKind::Header);
        // Written in the second section, as in Word for all of them.
        e.type_text("Both");
        let look = e.header_look().unwrap();
        assert_eq!((look.section, look.linked), (Some(2), Some(true)));
        assert!(others(&mut e).iter().all(|p| *p == ["Both"]));
        e.link_header(false);
        assert_eq!(e.header_look().unwrap().linked, Some(false));
        // The caret is still behind "Both".
        e.type_text("!");
        let pages = others(&mut e);
        assert_eq!(pages.first().unwrap(), &["Both"]);
        assert_eq!(pages.last().unwrap(), &["Both!"]);
        e.link_header(true);
        assert_eq!(e.header_open(), Some(HeaderKind::Header));
        assert!(others(&mut e).iter().all(|p| *p == ["Both"]));
        // Undo gives it back and stays in it.
        e.undo();
        assert_eq!(e.header_open(), Some(HeaderKind::Header));
        assert_eq!(e.header_look().unwrap().linked, Some(false));
        assert_eq!(others(&mut e).last().unwrap(), &["Both!"]);
        e.type_text("?");
        assert_eq!(others(&mut e).last().unwrap(), &["Both!?"]);
        e.undo();
        e.redo();
        assert_eq!(others(&mut e).last().unwrap(), &["Both!?"]);
    }

    #[test]
    fn the_next_header_is_scrolled_into_view() {
        let mut e = editor(doc(400));
        let middle = e.doc().body()[300];
        e.select_range(Pos::new(middle, 0), Pos::new(middle, 0));
        assert!(e.insert_section_break(SectionStart::NextPage));
        let doc = e.doc().clone();
        // Opened again, only the first pages are laid out.
        let mut e = DocEditor::new(ed_text::FakeShaper, doc);
        e.set_viewport(600.0);
        e.open_header(HeaderKind::Header);
        assert!(e.next_header(true));
        assert_eq!(e.header_look().unwrap().section, Some(2));
        let (_, y, h) = e.core.caret(e.core.sel.head, false);
        let y = y - e.core.view_top();
        assert!(y >= 0.0 && y + h as f64 <= 600.0, "{y}");
    }

    #[test]
    fn next_and_previous_go_to_the_headers_that_differ() {
        let mut e = two_sections();
        e.set_even_and_odd(true);
        let first = e.doc().body()[0];
        e.select_range(Pos::new(first, 0), Pos::new(first, 0));
        e.set_first_page_header(true);
        e.open_header(HeaderKind::Footer);
        assert_eq!(e.header_look().unwrap().pages, HeaderPages::First);
        assert_eq!(e.headers_beside(), [false, true]);
        let mut seen = vec![];
        while e.next_header(true) {
            let look = e.header_look().unwrap();
            seen.push((look.section.unwrap(), look.pages));
        }
        seen.sort();
        use HeaderPages::{Default as Odd, Even};
        assert_eq!(seen, [(1, Odd), (1, Even), (2, Odd), (2, Even)]);
        assert_eq!(e.headers_beside(), [true, false]);
    }

    #[test]
    fn a_section_writes_its_numbers_in_its_own_way() {
        let mut e = editor(doc(120));
        let b = e.doc().body()[60];
        e.select_range(Pos::new(b, 0), Pos::new(b, 0));
        assert!(e.insert_section_break(SectionStart::NextPage));
        e.number_pages(NumberPlace {
            kind: HeaderKind::Footer,
            align: Align::Left,
            look: NumberLook::OfTotal,
        });
        let first = Pos::new(e.doc().body()[0], 0);
        e.select_range(first, first);
        e.set_page_numbering(PageNumbers::LowerRoman, None);
        assert_eq!(e.page_numbering(), (PageNumbers::LowerRoman, None));
        e.select_range(Pos::new(b, 0), Pos::new(b, 0));
        e.set_page_numbering(PageNumbers::Devanagari, Some(8));
        // The lowest line of every page, its letters from left to right.
        let last = |e: &mut Ed| -> Vec<String> {
            e.lay_out_all();
            let pages = e.page_list();
            let line = |p| {
                let mut all: Vec<(i32, i32, char)> = Vec::new();
                for item in &e.print_page(p).items {
                    if let Item::Glyphs { origin, glyphs, .. } = item {
                        let y = origin.y.round() as i32;
                        let letter = |g: &Glyph| {
                            let x = ((origin.x + g.x) * 10.0) as i32;
                            Some((y, x, char::from_u32(g.id)?))
                        };
                        all.extend(glyphs.iter().filter_map(letter));
                    }
                }
                let low = all.iter().map(|l| l.0).max().unwrap();
                all.retain(|l| l.0 == low);
                all.sort();
                all.iter().map(|l| l.2).collect()
            };
            pages.iter().map(line).collect()
        };
        let all = last(&mut e);
        let n = all.len();
        assert!(n >= 4);
        assert_eq!(
            all[..2],
            [format!("Page i of {n}"), format!("Page ii of {n}")]
        );
        let at = all.iter().position(|t| t.contains('८')).unwrap();
        assert_eq!(all[at], format!("Page ८ of {n}"));
        // A footer that is open shows it, too.
        e.open_header(HeaderKind::Footer);
        e.set_page_numbering(PageNumbers::UpperLetter, Some(3));
        e.close_header();
        assert_eq!(last(&mut e)[at], format!("Page C of {n}"));
    }

    #[test]
    fn options_leave_the_open_footer_in_view() {
        let mut e = editor(doc(120));
        e.set_viewport(500.0);
        e.open_header(HeaderKind::Footer);
        for change in [Ed::set_first_page_header, Ed::set_even_and_odd] {
            for on in [true, false] {
                change(&mut e, on);
                e.display_list();
                let y = e.core.caret(e.core.sel.head, false).1 - e.core.view_top();
                assert!((0.0..500.0).contains(&y), "{on}: {y}");
            }
        }
    }

    #[test]
    fn an_option_and_the_header_it_makes_are_one_step() {
        for (page, pages) in [(0, HeaderPages::First), (1, HeaderPages::Even)] {
            let mut e = editor(doc(120));
            e.open_header(HeaderKind::Footer);
            e.type_text("All");
            e.edit_header(page, HeaderKind::Footer);
            let steps = e.history.steps();
            let made = HeaderPlace::new(Section::Last, HeaderKind::Footer, pages);
            let is_there = |e: &Ed| e.doc().children(Container::Header(made)).is_some();
            match pages {
                HeaderPages::First => e.set_first_page_header(true),
                _ => e.set_even_and_odd(true),
            }
            assert!(is_there(&e));
            assert_eq!(e.history.steps(), steps + 1);
            e.undo();
            let setup = e.doc().page;
            assert!(!is_there(&e) && !setup.first_page && !setup.even_and_odd);
            e.redo();
            let setup = e.doc().page;
            assert!(is_there(&e) && (setup.first_page || setup.even_and_odd));
        }
    }

    #[test]
    fn options_open_the_header_that_the_page_has_then() {
        let mut e = editor(doc(120));
        e.open_header(HeaderKind::Header);
        e.type_text("All");
        e.set_first_page_header(true);
        assert_eq!(e.header_look().unwrap().pages, HeaderPages::First);
        e.type_text("First");
        e.close_header();
        let pages = others(&mut e);
        assert_eq!(pages[0], ["First"]);
        assert!(pages[1..].iter().all(|p| *p == ["All"]));
        // 2 cm from the edge pushes the header down but not the text.
        let top = |e: &mut Ed| printed(e)[1].iter().map(|l| l.0).min().unwrap();
        let was = top(&mut e);
        e.set_header_distance(HeaderKind::Header, 1134);
        let down = top(&mut e) - was;
        // 426 twips are 28.4 px.
        assert!((28..=29).contains(&down), "{down}");
    }

    #[test]
    fn a_blank_page_is_empty_and_has_the_caret() {
        let mut e = editor(doc(2));
        let before = e.doc().clone();
        let id = e.doc().body()[1];
        e.select_range(Pos::new(id, 5), Pos::new(id, 5));
        e.blank_page();
        let pages = printed(&mut e);
        let texts: Vec<_> = pages
            .iter()
            .map(|p| p.iter().map(|l| l.1.trim()).collect::<Vec<_>>())
            .collect();
        assert_eq!(texts, [vec!["Body"], vec![], vec!["0", "Body 1"]]);
        assert_eq!(e.page_info(), (2, 3));
        e.undo();
        assert_eq!(*e.doc(), before);
    }
}
