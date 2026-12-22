//! Numbers beside the lines of a section.
//!
//! Lines are counted, never stored: on every page from its top, or from the
//! start of the section or the document. Those need the number of lines of
//! every paragraph before, which [`Item::lines`] keeps, so only what changed
//! is laid out again. As in Word, lines in tables and notes do not count.

use std::time::{Duration, Instant};

use ed_model::doc::{
    Block, CharFormat, Container, LineNumbers, LineRestart, PageSetup, ParaFormat, ParaProp,
};
use ed_render::{Color, Item as Drawing, Point};
use ed_text::Shaper;

use super::DocEditor;
use super::core::{Core, Item};
use super::paint::Layers;
use super::runs::{style_of, twips};
use super::setup::SetupScope;

const INK: Color = Color(0x000000FF);
/// From the numbers to the text: a quarter of an inch, or half of that
/// between columns.
const DISTANCE: f32 = 24.0;
/// The time for counting lines above the view before a frame is drawn.
const STEP: Duration = Duration::from_millis(8);

impl<S: Shaper> Core<S> {
    fn counted(&self, item: &Item) -> bool {
        match self.doc.block(item.id) {
            Some(Block::Paragraph(p)) => {
                self.doc.resolve_para(&p.format).no_line_numbers != Some(true)
            }
            _ => false,
        }
    }

    /// Counts the lines of item `i`, which is placed, that have numbers.
    pub(crate) fn count_missing(&mut self, i: usize) {
        if self.items[i].lines.is_some() || self.story != Container::Body {
            return;
        }
        let part = &self.parts[self.part_index(i)];
        if part.numbers.is_none() {
            return;
        }
        let item = &self.items[i];
        let lines = match self.layouts.get(&item.id) {
            Some(l) if !l.unseen && self.counted(item) => {
                l.lines.iter().filter(|l| !l.beside).count()
            }
            _ => 0,
        };
        self.items[i].lines = Some(lines as u32);
    }

    fn goes_on(&self) -> bool {
        let on = |n: &LineNumbers| n.restart != LineRestart::Page;
        self.parts.iter().filter_map(|p| p.numbers.as_ref()).any(on)
    }

    /// Lays out what the numbers in view depend on.
    pub(crate) fn settle_lines(&mut self) {
        if !self.parts.iter().any(|p| p.numbers.is_some()) {
            return;
        }
        let view = self.view_top();
        let end = view + f64::from(self.view_height);
        if self.goes_on() {
            // Once for the whole text above, a little in every frame; then
            // only what changed.
            let begun = Instant::now();
            self.counting = false;
            // What was laid out last can move what came before it.
            for _ in 0..4 {
                let mut found = false;
                let mut i = 0;
                while i < self.items.len() && (i <= self.scroll_item || self.item_top(i) < end) {
                    let item = &self.items[i];
                    let uncounted =
                        item.lines.is_none() && self.parts[self.part_index(i)].numbers.is_some();
                    if uncounted || item.geom.is_none() {
                        if !self.printing && begun.elapsed() > STEP {
                            self.counting = true;
                            return;
                        }
                        self.ensure_item(i);
                        found = true;
                    }
                    i += 1;
                }
                if !found {
                    break;
                }
            }
        } else if !self.columned {
            let top = self.strip_top(self.strip_of(self.view_top()));
            let first = self.heights.find((top - self.base()).max(0.0));
            (first.saturating_sub(1)..self.scroll_item).for_each(|i| self.ensure_item(i));
        }
    }

