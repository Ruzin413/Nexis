//! Justified lines take one more word when their spaces can be a little
//! narrower. The two numbers are measured in Word, to a tenth of a percent.

use ed_model::doc::Align;

use super::para::{EPS, ParaLayout, visible};

/// The part of its width that a space may lose.
const NARROWER: f32 = 0.25;
/// Without the word each space would be wider by at least this many times
/// what it loses with the word.
const RATHER: f32 = 2.0;

impl ParaLayout {
    /// The end of a line from `s` on, `avail` wide, that would end at `end`
    /// with its spaces as they are.
    pub(crate) fn narrowed_end(&self, text: &str, s: usize, end: usize, avail: f32) -> usize {
        let g = &self.geometry;
        if !g.narrows || g.align != Align::Justify || text[s..end].contains('\t') {
            return end;
        }
        let x0 = self.x(text, s);
        let spaces = |to: usize| text[s..to].bytes().filter(|b| *b == b' ').count() as f32;
        let kept = s + visible(&text[s..end]);
        let free = avail - (self.x(text, kept) - x0) - self.dash_width(text, s, end).unwrap_or(0.0);
        let forced = self.forced.get(self.forced.partition_point(|&f| f <= s));
        let mut best = end;
        for &b in &self.breaks[self.breaks.partition_point(|&b| b <= end)..] {
            let shown = s + visible(&text[s..b]);
            let dash = self.dash_width(text, s, b).unwrap_or(0.0);
            let over = self.x(text, shown) - x0 + dash - avail;
            // Wider than all its spaces: no need to count them.
            if over > avail * NARROWER
                || forced.is_some_and(|f| b > *f)
                || text[end..b].contains('\t')
            {
                break;
            }
            if self.stops.binary_search(&b).is_err() {
                continue;
            }
            let wide: f32 = text[s..shown]
                .match_indices(' ')
                .map(|(i, _)| self.x(text, s + i + 1) - self.x(text, s + i))
                .sum();
            if over > wide * NARROWER {
                break;
            }
            let (now, before) = (spaces(shown), spaces(kept));
            if now > 0.0 && free * now >= RATHER * over * before - EPS {
                best = b;
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use ed_model::doc::ParaProp;
    use ed_text::TextShaper;

    use super::super::DocEditor;
    use super::*;

    /// The first line, and what each of its spaces is wider than in the font.
    fn first_line(text: &str, room: f32, align: Align) -> (String, f32) {
        first_line_in(Some(15), text, room, align)
    }

    fn first_line_in(version: Option<u8>, text: &str, room: f32, align: Align) -> (String, f32) {
        let mut doc = ed_docx::blank();
        doc.compat_mode = version;
        let mut e = DocEditor::new(TextShaper::bundled().unwrap(), doc);
        e.set_viewport(1000.0);
        e.insert_text(text, "");
        // The text of an A4 page is 9026 twips wide.
        let right = 9026 - (room * 20.0).round() as i32;
        e.set_paragraph(vec![
            ParaProp::Align(Some(align)),
            ParaProp::IndentRight(Some(right)),
        ]);
        e.lay_out_all();
        let l = &e.core.layouts[&e.core.items[0].id].lines[0];
        (text[l.start..l.end].to_string(), l.extra * 0.75)
    }

    /// Calibri 11: an n and a space, in points.
    const N: f32 = 1076.0 * 11.0 / 2048.0;
    const SPACE: f32 = 463.0 * 11.0 / 2048.0;

    #[test]
    fn a_word_is_taken_or_left_as_in_word() {
        // Words of so many letters before, letters of the last word; how much
        // of its width each space gives up in the last line that has the word
        // and in the first one that has not. From PDFs that Word made.
        for (count, long, last, fits, not) in [
            (4, 5, 9, 0.246, 0.251),
            (6, 5, 1, 0.2064, 0.2097),
            (8, 5, 1, 0.1506, 0.1531),
            (12, 3, 1, 0.0964, 0.098),
            (12, 3, 2, 0.166, 0.1677),
            (16, 3, 1, 0.0722, 0.0748),
            (16, 3, 3, 0.173, 0.1755),
            (24, 2, 4, 0.1467, 0.1492),
        ] {
            let before = vec!["n".repeat(long); count].join(" ");
            let line = format!("{before} {}", "n".repeat(last));
            let wide = (count * long + last) as f32 * N + count as f32 * SPACE;
            let room = |share: f32| wide - share * count as f32 * SPACE;
            for more in [" nnnnnn nnnnnnn nnnnnnn nnnnnnn", ""] {
                let text = format!("{line}{more}");
                let (got, extra) = first_line(&text, room(fits), Align::Justify);
                assert_eq!(got.trim_end(), line, "{count} {long} {last} {more}");
                assert!((extra + fits * SPACE).abs() < 0.02, "{extra} {fits}");
                let (got, extra) = first_line(&text, room(not), Align::Justify);
                assert_eq!(got.trim_end(), before, "{count} {long} {last} {more}");
                assert!(extra > 0.0);
            }
            let (got, _) = first_line(&line, room(0.03), Align::Left);
            assert_eq!(got.trim_end(), before);
        }
    }

    #[test]
    fn files_of_word_before_2013_keep_their_spaces() {
        let text = "nnnnn nnnnn nnnnn nnnnn nnnnnnnnn nnnnn";
        let room = 29.0 * N + 4.0 * SPACE * 0.8;
        let words = |version| {
            let (got, _) = first_line_in(version, text, room, Align::Justify);
            got.split_whitespace().count()
        };
        assert_eq!((words(Some(15)), words(Some(14)), words(None)), (5, 4, 4));
    }
}
