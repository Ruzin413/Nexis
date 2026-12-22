//! Chapters: a heading with all that is under it, down to the next heading
//! of its level or a higher one. For the list of headings beside the page.

use std::ops::Range;

use ed_model::doc::{BlockId, Container, Heading, Pos, Style};
use ed_model::doc_ops::DocOp;
use ed_text::Shaper;

use super::DocEditor;

/// Kept free above a heading that was gone to.
const ABOVE: f64 = 16.0;

/// The first heading after heading `i` that is not under it, or the number
/// of headings.
pub fn chapter_end(headings: &[Heading], i: usize) -> usize {
    let Some(first) = headings.get(i) else {
        return headings.len();
    };
    let next = headings[i + 1..]
        .iter()
        .position(|h| h.level <= first.level);
    next.map_or(headings.len(), |n| i + 1 + n)
}

impl<S: Shaper> DocEditor<S> {
    /// The heading among `headings`, all of the body in order, that the
    /// caret is at or under.
    pub fn heading_here(&self, headings: &[Heading]) -> Option<usize> {
        let core = &self.core;
        if core.story != Container::Body {
            return None;
        }
        let here = core.item_of(core.sel.head.block)?;
        let above = |h: &Heading| core.item_of(h.block).is_some_and(|i| i <= here);
        headings.partition_point(above).checked_sub(1)
    }

    /// Puts the caret in front of a heading, and the heading at the top of
    /// the view.
    pub fn go_to_heading(&mut self, heading: BlockId) -> bool {
        if self.core.doc.story(heading) != Some(Container::Body) {
            return false;
        }
        self.close_header();
        let at = Pos::new(heading, 0);
        self.select_range(at, at);
        // What is above it is laid out only now, which may move it.
        for _ in 0..3 {
            let (_, y, _) = self.core.caret(at, false);
            let by = y - ABOVE - self.core.view_top();
            if by.abs() < 0.5 {
                break;
            }
            self.core.scroll_by(by);
            self.core.settle();
        }
        true
    }

    /// The places in the body of a heading and what is under it; `None` for
    /// one in a table.
    fn chapter(&self, headings: &[Heading], i: usize) -> Option<Range<usize>> {
        let doc = &self.core.doc;
        let place = |h: &Heading| {
            let body = doc.parent(h.block) == Some(Container::Body);
            body.then(|| doc.index_of(h.block))?
        };
        let start = place(headings.get(i)?)?;
        let next = headings[chapter_end(headings, i)..].iter().find_map(place);
        Some(start..next.unwrap_or(doc.body().len()))
    }

    /// Moves a heading with all that is under it in front of another, or to
    /// the end of the text. False if that is where it is, or in itself.
    pub fn move_chapter(&mut self, heading: BlockId, before: Option<BlockId>) -> bool {
        let headings = self.core.doc.headings();
        let place = |b: BlockId| headings.iter().position(|h| h.block == b);
        let Some(chapter) = place(heading).and_then(|i| self.chapter(&headings, i)) else {
            return false;
        };
        let body = self.core.doc.body();
        let to = match before {
            Some(b) => match self.core.doc.index_of(b) {
                Some(to) if body.get(to) == Some(&b) => to,
                _ => return false,
            },
            None => body.len(),
        };
        if (chapter.start..=chapter.end).contains(&to) {
            return false;
        }
        let op = DocOp::MoveBlocks {
            first: heading,
            count: chapter.len(),
            parent: Container::Body,
            after: to.checked_sub(1).map(|i| body[i]),
        };
        self.apply_ops("Move chapter", vec![op]).is_ok()
    }

    /// Makes a heading and those under it one level deeper or higher. False
    /// if one of them would get a level that there is not.
    pub fn shift_chapter(&mut self, heading: BlockId, deeper: bool) -> bool {
        let headings = self.core.doc.headings();
        let Some(i) = headings.iter().position(|h| h.block == heading) else {
            return false;
        };
        let mut by_level = vec![Vec::new(); 10];
        for h in &headings[i..chapter_end(&headings, i)] {
            let level = match deeper {
                true => h.level + 1,
                false => h.level - 1,
            };
            if !(1..=9).contains(&level) {
                return false;
            }
            by_level[usize::from(level)].push(h.block);
        }
        let mut ops = Vec::new();
        for (level, blocks) in by_level.into_iter().enumerate() {
            if blocks.is_empty() {
                continue;
            }
            let styles = &self.core.doc.styles;
            let known = styles
                .iter()
                .find(|(_, s)| s.heading().map(usize::from) == Some(level));
            let id = match known {
                Some((id, _)) => id.clone(),
                None => {
                    let name = format!("heading {level}");
                    let Some(style) = self.core.doc.builtin_style(&name) else {
                        return false;
                    };
                    let id = style.id.clone();
                    ops.push(DocOp::SetStyle {
                        id: id.clone(),
                        style: Some(Style {
                            in_gallery: true,
                            ..style
                        }),
                    });
                    id
                }
            };
            let new = self.core.restyle_these(blocks, &id);
            ops.extend(self.core.track_formats(new));
        }
        self.apply_ops("Heading level", ops).is_ok()
    }

