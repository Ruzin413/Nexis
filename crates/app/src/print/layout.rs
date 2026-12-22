//! Which pages go on which sheet of paper, and where. Knows nothing of
//! windows or printers.

use ed_print::Sheet;
use ed_render::Rect;

/// Quarter of an inch, in points: what most printers leave free, and the gap
/// between pages that share a sheet.
const EDGE: f32 = 18.0;
const GAP: f32 = 9.0;
/// The room beside three slides for writing.
const LINES_GAP: f32 = 21.0;

/// Which pages are printed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Which {
    #[default]
    All,
    Current,
    /// As typed, such as "2-5, 8".
    Typed(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Size {
    /// As large as it was made, but smaller where the paper is.
    #[default]
    Usual,
    /// As large as the paper allows.
    Fill,
    Percent(u16),
}

/// How slides are put on paper.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Slides {
    #[default]
    Whole,
    /// So many on a sheet; 3 have lines for writing beside them.
    Handout(u8),
    /// One with its notes below.
    Notes,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Choices {
    pub which: Which,
    pub size: Size,
    pub per_sheet: u8,
    pub slides: Slides,
    /// `None`: the paper of the document.
    pub paper: Option<(u16, f32, f32)>,
    /// What the printer has: number, width and height in points, upright.
    pub papers: Vec<(u16, f32, f32)>,
    /// The number of the one it takes when nothing is said.
    pub usual: u16,
    /// `None`: as the page lies.
    pub landscape: Option<bool>,
}

impl Default for Choices {
    fn default() -> Self {
        Choices {
            which: Which::All,
            size: Size::Usual,
            per_sheet: 1,
            slides: Slides::Whole,
            paper: None,
            papers: Vec::new(),
            usual: 0,
            landscape: None,
        }
    }
}

impl Choices {
    /// The paper for a page of this size: the same if the printer has it,
    /// else the usual one.
    fn paper_for(&self, page: (f32, f32)) -> (u16, f32, f32) {
        let (w, h) = (page.0.min(page.1), page.0.max(page.1));
        let near = |a: f32, b: f32| (a - b).abs() <= 3.0;
        let same = |p: &&(u16, f32, f32)| near(p.1.min(p.2), w) && near(p.1.max(p.2), h);
        let has = |code: u16| self.papers.iter().find(move |p| p.0 == code);
        let found = self
            .paper
            .as_ref()
            .or_else(|| self.papers.iter().find(same))
            .or_else(|| has(self.usual))
            .or(self.papers.first());
        found.copied().unwrap_or((0, w, h))
    }
}

/// A whole number in Latin or Devanagari digits.
pub fn number(text: &str) -> Option<usize> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    text.chars().try_fold(0usize, |n, c| {
        let digit = match c {
            '०'..='९' => c as usize - '०' as usize,
            c => c.to_digit(10)? as usize,
        };
        Some(n.saturating_mul(10).saturating_add(digit))
    })
}

/// A page on a sheet of paper.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub page: usize,
    /// Points from the corner of the paper as it lies.
    pub at: Rect,
    /// A thin line around it, as slides on a handout have.
    pub frame: bool,
}

/// One side of a sheet of paper.
#[derive(Clone, Debug, PartialEq)]
pub struct Side {
    pub sheet: Sheet,
    pub pages: Vec<Placed>,
    /// Places for writing: rows of lines.
    pub lines: Vec<Rect>,
    /// Where the notes of the page go.
    pub notes: Option<Rect>,
}

/// Reads "2-5, 8", counted from 1, into places counted from 0. The order
/// typed is kept, and "8-5" counts down.
pub fn pages_typed(text: &str, count: usize) -> Result<Vec<usize>, String> {
    let hint = || match count {
        1 => "There is only page 1.".to_owned(),
        _ => format!("Type pages between 1 and {count}, such as 2-5, 8."),
    };
    let number = |t: &str| -> Result<Option<usize>, String> {
        match t.trim().is_empty() {
            true => Ok(None),
            false => number(t).map(Some).ok_or_else(hint),
        }
    };
    let mut out = Vec::new();
    for part in text.split([',', ';']).filter(|p| !p.trim().is_empty()) {
        let (from, to) = match part.split_once(['-', '\u{2013}']) {
            Some((a, b)) => (number(a)?.unwrap_or(1), number(b)?.unwrap_or(count)),
            None => {
                let n = number(part)?.ok_or_else(hint)?;
                (n, n)
            }
        };
        if from == 0 || to == 0 || from > count && to > count {
            return Err(hint());
        }
        let (from, to) = (from.min(count), to.min(count));
        match from <= to {
            true => out.extend(from - 1..to),
            false => out.extend((to - 1..from).rev()),
        }
        if out.len() > 100_000 {
            return Err(hint());
        }
    }
    match out.is_empty() {
        true => Err(hint()),
        false => Ok(out),
    }
}

