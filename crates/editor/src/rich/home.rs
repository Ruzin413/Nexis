//! What the Home tab does to text besides its plain formats: raised and
//! lowered letters, taking formats away, and sorting.

use std::cmp::Ordering;

use ed_model::doc::{BlockId, CharProp, ParaProp, Pos, Underline, VerticalAlign};
use ed_model::doc_ops::DocOp;
use ed_text::Shaper;

use super::core::Core;
use super::edit::Plan;
use super::underline::UnderlineLook;
use super::{DocEditor, Selection};

/// By what paragraphs are sorted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortBy {
    Text,
    /// The first number in each. Those without one come last.
    Number,
}

/// The first number in `text`, with the digits of either script.
fn number_in(text: &str) -> Option<f64> {
    let digit = |c: char| match c {
        '\u{966}'..='\u{96F}' => char::from_digit(c as u32 - 0x966, 10),
        _ => Some(c).filter(char::is_ascii_digit),
    };
    let mut out = String::new();
    let mut before = None;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let next = chars.peek().and_then(|c| digit(*c)).is_some();
        match digit(c) {
            Some(d) => {
                if out.is_empty() && matches!(before, Some('-' | '\u{2212}')) {
                    out.push('-');
                }
                out.push(d);
            }
            None if out.is_empty() => before = Some(c),
            // Groups of digits, as in 1,25,000.
            None if c == ',' && next => {}
            None if c == '.' && next && !out.contains('.') => out.push('.'),
            None => break,
        }
    }
    out.parse().ok()
}

/// Letters before their signs and their size: "apple" is before "Banana".
fn by_text(a: &str, b: &str) -> Ordering {
    let key = |s: &str| {
        let letters = s.trim().chars().filter(|c| c.is_alphanumeric());
        letters.flat_map(char::to_lowercase).collect::<String>()
    };
    key(a).cmp(&key(b)).then_with(|| a.trim().cmp(b.trim()))
}

/// The places of `texts` in the order asked for. What has nothing to sort
/// by is at the end in both directions.
pub(super) fn sorted(texts: &[&str], by: SortBy, falling: bool) -> Vec<usize> {
    let turn = |o: Ordering| if falling { o.reverse() } else { o };
    let mut out: Vec<usize> = (0..texts.len()).collect();
    match by {
        SortBy::Text => out.sort_by(|a, b| {
            let (a, b) = (texts[*a], texts[*b]);
            let empty = a.trim().is_empty().cmp(&b.trim().is_empty());
            empty.then_with(|| turn(by_text(a, b)))
        }),
        SortBy::Number => {
            let keys: Vec<Option<f64>> = texts.iter().map(|t| number_in(t)).collect();
            out.sort_by(|a, b| match (keys[*a], keys[*b]) {
                (Some(a), Some(b)) => turn(a.total_cmp(&b)),
                (a, b) => a.is_none().cmp(&b.is_none()),
            });
        }
    }
    out
}

fn plain_text() -> Vec<CharProp> {
    use CharProp as P;
    vec![
        P::Style(None),
        P::Bold(None),
        P::BoldCs(None),
        P::Italic(None),
        P::ItalicCs(None),
        P::Underline(None),
        P::Strike(None),
        P::DoubleStrike(None),
        P::Font(None),
        P::FontEastAsia(None),
        P::FontCs(None),
        P::Size(None),
        P::SizeCs(None),
        P::Color(None),
        P::Highlight(None),
        P::Vertical(None),
        P::Kern(None),
        P::Ligatures(None),
        P::Spacing(None),
        P::Look(None),
    ]
}

/// All that a paragraph has besides its style.
fn plain_paragraph() -> Vec<ParaProp> {
    use ParaProp as P;
    vec![
        P::Align(None),
        P::SpaceBefore(None),
        P::SpaceAfter(None),
        P::LineSpacing(None),
        P::IndentLeft(None),
        P::IndentRight(None),
        P::IndentFirst(None),
        P::List(None),
        P::ListLevel(None),
        P::Tabs(None),
        P::Outline(None),
        P::KeepNext(None),
        P::KeepLines(None),
        P::PageBreakBefore(None),
        P::WidowControl(None),
        P::Contextual(None),
        P::NoLineNumbers(None),
        P::NoHyphens(None),
        P::Borders(None),
        P::Shading(None),
    ]
}