    /// Selects a heading and all that is under it.
    pub fn select_chapter(&mut self, heading: BlockId) -> bool {
        let headings = self.core.doc.headings();
        let i = headings.iter().position(|h| h.block == heading);
        let Some(chapter) = i.and_then(|i| self.chapter(&headings, i)) else {
            return false;
        };
        let doc = &self.core.doc;
        let blocks = &doc.body()[chapter];
        let paras = blocks
            .iter()
            .rev()
            .find_map(|b| doc.paragraph(*b).map(|p| (*b, p)));
        let Some((last, p)) = paras else {
            return false;
        };
        let end = Pos::new(last, p.text.len());
        self.close_header();
        self.select_range(Pos::new(heading, 0), end);
        true
    }
}

#[cfg(test)]
mod tests {
    use ed_model::doc::{Block, Doc, ParaFormat, Paragraph};
    use ed_text::FakeShaper;

    use super::*;

    /// Headings by their level, "0" for text.
    fn book(parts: &[(u8, &str)]) -> DocEditor<FakeShaper> {
        let mut doc: Doc = ed_docx::blank();
        for (level, text) in parts {
            let format = ParaFormat {
                style: (*level > 0).then(|| format!("Heading{level}")),
                ..ParaFormat::default()
            };
            let p = Paragraph::new(text, format);
            doc.append(Container::Body, Block::Paragraph(p)).unwrap();
        }
        let mut e = DocEditor::new(FakeShaper, doc);
        e.set_viewport(400.0);
        e
    }

    const BOOK: [(u8, &str); 9] = [
        (1, "One"),
        (0, "a"),
        (2, "One one"),
        (0, "b"),
        (1, "दुई"),
        (0, "c"),
        (3, "Two deep"),
        (1, "Three"),
        (0, "d"),
    ];

    fn texts(e: &DocEditor<FakeShaper>) -> Vec<String> {
        e.text().split('\n').skip(1).map(str::to_string).collect()
    }

    #[test]
    fn a_chapter_moves_with_all_that_is_under_it() {
        let mut e = book(&BOOK);
        let before = e.doc().clone();
        let h = e.doc().headings();
        let ends: Vec<_> = (0..h.len()).map(|i| chapter_end(&h, i)).collect();
        assert_eq!(ends, [2, 2, 4, 4, 5]);
        assert!(e.move_chapter(h[2].block, Some(h[0].block)));
        let want = [
            "दुई",
            "c",
            "Two deep",
            "One",
            "a",
            "One one",
            "b",
            "Three",
            "d",
        ];
        assert_eq!(texts(&e), want);
        e.undo();
        assert_eq!(*e.doc(), before);
        assert!(e.move_chapter(h[0].block, None));
        let want = [
            "दुई",
            "c",
            "Two deep",
            "Three",
            "d",
            "One",
            "a",
            "One one",
            "b",
        ];
        assert_eq!(texts(&e), want);
        e.undo();
        // Into itself, and to where it is.
        assert!(!e.move_chapter(h[0].block, Some(h[1].block)));
        assert!(!e.move_chapter(h[0].block, Some(h[2].block)));
        assert!(!e.move_chapter(h[4].block, None));
        assert_eq!(*e.doc(), before);
    }

    #[test]
    fn levels_change_together_and_not_beyond_the_first() {
        let mut e = book(&BOOK);
        let levels = |e: &DocEditor<FakeShaper>| -> Vec<u8> {
            e.doc().headings().iter().map(|h| h.level).collect()
        };
        let h = e.doc().headings();
        assert!(e.shift_chapter(h[2].block, true));
        assert_eq!(levels(&e), [1, 2, 2, 4, 1]);
        e.undo();
        assert_eq!(levels(&e), [1, 2, 1, 3, 1]);
        assert!(!e.shift_chapter(h[0].block, false));
        assert!(e.shift_chapter(h[1].block, false));
        assert_eq!(levels(&e), [1, 1, 1, 3, 1]);
    }

    #[test]
    fn going_to_a_heading_shows_it_at_the_top() {
        let mut parts = Vec::new();
        for _ in 0..30 {
            parts.extend(BOOK);
        }
        let mut e = book(&parts);
        let h = e.doc().headings();
        assert!(e.go_to_heading(h[100].block));
        assert_eq!(e.heading_here(&h), Some(100));
        let (_, y, _) = e.core.caret(e.core.sel.head, false);
        assert!((y - e.scroll_offset() - ABOVE).abs() < 1.0, "{y}");
        assert!(e.select_chapter(h[2].block));
        assert_eq!(e.selected_text(), "दुई\nc\nTwo deep");
    }
}
