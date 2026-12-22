//! Paper size, margins, orientation and section breaks.

use ed_model::doc::{Columns, Container, PageSetup, Pos, Section, SectionStart, Twips};
use ed_text::Shaper;

use super::edit::Plan;
use super::{DocEditor, Selection};

/// Undo merge key: a selection put into columns is one step.
const COLUMNS: u64 = 0x636f_6c73;

/// What a change of the page setup is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupScope {
    ThisSection,
    WholeDocument,
}

/// `p` turned: paper and margins go round together, as when a sheet is
/// turned by hand.
fn turned(p: &PageSetup, landscape: bool) -> PageSetup {
    if (p.width > p.height) == landscape {
        return PageSetup { landscape, ..*p };
    }
    let (top, bottom, left, right) = if landscape {
        (p.right, p.left, p.top, p.bottom)
    } else {
        (p.left, p.right, p.bottom, p.top)
    };
    PageSetup {
        width: p.height,
        height: p.width,
        landscape,
        top,
        bottom,
        left: left.abs(),
        right: right.abs(),
        ..*p
    }
}

impl<S: Shaper> DocEditor<S> {
    fn caret_section(&self) -> Section {
        let header = self.core.editing.and_then(|e| e.header());
        if let Some(place) = header {
            return place.section;
        }
        // In a note: the section that refers to it.
        let block = match self.note_open() {
            Some(note) => self
                .core
                .note_refs
                .iter()
                .find(|r| r.0 == note)
                .map(|r| r.1),
            None => Some(self.core.sel.head.block),
        };
        let section = block.and_then(|b| self.core.doc.section_of(b));
        section.unwrap_or(Section::Last)
    }

    pub fn has_sections(&self) -> bool {
        self.core.parts.len() > 1
    }

    /// Page setup of the section the caret is in.
    pub fn page_setup(&self) -> PageSetup {
        let doc = &self.core.doc;
        let page = doc.section_page(self.caret_section()).unwrap_or(&doc.page);
        PageSetup {
            // These are for the whole document.
            even_and_odd: doc.page.even_and_odd,
            background: doc.page.background,
            ..*page
        }
    }

    /// As [`Self::page_setup`] without looking through the text, for a
    /// ribbon that is brought up to date at every key.
    pub fn page_here(&self) -> PageSetup {
        let core = &self.core;
        let doc = &core.doc;
        if core.story != Container::Body {
            return self.page_setup();
        }
        let part = core.item_of(core.sel.head.block).and_then(|i| {
            let k = core.parts.partition_point(|p| p.end <= i);
            core.parts.get(k)
        });
        let page = part.and_then(|p| doc.section_page(p.section));
        *page.unwrap_or(&doc.page)
    }

    /// Changes the page setup as one undo step. Returns false, changing
    /// nothing, when the result is not a page.
    pub fn change_page_setup(
        &mut self,
        scope: SetupScope,
        change: impl Fn(&PageSetup) -> PageSetup,
    ) -> bool {
        let ops = match scope {
            SetupScope::WholeDocument => self.core.doc.set_all_pages(change),
            SetupScope::ThisSection => {
                let old = self.page_setup();
                let new = change(&old);
                if new == old {
                    return true;
                }
                let section = self.caret_section();
                let doc = &self.core.doc;
                let mut ops: Vec<_> = doc.set_section_page(section, new).into_iter().collect();
                if new.even_and_odd != old.even_and_odd && section != Section::Last {
                    let last = PageSetup {
                        even_and_odd: new.even_and_odd,
                        ..doc.page
                    };
                    ops.extend(doc.set_section_page(Section::Last, last));
                }
                ops
            }
        };
        self.apply_ops("Page setup", ops).is_ok()
    }

    /// Paper of this width and height in portrait, kept turned if it is.
    pub fn set_paper(&mut self, scope: SetupScope, width: Twips, height: Twips) -> bool {
        self.change_page_setup(scope, |p| {
            let (width, height) = match p.width > p.height {
                true => (height, width),
                false => (width, height),
            };
            PageSetup {
                width,
                height,
                ..*p
            }
        })
    }