    /// Paints the numbers of the lines between `from` and `to` of the body.
    pub(crate) fn paint_line_numbers(&mut self, top: f64, out: &mut Layers) {
        if self.story != Container::Body || self.parts.iter().all(|p| p.numbers.is_none()) {
            return;
        }
        let format = self
            .doc
            .resolve_char(&ParaFormat::default(), &CharFormat::default());
        let look = self.doc.effective_char(&format);
        let (style, _) = style_of(&self.shaper, &mut self.fonts, &look, false);
        let (from, to) = self.seen(top);
        let strip = self.strip_of(from);
        let part = self.strip_part(strip);
        let sheet_top = {
            let pages = &part.sheet.pages;
            let into = (strip - pages.first.min(strip)) % pages.cols;
            pages.page_top(strip - into)
        };
        // The first item on the sheet; those before are counted below.
        let first = self.heights.find((sheet_top - self.base()).max(0.0));
        let mut k = self.part_index(first);
        let mut part = &self.parts[k];
        let mut sheet = usize::MAX;
        let mut n = self.lines_before(first, k);
        for i in first..self.items.len() {
            let y = self.item_top(i);
            if y >= to {
                break;
            }
            let here = self.part_index(i);
            if here != k {
                (k, part) = (here, &self.parts[here]);
                match part.numbers.map(|n| n.restart) {
                    Some(LineRestart::Section) => n = 0,
                    Some(LineRestart::Never) => n = self.lines_before(i, k),
                    _ => {}
                }
            }
            let Some(numbers) = part.numbers else {
                continue;
            };
            if self.counting && numbers.restart != LineRestart::Page {
                continue;
            }
            if !self.counted(&self.items[i]) {
                continue;
            }
            let Some(l) = self.layouts.get(&self.items[i].id).filter(|l| !l.unseen) else {
                continue;
            };
            let pages = &part.sheet.pages;
            for line in l.lines.iter().filter(|l| !l.beside) {
                let at = y + f64::from(line.top);
                if numbers.restart == LineRestart::Page {
                    let on = part.page(pages.page_of(at + 1e-3));
                    if on != sheet {
                        (sheet, n) = (on, 0);
                    }
                }
                let number = numbers.start + n;
                n += 1;
                if at >= to || at + f64::from(line.height) <= from {
                    continue;
                }
                if !number.is_multiple_of(numbers.every) {
                    continue;
                }
                let text = number.to_string();
                let run = ed_text::StyledRun {
                    len: text.len(),
                    style,
                };
                let shaped = self.shaper.shape_runs(&text, &[run]);
                let far = match numbers.distance {
                    Some(d) => twips(d),
                    None if pages.cols > 1 => DISTANCE / 2.0,
                    None => DISTANCE,
                };
                out.text.push(Drawing::Glyphs {
                    origin: Point {
                        x: part.sheet.left - far - shaped.width,
                        y: (at - top) as f32 + line.baseline,
                    },
                    size: style.size,
                    color: INK,
                    glyphs: shaped.glyphs,
                });
            }
        }
    }

    /// Lines with numbers before item `i` of part `k` that count for it.
    fn lines_before(&self, i: usize, k: usize) -> u32 {
        let restart = self.parts[k].numbers.map(|n| n.restart);
        let from = match restart {
            Some(LineRestart::Section) => k.checked_sub(1).map_or(0, |k| self.parts[k].end),
            Some(LineRestart::Never) => 0,
            _ => return 0,
        };
        let items = self.items.get(from..i).unwrap_or_default();
        items.iter().filter_map(|i| i.lines).sum()
    }
}

impl<S: Shaper> DocEditor<S> {
    /// Whether the numbers beside the lines are missing because the lines
    /// above are still being counted: every [`Self::display_list`] goes on.
    pub fn is_counting_lines(&self) -> bool {
        self.core.counting
    }

    /// Numbers beside the lines, or none.
    pub fn set_line_numbers(&mut self, scope: SetupScope, numbers: Option<LineNumbers>) -> bool {
        self.change_page_setup(scope, |p| PageSetup {
            line_numbers: numbers,
            ..*p
        })
    }

    /// The selected paragraphs have no line numbers, or have them again.
    pub fn leave_out_line_numbers(&mut self, out: bool) {
        let props = vec![ParaProp::NoLineNumbers(Some(out))];
        self.format_paras("Line numbers", props);
    }
}
