//! What the selected paragraphs have in common, for the ribbon and the
//! paragraph dialog.

use ed_model::doc::{Align, LineSpacing, ParaFormat, ParaProp, Twips};
use ed_text::Shaper;

use super::DocEditor;

/// More paragraphs than this are not looked through at every movement.
const MOST: usize = 500;

/// The look of the selected paragraphs, styles included; `None` where they
/// differ.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParaLook {
    pub align: Option<Align>,
    pub left: Option<Twips>,
    pub right: Option<Twips>,
    /// Of the first line from the others: negative when it hangs out.
    pub first: Option<Twips>,
    pub before: Option<Twips>,
    pub after: Option<Twips>,
    pub spacing: Option<LineSpacing>,
    pub no_line_numbers: Option<bool>,
    pub no_hyphens: Option<bool>,
    pub contextual: Option<bool>,
    pub keep_next: Option<bool>,
    pub keep_lines: Option<bool>,
    pub page_break_before: Option<bool>,
    pub widow_control: Option<bool>,
}

impl ParaLook {
    fn of(f: &ParaFormat) -> Self {
        let on = |v: Option<bool>| Some(v.unwrap_or(false));
        ParaLook {
            align: Some(f.align.clone().unwrap_or(Align::Left)),
            left: Some(f.indent_left.unwrap_or(0)),
            right: Some(f.indent_right.unwrap_or(0)),
            first: Some(f.indent_first.unwrap_or(0)),
            before: Some(f.space_before.unwrap_or(0)),
            after: Some(f.space_after.unwrap_or(0)),
            spacing: Some(f.line_spacing.unwrap_or(LineSpacing::Auto(240))),
            no_line_numbers: on(f.no_line_numbers),
            no_hyphens: on(f.no_hyphens),
            contextual: on(f.contextual),
            keep_next: on(f.keep_next),
            keep_lines: on(f.keep_lines),
            page_break_before: on(f.page_break_before),
            widow_control: Some(f.avoids_widows()),
        }
    }

    /// Only what `other` has too.
    fn shared(self, other: &ParaLook) -> Self {
        fn same<T: PartialEq + Clone>(a: Option<T>, b: &Option<T>) -> Option<T> {
            a.filter(|a| b.as_ref() == Some(a))
        }
        ParaLook {
            align: same(self.align, &other.align),
            left: same(self.left, &other.left),
            right: same(self.right, &other.right),
            first: same(self.first, &other.first),
            before: same(self.before, &other.before),
            after: same(self.after, &other.after),
            spacing: same(self.spacing, &other.spacing),
            no_line_numbers: same(self.no_line_numbers, &other.no_line_numbers),
            no_hyphens: same(self.no_hyphens, &other.no_hyphens),
            contextual: same(self.contextual, &other.contextual),
            keep_next: same(self.keep_next, &other.keep_next),
            keep_lines: same(self.keep_lines, &other.keep_lines),
            page_break_before: same(self.page_break_before, &other.page_break_before),
            widow_control: same(self.widow_control, &other.widow_control),
        }
    }
}

impl<S: Shaper> DocEditor<S> {
    pub fn paragraph_look(&self) -> ParaLook {
        let doc = &self.core.doc;
        let paras = self.core.selected_paras();
        let mut looks = paras
            .iter()
            .take(MOST)
            .filter_map(|b| doc.paragraph(*b))
            .map(|p| ParaLook::of(&doc.resolve_para(&p.format)));
        let first = looks.next().unwrap_or_default();
        looks.fold(first, |a, b| a.shared(&b))
    }

    /// Formats the selected paragraphs, as one undo step.
    pub fn set_paragraph(&mut self, props: Vec<ParaProp>) {
        self.format_paras("Paragraph", props);
    }
}
