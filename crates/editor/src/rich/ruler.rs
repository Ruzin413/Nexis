//! What the ruler above the page shows and changes: margins, indents and
//! tab stops of the paragraph with the caret.

use std::sync::Arc;

use ed_model::doc::{
    BlockId, Container, PageSetup, ParaFormat, ParaProp, TabAlign, TabStop, Twips,
};
use ed_model::doc_ops::DocOp;
use ed_text::Shaper;

use super::DocEditor;
use super::setup::SetupScope;

/// Narrower than this no text fits.
const LEAST: Twips = 360;

/// Everything is in twips from the left edge of the paper, but `paper`,
/// which is in pixels from the left edge of the widest page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ruler {
    /// Where the paper starts and how wide it is.
    pub paper: (f32, f32),
    /// The column, or the cell of a table, that the caret is in.
    pub column: (Twips, Twips),
    /// The first line, the others, and the end of all lines.
    pub first: Twips,
    pub left: Twips,
    pub right: Twips,
    pub tabs: Vec<TabStop>,
    /// The column goes from margin to margin, so that they can be moved.
    pub margins: bool,
}

/// What can be dragged along the ruler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RulerMark {
    LeftMargin,
    RightMargin,
    /// Only the first line.
    First,
    /// All lines but the first.
    Hanging,
    /// All lines.
    Left,
    Right,
    /// The tab stop that was at this place, counted from the column.
    Tab(Twips),
}

fn to_twips(px: f32) -> Twips {
    (px * 15.0).round() as Twips
}

impl<S: Shaper> DocEditor<S> {
    /// The ruler for the paragraph with the caret.
    pub fn ruler(&mut self) -> Option<Ruler> {
        let head = self.core.sel.head;
        let (_, y, _) = self.core.caret(head, self.core.upstream);
        let (ox, oy) = self.core.origin(head.block);
        let (dx, _) = self.core.to_page(oy.max(0.0));
        let sheet = self.core.page_sheet(self.core.page_of(y));
        let width = self.core.layouts.get(&head.block)?.wrap_width;
        let doc = &self.core.doc;
        let f = doc.resolve_para(&doc.paragraph(head.block)?.format);
        let start = to_twips(ox + dx - sheet.x);
        let end = start + to_twips(width);
        let left = start + f.indent_left.unwrap_or(0);
        let page = self.page_here();
        let in_body = doc.parent(head.block) == Some(Container::Body);
        Some(Ruler {
            paper: (sheet.x, sheet.width),
            column: (start, end),
            first: left + f.indent_first.unwrap_or(0),
            left,
            right: end - f.indent_right.unwrap_or(0),
            tabs: f.tabs.map(|t| t.to_vec()).unwrap_or_default(),
            margins: in_body
                && (start - page.left).abs() < 2
                && (page.width - page.right - end).abs() < 2,
        })
    }

    /// Shows a line over the pages where a mark is dragged: pixels from the
    /// left edge of the widest page.
    pub fn show_guide(&mut self, x: Option<f32>) {
        self.core.guide = x;
    }

