//! What an editor on a copy did, to be done elsewhere.

use ed_model::doc_ops::DocOp;
use ed_text::Shaper;

use super::{DocEditor, EdOp};

impl<S: Shaper> DocEditor<S> {
    /// All that was changed since this editor began, as operations that do
    /// the same to the document it began with.
    pub fn into_ops(mut self) -> Vec<DocOp> {
        let steps = self.history.take_forward(&mut self.core);
        let steps = steps.unwrap_or_default().into_iter();
        // Where the caret was says nothing elsewhere.
        let ops = steps.filter_map(|op| match op {
            EdOp::Doc(op) => Some(*op),
            EdOp::Select(_) => None,
        });
        ops.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::header_tests::{doc, editor};
    use ed_model::doc::SectionStart;
    use ed_model::history::Document;

    #[test]
    fn what_was_done_on_a_copy_can_be_done_again() {
        let before = doc(4);
        let mut e = editor(before.clone());
        let first = e.doc().body()[1];
        e.select_range(
            ed_model::doc::Pos::new(first, 0),
            ed_model::doc::Pos::new(first, 0),
        );
        e.insert_text("नेपाल ", "Typing");
        assert!(e.insert_section_break(SectionStart::NextPage));
        e.undo();
        e.insert_text("2026 ", "Typing");
        e.page_break();
        let after = e.doc().clone();
        let ops = e.into_ops();
        let mut again = before.clone();
        for op in &ops {
            again.apply(op).unwrap();
        }
        assert_eq!(again.body(), after.body());
        let texts = |d: &ed_model::doc::Doc| -> Vec<String> {
            let all = d.body().iter().filter_map(|b| d.paragraph(*b));
            all.map(|p| p.text.text.to_string()).collect()
        };
        assert_eq!(texts(&again), texts(&after));
        assert!(!ops.is_empty() && editor(before).into_ops().is_empty());
    }
}