/// Columns and rows for `n` pages on a sheet that is `wide`.
fn grid(n: u8, wide: bool) -> (usize, usize) {
    let (few, many) = match n {
        0 | 1 => (1, 1),
        2 => (1, 2),
        3 => (1, 3),
        4 => (2, 2),
        5 | 6 => (2, 3),
        7..=9 => (3, 3),
        _ => (4, 4),
    };
    if wide { (many, few) } else { (few, many) }
}

/// `size` inside `room`, in the middle, at most `most` times as large.
fn inside(size: (f32, f32), room: Rect, most: f32) -> Rect {
    let scale = (room.w / size.0.max(1.0))
        .min(room.h / size.1.max(1.0))
        .min(most);
    let (w, h) = (size.0 * scale, size.1 * scale);
    Rect::new(
        room.x + (room.w - w) / 2.0,
        room.y + (room.h - h) / 2.0,
        w,
        h,
    )
}

/// The sheets for `pages`, each with its size in points. `current` is the
/// page in sight.
pub fn sides(choices: &Choices, pages: &[(f32, f32)], current: usize) -> Result<Vec<Side>, String> {
    let which: Vec<usize> = match &choices.which {
        Which::All => (0..pages.len()).collect(),
        Which::Current => vec![current.min(pages.len().saturating_sub(1))],
        Which::Typed(text) => pages_typed(text, pages.len())?,
    };
    let which: Vec<usize> = which.into_iter().filter(|p| *p < pages.len()).collect();
    if which.is_empty() {
        return Err("There is nothing to print.".into());
    }
    let (per, is_handout) = match choices.slides {
        Slides::Handout(n) => (n.max(1), true),
        Slides::Notes => (1, true),
        Slides::Whole => (choices.per_sheet.max(1), false),
    };
    let sheets = which.chunks(per.into()).map(|group| {
        let first = pages[group[0]];
        side(choices, group, first, per, is_handout, pages)
    });
    Ok(sheets.collect())
}

fn side(
    choices: &Choices,
    group: &[usize],
    first: (f32, f32),
    per: u8,
    is_handout: bool,
    pages: &[(f32, f32)],
) -> Side {
    let page_wide = first.0 > first.1;
    // Upright paper.
    let (code, w, h) = choices.paper_for(first);
    let (columns, rows) = grid(per, false);
    let landscape = choices.landscape.unwrap_or(match (is_handout, per) {
        (true, _) => false,
        (false, 1) => page_wide,
        // Two upright pages lie side by side.
        (false, _) => (columns != rows) != page_wide,
    });
    let (w, h) = if landscape { (h, w) } else { (w, h) };
    let sheet = Sheet {
        code,
        width: w.min(h),
        height: w.max(h),
        landscape,
    };
    let sheet = match landscape {
        // Paper wider than high that is not turned, such as an envelope.
        false if w > h => Sheet {
            width: w,
            height: h,
            ..sheet
        },
        _ => sheet,
    };
    let mut side = Side {
        sheet,
        pages: Vec::new(),
        lines: Vec::new(),
        notes: None,
    };
    let whole = Rect::new(0.0, 0.0, w, h);
    let margin = |edge: f32| Rect::new(edge, edge, w - 2.0 * edge, h - 2.0 * edge);
    if choices.slides == Slides::Notes {
        let room = margin(2.0 * EDGE);
        let above = Rect::new(room.x, room.y, room.w, room.h * 0.45);
        let at = inside(first, above, f32::MAX);
        side.pages.push(Placed {
            page: group[0],
            at: Rect::new(at.x, room.y, at.w, at.h),
            frame: true,
        });
        let top = room.y + at.h + EDGE;
        side.notes = Some(Rect::new(room.x, top, room.w, room.y + room.h - top));
        return side;
    }
    if per == 1 && !is_handout {
        let at = match choices.size {
            Size::Usual => {
                let fits = first.0 <= w + 1.0 && first.1 <= h + 1.0;
                match fits {
                    // A smaller page keeps its corner, as in Word.
                    true => Rect::new(0.0, 0.0, first.0, first.1),
                    false => inside(first, whole, 1.0),
                }
            }
            Size::Fill => inside(first, whole, f32::MAX),
            Size::Percent(p) => {
                let s = f32::from(p) / 100.0;
                let (pw, ph) = (first.0 * s, first.1 * s);
                Rect::new((w - pw) / 2.0, (h - ph) / 2.0, pw, ph)
            }
        };
        side.pages.push(Placed {
            page: group[0],
            at,
            frame: false,
        });
        return side;
    }
    let room = margin(if is_handout { 2.0 * EDGE } else { EDGE });
    let (columns, rows) = match (is_handout, per) {
        (true, 3) => (2, 3),
        _ => grid(per, landscape),
    };
    let gap = if is_handout { LINES_GAP } else { GAP };
    let cell = (
        (room.w - gap * (columns - 1) as f32) / columns as f32,
        (room.h - gap * (rows - 1) as f32) / rows as f32,
    );
    let place = |column: usize, row: usize| {
        Rect::new(
            room.x + column as f32 * (cell.0 + gap),
            room.y + row as f32 * (cell.1 + gap),
            cell.0,
            cell.1,
        )
    };
    for (i, &page) in group.iter().enumerate() {
        let cell = match (is_handout, per) {
            (true, 3) => {
                side.lines.push(place(1, i));
                place(0, i)
            }
            _ => place(i % columns, i / columns),
        };
        side.pages.push(Placed {
            page,
            at: inside(pages[page], cell, f32::MAX),
            frame: is_handout,
        });
    }
    side
}