impl<S: Shaper> Core<S> {
    /// The selected paragraphs if they can change places: neighbours, and
    /// none of them the end of a section.
    fn sortable(&self) -> Option<Vec<BlockId>> {
        let all = self.selected_paras();
        let (first, last) = (*all.first()?, *all.last()?);
        let parent = self.doc.parent(first)?;
        let from = self.doc.index_of(first)?;
        let side_by_side = all.len() > 1
            && self.doc.parent(last) == Some(parent)
            && self.doc.children(parent)?.get(from..from + all.len())? == all;
        let ends = |b: &BlockId| self.doc.section_break(*b).is_some();
        (side_by_side && !all.iter().any(ends)).then_some(all)
    }
}

impl<S: Shaper> DocEditor<S> {
    /// Letters above the line, below it, or back on it when they are there.
    pub fn toggle_raised(&mut self, up: bool) {
        let align = match (self.char_state().raised, up) {
            (Some(true), true) | (Some(false), false) => VerticalAlign::Baseline,
            (_, true) => VerticalAlign::Superscript,
            (_, false) => VerticalAlign::Subscript,
        };
        let label = if up { "Superscript" } else { "Subscript" };
        self.format_chars(label, &[CharProp::Vertical(Some(align))]);
    }

    /// The line under the selected letters; `None` takes it away.
    pub fn set_underline(&mut self, look: Option<UnderlineLook>) {
        use UnderlineLook as U;
        let line = match look {
            None => Underline::None,
            Some(U::Plain) => Underline::Single,
            Some(U::Double) => Underline::Double,
            Some(U::Thick) => Underline::Thick,
            Some(U::Dotted) => Underline::Dotted,
            Some(U::Dashed) => Underline::Dash,
            Some(U::Wave) => Underline::Wave,
            Some(U::Words) => Underline::Words,
        };
        self.format_chars("Underline", &[CharProp::Underline(Some(line))]);
    }

    /// The selected letters look as their paragraph's style says.
    pub fn clear_letters(&mut self) {
        self.format_word("Clear formatting", &plain_text());
    }

    /// The paragraphs look as their style says.
    pub fn clear_paragraphs(&mut self) {
        self.format_paras("Clear formatting", plain_paragraph());
    }

    /// Takes all formats from the selected text. Whole paragraphs, and the
    /// one with the caret when nothing is selected, become plain text.
    pub fn clear_format(&mut self) {
        if let Some(paras) = self.chosen_text() {
            let mut props = vec![ParaProp::Style(None)];
            props.extend(plain_paragraph());
            return self.format_inside("Clear formatting", &paras, &plain_text(), &props);
        }
        let (a, b) = self.core.ordered();
        let paras = self.core.selected_paras();
        let len = |b: BlockId| self.core.para_text(b).len();
        let whole = a == b || a.offset == 0 && b.offset == len(b.block) || paras.len() > 1;
        let mut ops = Vec::new();
        if whole {
            let mut props = vec![ParaProp::Style(None)];
            props.extend(plain_paragraph());
            ops = self.core.para_ops(paras, &props);
        }
        let (from, to) = match a == b {
            true => (Pos::new(a.block, 0), Pos::new(a.block, len(a.block))),
            false => (a, b),
        };
        ops.extend(self.core.char_ops(from, to, &plain_text()));
        self.core.pending = None;
        let _ = self.apply_ops("Clear formatting", ops);
    }

    /// Whether [`Self::sort`] is for what is selected.
    pub fn can_sort(&self) -> bool {
        // Asked for every frame, so the ones between are not looked at.
        self.can_sort_in_cell() || self.core.table_of(self.core.sel.head.block).is_some()
    }

