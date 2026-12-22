//! Text that runs up, down or slanted, or with its letters below each other:
//! how much room it takes and how it is drawn, on the screen and on paper.

use ed_model::sheet::{Style, Turn, VAlign};
use ed_render::{Color, Item, Point, Rect};
use ed_text::{RunStyle, ShapedText, Shaper, StyledRun};

use crate::format::Align;

/// A turned text, ready to be put into its cell.
pub(crate) struct Turned {
    lines: Vec<ShapedText>,
    /// From one line to the next.
    line: f32,
    size: f32,
    /// Clockwise.
    degrees: f32,
    stacked: bool,
    /// Of the text before it is turned.
    width: f32,
    /// What it takes on the page.
    pub w: f32,
    pub h: f32,
}

impl Turned {
    /// `run` has the size to draw in, and `line` the height of a line at it.
    /// `None` for text that runs straight.
    pub fn new(
        shaper: &dyn Shaper,
        text: &str,
        turn: Turn,
        run: RunStyle,
        line: f32,
    ) -> Option<Turned> {
        let shape = |text: &str| {
            let run = StyledRun {
                len: text.len(),
                style: run,
            };
            shaper.shape_runs(text, &[run])
        };
        let parts = text.split('\n').map(|t| t.trim_end_matches('\r'));
        let (lines, degrees): (Vec<ShapedText>, f32) = match turn {
            Turn::Level => return None,
            Turn::Degrees(d) => (parts.map(shape).collect(), -f32::from(d)),
            Turn::Stacked => {
                // A letter of Devanagari stays together with its signs.
                let mut letters = Vec::new();
                for text in parts {
                    let ends = shaper.graphemes(text);
                    let pairs = ends.iter().zip(ends.iter().skip(1));
                    letters.extend(pairs.map(|(a, b)| shape(&text[*a..*b])));
                }
                (letters, 0.0)
            }
        };
        let width = lines.iter().map(|l| l.width).fold(0.0, f32::max);
        let tall = lines.len() as f32 * line;
        let (sin, cos) = degrees.abs().to_radians().sin_cos();
        Some(Turned {
            lines,
            line,
            size: run.size,
            degrees,
            stacked: turn == Turn::Stacked,
            width,
            w: width * cos + tall * sin,
            h: width * sin + tall * cos,
        })
    }

    /// Slanted text leaves its cell; the cells beside it do not cut it.
    pub fn slanted(&self) -> bool {
        self.degrees != 0.0 && self.degrees.abs() != 90.0
    }

    /// The text in a cell at `cell`, `pad` away from its sides. Without an
    /// alignment it goes where Excel puts it: text going up to the right,
    /// text going down to the left, slanted text above the middle.
    pub fn draw(
        &self,
        cell: Rect,
        pad: f32,
        align: Option<Align>,
        down: VAlign,
        color: Color,
        style: &Style,
    ) -> Vec<Item> {
        let foot =
            self.lines.len() as f32 * self.line * self.degrees.to_radians().sin().abs() / 2.0;
        let middle = cell.x + cell.w / 2.0;
        let slanted = match self.degrees > 0.0 {
            true => middle - self.w + foot,
            false => middle - foot,
        };
        let align = match align {
            None if self.stacked => Some(Align::Center),
            None if self.degrees == 90.0 => Some(Align::Left),
            None if self.degrees == -90.0 => Some(Align::Right),
            given => given,
        };
        let x = match align.unwrap_or(Align::Left) {
            _ if align.is_none() => slanted,
            Align::Left => cell.x + pad,
            Align::Center => cell.x + (cell.w - self.w) / 2.0,
            Align::Right => cell.x + cell.w - pad - self.w,
        };
        let y = match down {
            VAlign::Top => cell.y,
            VAlign::Center => cell.y + (cell.h - self.h) / 2.0,
            VAlign::Bottom => cell.y + cell.h - self.h,
        };
        // What does not fit is cut at the end of the text, not at its start.
        let y = match (self.degrees > 0.0 || self.stacked, self.h > cell.h) {
            (true, true) => cell.y,
            (false, true) => cell.y + cell.h - self.h,
            _ => y,
        };
        let center = Point::new(x + self.w / 2.0, y + self.h / 2.0);
        let tall = self.lines.len() as f32 * self.line;
        let mut items = Vec::new();
        for (i, l) in self.lines.iter().enumerate() {
            let room = self.width - l.width;
            let shift = match align.unwrap_or(Align::Left) {
                _ if self.stacked => room / 2.0,
                Align::Left => 0.0,
                Align::Center => room / 2.0,
                Align::Right => room,
            };
            let left = center.x - self.width / 2.0 + shift;
            let top = center.y - tall / 2.0 + i as f32 * self.line;
            let base = top + (self.line - l.ascent - l.descent) / 2.0 + l.ascent;
            let mut rule = |at: f32| {
                items.push(Item::Rect {
                    rect: Rect::new(
                        left,
                        base + at * self.size,
                        l.width,
                        (self.size * 0.06).max(0.4),
                    ),
                    color,
                });
            };
            if style.underline {
                rule(0.1);
            }
            if style.strike {
                rule(-0.26);
            }
            if !l.glyphs.is_empty() {
                items.push(Item::Glyphs {
                    origin: Point::new(left, base),
                    size: self.size,
                    color,
                    glyphs: l.glyphs.clone(),
                });
            }
        }
        if self.degrees == 0.0 {
            return items;
        }
        vec![Item::Rotated {
            center,
            degrees: self.degrees,
            flip_h: false,
            flip_v: false,
            items,
        }]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed_text::FakeShaper;

    #[test]
    fn a_turned_text_takes_the_room_of_its_box() {
        let shaper = FakeShaper;
        let size = |turn| {
            let t = Turned::new(&shaper, "नेपाल", turn, RunStyle::new(10.0), 12.0).unwrap();
            (t.w, t.h)
        };
        let level = shaper.shape("नेपाल", 10.0).width;
        let near = |a: f32, b: f32| assert!((a - b).abs() < 0.01, "{a} {b}");
        for turn in [Turn::Degrees(90), Turn::Degrees(-90)] {
            let (w, h) = size(turn);
            near(w, 12.0);
            near(h, level);
        }
        let (w, h) = size(Turn::Degrees(45));
        near(w, (level + 12.0) * 0.5f32.sqrt());
        near(w, h);
        assert!(Turned::new(&shaper, "a", Turn::Level, RunStyle::new(10.0), 12.0).is_none());
        // ने, पा and ल stand below each other.
        let real = ed_text::TextShaper::bundled().unwrap();
        let run = RunStyle::new(10.0);
        let stacked = Turned::new(&real, "नेपाल", Turn::Stacked, run, 12.0).unwrap();
        near(stacked.h, 36.0);
    }
}