    /// Moves a mark to `to`, from the left edge of the paper. `ruler` is as
    /// it was before the mouse took the mark.
    pub fn move_ruler_mark(&mut self, ruler: &Ruler, mark: RulerMark, to: Twips) -> bool {
        let (start, end) = ruler.column;
        let props = match mark {
            RulerMark::LeftMargin | RulerMark::RightMargin => {
                let first = mark == RulerMark::LeftMargin;
                return self.change_page_setup(SetupScope::ThisSection, |p| {
                    let most = |other: Twips| (p.width - other - LEAST).max(0);
                    match first {
                        true => PageSetup {
                            left: to.clamp(0, most(p.right)),
                            ..*p
                        },
                        false => PageSetup {
                            right: (p.width - to).clamp(0, most(p.left)),
                            ..*p
                        },
                    }
                });
            }
            RulerMark::First => {
                let to = to.min(ruler.right - LEAST);
                vec![ParaProp::IndentFirst(Some(to - ruler.left))]
            }
            RulerMark::Hanging => {
                let to = to.min(ruler.right - LEAST);
                vec![
                    ParaProp::IndentLeft(Some(to - start)),
                    ParaProp::IndentFirst(Some(ruler.first - to)),
                ]
            }
            RulerMark::Left => {
                let to = to.min(ruler.right - LEAST - (ruler.first - ruler.left).max(0));
                vec![ParaProp::IndentLeft(Some(to - start))]
            }
            RulerMark::Right => {
                let to = to.max(ruler.left.max(ruler.first) + LEAST);
                vec![ParaProp::IndentRight(Some(end - to))]
            }
            RulerMark::Tab(from) => {
                let Some(stop) = ruler.tabs.iter().find(|t| t.pos == from) else {
                    return false;
                };
                let pos = to - start;
                return self.change_tabs(Some(from), Some(TabStop { pos, ..*stop }));
            }
        };
        self.set_paragraph(props);
        true
    }