    pub fn set_landscape(&mut self, scope: SetupScope, landscape: bool) -> bool {
        self.change_page_setup(scope, |p| turned(p, landscape))
    }

    /// Top, bottom, left and right margins.
    pub fn set_margins(
        &mut self,
        scope: SetupScope,
        [top, bottom, left, right]: [Twips; 4],
    ) -> bool {
        self.change_page_setup(scope, |p| PageSetup {
            top,
            bottom,
            left,
            right,
            ..*p
        })
    }

    /// Puts the text of the section into columns, or only the selected text,
    /// which becomes a section of its own then.
    pub fn set_columns(&mut self, scope: SetupScope, columns: Columns) -> bool {
        if !columns.is_valid() {
            return false;
        }
        let set = |p: &PageSetup| PageSetup { columns, ..*p };
        let (a, b) = self.core.ordered();
        if scope == SetupScope::WholeDocument || a == b || self.core.story != Container::Body {
            return self.change_page_setup(scope, set);
        }
        self.history.end_merge();
        let done = self.columns_between(a, b, &set);
        self.history.end_merge();
        done
    }

    fn columns_between(&mut self, a: Pos, b: Pos, set: &impl Fn(&PageSetup) -> PageSetup) -> bool {
        let top = |c: &super::core::Core<S>, p: Pos| {
            let i = c.item_of(p.block)?;
            let id = c.items[i].id;
            (id == p.block).then_some((i, c.para_text(id).len()))
        };
        let core = &self.core;
        let (Some((i, _)), Some((j, len))) = (top(core, a), top(core, b)) else {
            // From or to the inside of a table: the section it is in.
            return self.change_page_setup(SetupScope::ThisSection, set);
        };
        let ends = |i: usize| core.doc.section_break(core.items[i].id).is_some();
        // The selection may end at the start of the paragraph after it.
        let end = match b.offset {
            0 if j > i => Some(b).filter(|_| !ends(j - 1)),
            _ if b.offset < len => Some(b),
            _ if ends(j) || j + 1 == core.items.len() => None,
            _ => Some(b),
        };
        let first = a.offset == 0 && (i == 0 || ends(i - 1));
        let mut start = a;
        for (at, begins) in [(end, false), (Some(a).filter(|_| !first), true)] {
            let Some(at) = at else { continue };
            let made = self
                .core
                .doc
                .insert_section_break(at, SectionStart::Continuous);
            let Ok((block, ops)) = made else { return false };
            if begins {
                start = Pos::new(block, 0);
            }
            let after = Selection {
                anchor: start,
                head: start,
            };
            if self
                .run("Columns", Some(COLUMNS), Plan::new(ops, after))
                .is_err()
            {
                return false;
            }
        }
        let doc = &mut self.core.doc;
        let section = doc.section_of(start.block).unwrap_or(Section::Last);
        let page = *doc.section_page(section).unwrap_or(&doc.page);
        let op = doc.set_section_page(section, set(&page));
        let after = Selection {
            anchor: start,
            head: start,
        };
        let plan = Plan::new(op.into_iter().collect(), after);
        self.run("Columns", Some(COLUMNS), plan).is_ok()
    }

    /// Starts a new section at the caret.
    pub fn insert_section_break(&mut self, start: SectionStart) -> bool {
        let at = self.core.ordered().0;
        if self.core.doc.parent(at.block) != Some(Container::Body) {
            return false;
        }
        let Ok((first, ops)) = self.core.doc.insert_section_break(at, start) else {
            return false;
        };
        let head = Pos::new(first, 0);
        let after = Selection { anchor: head, head };
        self.history.end_merge();
        let done = self
            .run("Section break", None, Plan::new(ops, after))
            .is_ok();
        self.history.end_merge();
        done
    }
}

#[cfg(test)]
mod tests {
    use super::super::header_tests::{doc, editor, has, printed};
    use super::*;