#[cfg(test)]
mod tests {
    use super::*;

    const A4: (f32, f32) = (595.0, 842.0);

    #[test]
    fn typed_pages_are_read() {
        let read = |t| pages_typed(t, 10);
        assert_eq!(read("2-5, 8"), Ok(vec![1, 2, 3, 4, 7]));
        assert_eq!(read(" 3 "), Ok(vec![2]));
        assert_eq!(read("२-४"), Ok(vec![1, 2, 3]));
        assert_eq!(read("9-"), Ok(vec![8, 9]));
        assert_eq!(read("-2"), Ok(vec![0, 1]));
        assert_eq!(read("5-3"), Ok(vec![4, 3, 2]));
        // What is there of a longer range.
        assert_eq!(read("9-50"), Ok(vec![8, 9]));
        for wrong in ["", ",", "0", "11", "a", "2-x", "1.5"] {
            let e = read(wrong).unwrap_err();
            assert!(e.contains("between 1 and 10"), "{wrong}: {e}");
        }
        assert!(pages_typed("1-99999999999999999999", 3).is_ok());
    }

    #[test]
    fn a_page_goes_on_its_own_paper_as_it_is() {
        let all = sides(&Choices::default(), &[A4, (842.0, 595.0)], 0).unwrap();
        assert_eq!(all.len(), 2);
        assert!(!all[0].sheet.landscape && all[1].sheet.landscape);
        assert_eq!((all[1].sheet.width, all[1].sheet.height), A4);
        assert_eq!(all[1].pages[0].at, Rect::new(0.0, 0.0, 842.0, 595.0));
    }

    #[test]
    fn a_page_larger_than_the_paper_gets_smaller() {
        let mut choices = Choices {
            paper: Some((11, 420.0, 595.0)),
            ..Default::default()
        };
        let at = |c: &Choices| sides(c, &[A4], 0).unwrap()[0].pages[0].at;
        let small = at(&choices);
        assert!((small.w - 420.0).abs() < 0.5 && small.h <= 595.0);
        choices.paper = Some((8, 842.0, 1191.0));
        assert_eq!(at(&choices).w, 595.0);
        choices.size = Size::Fill;
        assert!((at(&choices).w - 842.0).abs() < 1.0);
        choices.size = Size::Percent(50);
        assert_eq!(at(&choices).w, 297.5);
    }

    #[test]
    fn pages_share_a_sheet_without_touching() {
        for (n, sheets) in [(2u8, 5), (4, 3), (6, 2), (9, 1), (16, 1)] {
            let choices = Choices {
                per_sheet: n,
                ..Default::default()
            };
            let all = sides(&choices, &[A4; 9], 0).unwrap();
            assert_eq!(all.len(), sheets);
            let side = &all[0];
            // Two and six upright pages want a sheet that lies.
            assert_eq!(side.sheet.landscape, matches!(n, 2 | 6));
            let (w, h) = match side.sheet.landscape {
                true => (842.0, 595.0),
                false => A4,
            };
            for (i, a) in side.pages.iter().enumerate() {
                assert_eq!(a.page, i);
                assert!(a.at.x > 0.0 && a.at.x + a.at.w < w);
                assert!(a.at.y > 0.0 && a.at.y + a.at.h < h);
                for b in &side.pages[i + 1..] {
                    let apart = a.at.x + a.at.w <= b.at.x
                        || b.at.x + b.at.w <= a.at.x
                        || a.at.y + a.at.h <= b.at.y
                        || b.at.y + b.at.h <= a.at.y;
                    assert!(apart);
                }
            }
        }
    }

    #[test]
    fn handouts_have_lines_and_notes_pages_room() {
        let slide = (960.0, 540.0);
        let paper = Some((9, 595.0, 842.0));
        let mut choices = Choices {
            slides: Slides::Handout(3),
            paper,
            ..Default::default()
        };
        let all = sides(&choices, &[slide; 4], 0).unwrap();
        assert_eq!(
            (all.len(), all[0].lines.len(), all[1].lines.len()),
            (2, 3, 1)
        );
        assert!(!all[0].sheet.landscape && all[0].pages[0].frame);
        assert!(all[0].lines[0].x > all[0].pages[0].at.x + all[0].pages[0].at.w);
        choices.slides = Slides::Notes;
        let all = sides(&choices, &[slide; 4], 0).unwrap();
        let notes = all[3].notes.unwrap();
        let at = all[3].pages[0].at;
        assert!(notes.y > at.y + at.h && notes.h > 300.0);
        choices.which = Which::Current;
        assert_eq!(sides(&choices, &[slide; 4], 2).unwrap()[0].pages[0].page, 2);
        assert!(sides(&choices, &[], 0).is_err());
    }
}