    /// Takes away the stop at `old` and sets `new` in the selected
    /// paragraphs, one of the two or both.
    pub fn change_tabs(&mut self, old: Option<Twips>, new: Option<TabStop>) -> bool {
        let doc = &self.core.doc;
        let changed = |block: BlockId| {
            let format = &doc.paragraph(block)?.format;
            let mut stops: Vec<TabStop> = match doc.resolve_para(format).tabs {
                Some(t) => t.iter().filter(|t| Some(t.pos) != old).copied().collect(),
                None => Vec::new(),
            };
            if let Some(new) = new {
                stops.retain(|t| t.pos != new.pos);
                stops.push(new);
            }
            // Those of the style stay unless the paragraph says that they
            // are not there.
            let style = doc.resolve_para(&ParaFormat {
                tabs: None,
                ..format.clone()
            });
            let style = style.tabs.unwrap_or_default();
            let gone = |t: &&TabStop| stops.iter().all(|s| s.pos != t.pos);
            let mut own: Vec<TabStop> = style
                .iter()
                .filter(gone)
                .map(|t| TabStop {
                    align: TabAlign::Clear,
                    ..*t
                })
                .collect();
            own.extend(stops.iter().filter(|s| !style.contains(s)));
            own.sort_by_key(|t| t.pos);
            let own: Option<Arc<[TabStop]>> = (!own.is_empty()).then(|| own.into());
            Some(DocOp::FormatParagraph {
                block,
                props: vec![ParaProp::Tabs(own)],
            })
        };
        let ops = self.core.selected_paras();
        let ops: Vec<DocOp> = ops.into_iter().filter_map(changed).collect();
        !ops.is_empty() && self.apply_ops("Tab stops", ops).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use ed_model::doc::{Columns, Pos, Style, StyleKind, TabLeader};
    use ed_text::FakeShaper;

    use super::*;

    type Ed = DocEditor<FakeShaper>;

    fn with(text: &str) -> Ed {
        let mut e = DocEditor::new(FakeShaper, ed_docx::blank());
        e.set_viewport(1000.0);
        e.insert_text(text, "");
        e.display_list();
        e
    }

    fn stop(pos: Twips) -> TabStop {
        TabStop {
            pos,
            align: TabAlign::Left,
            leader: TabLeader::None,
        }
    }

    fn places(e: &mut Ed) -> Vec<Twips> {
        e.ruler().unwrap().tabs.iter().map(|t| t.pos).collect()
    }

    #[test]
    fn the_ruler_shows_the_margins_and_moves_them() {
        let mut e = with("text");
        // A4 with an inch at the sides.
        let r = e.ruler().unwrap();
        assert_eq!((r.column, r.margins), ((1440, 11906 - 1440), true));
        assert_eq!((r.first, r.left, r.right), (1440, 1440, 10466));
        assert!(e.move_ruler_mark(&r, RulerMark::LeftMargin, 2000));
        assert!(e.move_ruler_mark(&r, RulerMark::RightMargin, 9000));
        e.display_list();
        assert_eq!(e.ruler().unwrap().column, (2000, 9000));
        // Room for text is left between them.
        let r = e.ruler().unwrap();
        assert!(e.move_ruler_mark(&r, RulerMark::LeftMargin, 11_000));
        e.display_list();
        assert_eq!(e.ruler().unwrap().column, (9000 - LEAST, 9000));
    }

    #[test]
    fn indents_go_where_they_are_dragged() {
        let mut e = with("text");
        let mut to = |mark, at| {
            let r = e.ruler().unwrap();
            assert!(e.move_ruler_mark(&r, mark, at));
            e.display_list();
            let r = e.ruler().unwrap();
            (r.first, r.left, r.right)
        };
        assert_eq!(to(RulerMark::First, 2000), (2000, 1440, 10466));
        // The first line stays where it is.
        assert_eq!(to(RulerMark::Hanging, 3000), (2000, 3000, 10466));
        // Both move.
        assert_eq!(to(RulerMark::Left, 4000), (3000, 4000, 10466));
        assert_eq!(to(RulerMark::Right, 8000), (3000, 4000, 8000));
        assert_eq!(to(RulerMark::Right, 100), (3000, 4000, 4000 + LEAST));
    }

    #[test]
    fn tabs_are_set_moved_and_removed_also_those_of_the_style() {
        let mut e = with("a\tb");
        let own = |e: &Ed| {
            let b = e.doc().body()[0];
            e.doc().paragraph(b).unwrap().format.tabs.is_some()
        };
        e.change_tabs(None, Some(stop(3000)));
        e.change_tabs(None, Some(stop(1000)));
        assert_eq!(places(&mut e), [1000, 3000]);
        let r = e.ruler().unwrap();
        assert!(e.move_ruler_mark(&r, RulerMark::Tab(3000), 1440 + 2000));
        assert_eq!(places(&mut e), [1000, 2000]);
        let mut style = Style::new("Listing", "Listing", StyleKind::Paragraph);
        style.para.tabs = Some([stop(500), stop(700)].into());
        e.apply_ops(
            "",
            vec![DocOp::SetStyle {
                id: "Listing".into(),
                style: Some(style),
            }],
        )
        .unwrap();
        assert!(e.use_style("Listing"));
        // As in Word, a style takes the place of the paragraph's own stops.
        assert_eq!(places(&mut e), [500, 700]);
        assert!(!own(&e));
        e.change_tabs(None, Some(stop(1000)));
        e.change_tabs(None, Some(stop(2000)));
        assert_eq!(places(&mut e), [500, 700, 1000, 2000]);
        assert!(e.change_tabs(Some(500), None));
        assert_eq!(places(&mut e), [700, 1000, 2000]);
        // Back to those of the style alone.
        assert!(e.change_tabs(None, Some(stop(500))));
        assert!(e.change_tabs(Some(1000), None));
        assert!(e.change_tabs(Some(2000), None));
        assert!(!own(&e));
        assert_eq!(places(&mut e), [500, 700]);
    }

    #[test]
    fn the_ruler_is_that_of_the_column_with_the_caret() {
        let mut e = with(&"line\n".repeat(80));
        assert!(e.set_columns(SetupScope::WholeDocument, Columns::equal(2, 720)));
        let at = Pos::new(e.doc().body()[0], 0);
        e.select_range(at, at);
        e.display_list();
        let wide = (11906 - 2880 - 720) / 2;
        let r = e.ruler().unwrap();
        assert_eq!((r.column, r.margins), ((1440, 1440 + wide), false));
        let at = Pos::new(e.doc().body()[60], 0);
        e.select_range(at, at);
        e.display_list();
        assert_eq!(e.ruler().unwrap().column.0, 1440 + wide + 720);
    }
}
