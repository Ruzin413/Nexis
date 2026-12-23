//! What is not printed, for those who want to see it: spaces, tabs, breaks
//! and the ends of paragraphs.

use ed_model::doc::{COLUMN_BREAK, LINE_BREAK, PAGE_BREAK};
use ed_render::{Color, Item, Point, Rect};
use ed_text::Shaper;

use super::DocEditor;
use super::core::Core;
use super::hyphens::SOFT_HYPHEN;
use super::paint::Layers;
use super::para::Line;

const INK: Color = Color(0x6F86A8FF);

impl<S: Shaper> Core<S> {
    fn symbol(&self, text: &str, x: f32, y: f32, size: f32, out: &mut Layers) -> f32 {
        let shaped = self.shaper.shape(text, size);
        out.text.push(Item::Glyphs {
            origin: Point { x, y },
            size,
            color: INK,
            glyphs: shaped.glyphs,
        });
        shaped.width
    }

    /// Draws them on a line of `text`: `x` is where an offset is, `size`
    /// the size of the paragraph's mark, and `right` the end of the column.
    pub(super) fn paint_symbols(
        &self,
        (text, line): (&str, &Line),
        x: impl Fn(usize) -> f32,
        baseline: f32,
        (size, right): (f32, f32),
        ends: bool,
        out: &mut Layers,
    ) {
        let stroke = |out: &mut Layers, from: (f32, f32), to: (f32, f32)| {
            out.text.push(Item::Line {
                from: Point::new(from.0, from.1),
                to: Point::new(to.0, to.1),
                width: 1.0,
                color: INK,
            });
        };
        let head = |out: &mut Layers, tip: (f32, f32), way: f32| {
            for up in [-2.5, 2.5] {
                stroke(out, tip, (tip.0 - 3.0 * way, tip.1 + up));
            }
        };
        let middle = baseline - size * 0.25;
        let part = text.get(line.start..line.end).unwrap_or_default();
        for (i, c) in part.char_indices() {
            let at = line.start + i;
            if !self.symbols && !matches!(c, PAGE_BREAK | COLUMN_BREAK) {
                continue;
            }
            match c {
                ' ' => {
                    let center = (x(at) + x(at + 1)) / 2.0;
                    let dot = (size * 0.1).clamp(1.0, 4.0);
                    out.text.push(Item::Rect {
                        rect: Rect::new(center - dot / 2.0, middle - dot / 2.0, dot, dot),
                        color: INK,
                    });
                }
                '\u{A0}' => {
                    self.symbol("\u{B0}", x(at), baseline, size, out);
                }
                '\t' => {
                    let (a, b) = (x(at) + 2.0, x(at + 1) - 2.0);
                    if b > a {
                        stroke(out, (a, middle), (b, middle));
                        head(out, (b, middle), 1.0);
                    }
                }
                SOFT_HYPHEN => {
                    self.symbol("\u{AC}", x(at), baseline, size, out);
                }
                LINE_BREAK => {
                    let a = x(at) + 2.0;
                    let b = a + size * 0.6;
                    stroke(out, (b, middle - size * 0.3), (b, middle));
                    stroke(out, (a, middle), (b, middle));
                    head(out, (a, middle), -1.0);
                }
                PAGE_BREAK | COLUMN_BREAK => {
                    let name = match c {
                        PAGE_BREAK => "Page Break",
                        _ => "Column Break",
                    };
                    let a = x(at) + 4.0;
                    let b = a + self.symbol(name, a, baseline, 10.0, out) + 4.0;
                    if right > b {
                        stroke(out, (b, middle), (right, middle));
                    }
                }
                _ => {}
            }
        }
        if ends && self.symbols {
            self.symbol("\u{B6}", x(line.end), baseline, size, out);
        }
    }
}

impl<S: Shaper> DocEditor<S> {
    /// Shows or hides spaces, tabs, breaks and the ends of paragraphs.
    pub fn show_symbols(&mut self, on: bool) {
        self.core.symbols = on;
    }

    /// Shows or hides lines on the pages to line things up with.
    pub fn show_grid(&mut self, on: bool) {
        self.core.grid = on;
    }

    pub fn grid_shown(&self) -> bool {
        self.core.grid
    }

    pub fn symbols_shown(&self) -> bool {
        self.core.symbols
    }
}

#[cfg(test)]
mod tests {
    use ed_text::FakeShaper;

    use super::*;

    #[test]
    fn what_is_not_printed_shows_only_on_the_screen() {
        let mut e = DocEditor::new(FakeShaper, ed_docx::blank());
        e.set_viewport(1000.0);
        e.insert_text("two words\none", "");
        let count = |items: Vec<Item>| {
            let ink = |i: &Item| matches!(i, Item::Rect { color, .. } | Item::Glyphs { color, .. } if *color == INK);
            items.iter().filter(|i| ink(i)).count()
        };
        assert_eq!(count(e.display_list().items), 0);
        e.show_symbols(true);
        // A dot and two ends.
        assert_eq!(count(e.display_list().items), 3);
        e.page_break();
        e.scroll_by(-10_000.0);
        let named = |i: &Item| matches!(i, Item::Glyphs { glyphs, color, .. } if *color == INK && glyphs.len() > 8);
        assert!(e.display_list().items.iter().any(named));
        let page = e.page_list()[0];
        assert_eq!(count(e.print_page(&page).items), 0);
    }
}