    #[test]
    fn paper_orientation_and_margins_move_the_text() {
        let mut e = editor(doc(3));
        let before = e.doc().clone();
        assert!(e.set_paper(SetupScope::ThisSection, 12240, 15840));
        assert_eq!(
            (e.page_list()[0].width, e.page_list()[0].height),
            (816.0, 1056.0)
        );
        assert!(e.set_margins(SetupScope::ThisSection, [720, 1080, 1440, 2160]));
        assert!(e.set_landscape(SetupScope::ThisSection, true));
        assert_eq!(
            (e.page_list()[0].width, e.page_list()[0].height),
            (1056.0, 816.0)
        );
        let p = e.page_setup();
        assert_eq!((p.top, p.bottom, p.left, p.right), (2160, 1440, 720, 1080));
        let first = e.doc().body()[0];
        // 0.5 inch from the left, 1.5 from the top of the paper.
        assert_eq!(e.core.origin(first), (48.0, 20.0 + 144.0));
        assert!(e.set_landscape(SetupScope::ThisSection, false));
        let p = e.page_setup();
        assert_eq!((p.top, p.bottom, p.left, p.right), (720, 1080, 1440, 2160));
        assert!(!e.set_margins(SetupScope::ThisSection, [0, 0, -5, 0]));
        for _ in 0..4 {
            e.undo();
        }
        assert_eq!(*e.doc(), before);
        assert_eq!(e.page_list()[0].width, 11906.0 / 15.0);
    }

    #[test]
    fn a_section_break_lets_one_page_lie_on_its_side() {
        let mut e = editor(doc(6));
        let before = e.doc().clone();
        for i in [2, 4] {
            let b = e.doc().body()[i];
            e.select_range(Pos::new(b, 0), Pos::new(b, 0));
            assert!(e.insert_section_break(SectionStart::NextPage));
        }
        assert_eq!(e.page_list().len(), 3);
        // The caret is in the last section; the second gets turned.
        let second = e.doc().body()[2];
        e.select_range(Pos::new(second, 0), Pos::new(second, 0));
        assert!(e.set_landscape(SetupScope::ThisSection, true));
        let wide: Vec<bool> = e.page_list().iter().map(|p| p.width > p.height).collect();
        assert_eq!(wide, [false, true, false]);
        let pages = printed(&mut e);
        assert!(has(&pages[0], "Body 0") && has(&pages[1], "Body 1") && has(&pages[2], "Body 3"));
        while e.undo() {}
        assert_eq!(*e.doc(), before);
        assert_eq!(e.page_list().len(), 1);
    }

    #[test]
    fn sections_can_go_on_below_skip_a_page_and_restart_numbers() {
        use ed_model::doc::{HeaderKind, PageField};
        let mut e = editor(doc(6));
        e.open_header(HeaderKind::Header);
        e.insert_page_field(PageField::Page);
        e.close_header();
        let b = e.doc().body()[3];
        e.select_range(Pos::new(b, 0), Pos::new(b, 0));
        assert!(e.insert_section_break(SectionStart::Continuous));
        assert_eq!(e.page_list().len(), 1);
        let x = |e: &mut DocEditor<ed_text::FakeShaper>| {
            let b = e.doc().body()[3];
            e.core.origin(b)
        };
        let old = x(&mut e);
        assert!(e.set_margins(SetupScope::ThisSection, [1440, 1440, 2880, 1440]));
        assert_eq!(e.page_list().len(), 1);
        assert_eq!(x(&mut e), (old.0 + 96.0, old.1));
        e.change_page_setup(SetupScope::ThisSection, |p| PageSetup {
            start: SectionStart::OddPage,
            ..*p
        });
        // The second page is left blank.
        assert_eq!(e.page_list().len(), 3);
        let pages = printed(&mut e);
        assert!(has(&pages[0], "1") && has(&pages[1], "2") && has(&pages[2], "3"));
        assert!(has(&pages[2], "Body 2"));
        e.change_page_setup(SetupScope::ThisSection, |p| PageSetup {
            start: SectionStart::NextPage,
            first_number: Some(10),
            ..*p
        });
        let pages = printed(&mut e);
        assert_eq!(pages.len(), 2);
        assert!(has(&pages[0], "1") && has(&pages[1], "10"));
    }
}