    fn can_sort_in_cell(&self) -> bool {
        let (a, b) = self.core.ordered();
        a.block != b.block && self.core.doc.parent(a.block) == self.core.doc.parent(b.block)
    }

    /// Puts the selected paragraphs in order. In a table these are its rows,
    /// by the column with the caret: the selected ones, or all below the
    /// first, which has the names of the columns.
    pub fn sort(&mut self, by: SortBy, falling: bool) -> bool {
        if !self.can_sort_in_cell() && self.core.table_of(self.core.sel.head.block).is_some() {
            return self.sort_rows(by, falling);
        }
        let Some(all) = self.core.sortable() else {
            return false;
        };
        let doc = &self.core.doc;
        let (Some(parent), Some(first)) = (doc.parent(all[0]), doc.index_of(all[0])) else {
            return false;
        };
        let before = first
            .checked_sub(1)
            .and_then(|i| doc.children(parent)?.get(i).copied());
        let texts: Vec<&str> = all.iter().map(|b| self.core.para_text(*b)).collect();
        let order = sorted(&texts, by, falling);
        let wanted: Vec<BlockId> = order.into_iter().map(|i| all[i]).collect();
        if wanted == all {
            return true;
        }
        // They stay selected.
        let last = wanted[wanted.len() - 1];
        let chosen = Selection {
            anchor: Pos::new(wanted[0], 0),
            head: Pos::new(last, self.core.para_text(last).len()),
        };
        let mut after = before;
        let mut ops = Vec::with_capacity(wanted.len());
        for block in wanted {
            ops.push(DocOp::MoveBlocks {
                first: block,
                count: 1,
                parent,
                after,
            });
            after = Some(block);
        }
        self.history.end_merge();
        self.run("Sort", None, Plan::new(ops, chosen)).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use ed_model::doc::Align;
    use ed_text::FakeShaper;

    use super::super::table_design::TablePart;
    use super::*;

    type Ed = DocEditor<FakeShaper>;

    fn with(text: &str) -> Ed {
        let mut e = DocEditor::new(FakeShaper, ed_docx::blank());
        e.set_viewport(1000.0);
        e.insert_text(text, "");
        e
    }

    fn lines(e: &Ed) -> Vec<String> {
        let text = |b: &BlockId| e.doc().paragraph(*b).unwrap().text.text.clone();
        e.doc().body().iter().map(text).collect()
    }

    fn choose(e: &mut Ed, a: usize, b: usize) {
        let (a, b) = (e.doc().body()[a], e.doc().body()[b]);
        let len = e.doc().paragraph(b).unwrap().text.len();
        e.select_range(Pos::new(a, 0), Pos::new(b, len));
    }

    #[test]
    fn numbers_are_read_in_both_scripts() {
        assert_eq!(number_in("Rs. 1,25,000.50 only"), Some(125_000.5));
        assert_eq!(number_in("कक्षा १२."), Some(12.0));
        assert_eq!(number_in("at -4.5.6"), Some(-4.5));
        assert_eq!(number_in("none"), None);
    }

    #[test]
    fn paragraphs_are_sorted_by_text_and_by_number() {
        let mut e = with("Top\nbanana 10\nApple 9\n\nकमल १\ncherry\nEnd");
        let before = e.doc().clone();
        assert!(!e.can_sort());
        choose(&mut e, 1, 5);
        assert!(e.can_sort());
        assert!(e.sort(SortBy::Text, false));
        let sorted = ["Top", "Apple 9", "banana 10", "cherry", "कमल १", "", "End"];
        assert_eq!(lines(&e), sorted);
        e.undo();
        assert!(*e.doc() == before);
        choose(&mut e, 1, 5);
        assert!(e.sort(SortBy::Number, true));
        let sorted = ["Top", "banana 10", "Apple 9", "कमल १", "", "cherry", "End"];
        assert_eq!(lines(&e), sorted);
    }

    #[test]
    fn rows_of_a_table_are_sorted_by_the_column_of_the_caret() {
        let mut e = with("");
        assert!(e.insert_table(4, 2));
        for (i, t) in ["Name", "Age", "Sita", "30", "Asha", "४", "Bir", "121"]
            .iter()
            .enumerate()
        {
            if i > 0 {
                e.tab(false);
            }
            e.type_text(t);
        }
        let texts = |e: &Ed| -> Vec<String> {
            let doc = e.doc();
            let all = doc.blocks_in_order().into_iter();
            let text = |b| Some(doc.paragraph(b)?.text.text.clone());
            all.filter_map(text).filter(|t| !t.is_empty()).collect()
        };
        let before = texts(&e);
        assert!(e.can_sort());
        // The caret is in the second column.
        assert!(e.sort(SortBy::Number, false));
        let wanted = ["Name", "Age", "Asha", "४", "Sita", "30", "Bir", "121"];
        assert_eq!(texts(&e), wanted);
        e.undo();
        assert_eq!(texts(&e), before);
        // A total row stays below the others.
        e.toggle_table_part(TablePart::TotalRow);
        assert!(e.sort(SortBy::Number, true));
        let wanted = ["Name", "Age", "Sita", "30", "Asha", "४", "Bir", "121"];
        assert_eq!(texts(&e), wanted);
        // Without a header row the first one is sorted, too.
        e.toggle_table_part(TablePart::TotalRow);
        e.toggle_table_part(TablePart::HeaderRow);
        assert!(e.sort(SortBy::Number, true));
        assert_eq!(texts(&e)[..4], ["Bir", "121", "Sita", "30"]);
    }

    #[test]
    fn sorted_paragraphs_stay_selected() {
        let mut e = with("pear\napple\nmango");
        let b = e.doc().body().to_vec();
        e.select_range(Pos::new(b[0], 0), Pos::new(b[2], 5));
        assert!(e.sort(SortBy::Text, false));
        assert_eq!(e.doc().body(), [b[1], b[2], b[0]]);
        let (from, to) = e.core.ordered();
        assert_eq!((from, to), (Pos::new(b[1], 0), Pos::new(b[0], 4)));
    }

    #[test]
    fn a_paragraph_the_selection_only_reaches_is_left_alone() {
        let mut e = with("one\ntwo\nthree");
        let b = e.doc().body().to_vec();
        e.select_range(Pos::new(b[0], 1), Pos::new(b[2], 0));
        assert_eq!(e.core.selected_paras(), b[..2]);
        e.select_range(Pos::new(b[0], 1), Pos::new(b[2], 1));
        assert_eq!(e.core.selected_paras(), b);
    }

    #[test]
    fn letters_go_up_and_down_and_back() {
        let mut e = with("H2O");
        let b = e.doc().body()[0];
        e.select_range(Pos::new(b, 1), Pos::new(b, 2));
        assert_eq!(e.char_state().raised, None);
        e.toggle_raised(false);
        assert_eq!(e.char_state().raised, Some(false));
        e.toggle_raised(true);
        assert_eq!(e.char_state().raised, Some(true));
        e.toggle_raised(true);
        assert_eq!(e.char_state().raised, None);
    }

    #[test]
    fn formats_are_taken_away_but_links_stay() {
        let mut e = with("one two\nthree");
        let b = e.doc().body()[0];
        choose(&mut e, 0, 1);
        e.toggle_bold();
        e.set_align(Align::Center);
        e.set_size(20.0);
        // Only the letters of a part.
        e.select_range(Pos::new(b, 0), Pos::new(b, 3));
        e.clear_format();
        assert!(!e.char_state().bold);
        assert_eq!(e.para_state().align, Some(Align::Center));
        e.select_range(Pos::new(b, 5), Pos::new(b, 5));
        assert!(e.char_state().bold);
        // The caret alone: its whole paragraph, but not the next.
        e.clear_format();
        assert!(!e.char_state().bold);
        assert_ne!(e.para_state().align, Some(Align::Center));
        let next = Pos::new(e.doc().body()[1], 2);
        e.select_range(next, next);
        assert!(e.char_state().bold);
        e.clear_paragraphs();
        assert!(e.char_state().bold);
        assert_ne!(e.para_state().align, Some(Align::Center));
    }
}
