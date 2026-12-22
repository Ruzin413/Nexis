//! Captions of pictures and tables, and the table that lists them.

use ed_model::doc::{BlockId, Container, NumFormat, ParaProp, Pos};
use ed_model::doc_ops::DocOp;
use ed_text::Shaper;

use super::DocEditor;
use super::core::Core;
use super::edit::Plan;

/// Labels offered in every document, beside those that it has.
const LABELS: [&str; 5] = ["Figure", "Table", "Equation", "चित्र", "तालिका"];

/// What a caption would be for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptionFor {
    Object,
    Table,
    /// The paragraph with the caret.
    Paragraph,
}

impl<S: Shaper> Core<S> {
    /// The block that a caption would stand by: the paragraph of the chosen
    /// object, the table with the caret or its paragraph.
    fn captioned(&self) -> (BlockId, CaptionFor) {
        if let Some(at) = self.chosen_object() {
            return (at.block, CaptionFor::Object);
        }
        let mut block = self.ordered().0.block;
        let mut table = None;
        while let Some(Container::Cell(c)) = self.doc.parent(block)
            && let Some(t) = self.doc.cell_table(c)
        {
            table = Some(t);
            block = t;
        }
        match table {
            Some(t) => (t, CaptionFor::Table),
            None => (block, CaptionFor::Paragraph),
        }
    }
}

impl<S: Shaper> DocEditor<S> {
    pub fn caption_for(&self) -> CaptionFor {
        self.core.captioned().1
    }

    /// The labels to choose from, those of this document first.
    pub fn caption_labels(&self) -> Vec<String> {
        let mut out = self.core.doc.caption_labels();
        for l in LABELS {
            if !out.iter().any(|o| o == l) {
                out.push(l.into());
            }
        }
        out
    }

    /// Whether there are captions that a table could list.
    pub fn has_captions(&self) -> bool {
        !self.core.doc.caption_labels().is_empty()
    }

    /// Puts a caption such as `Figure 1` and `text` above or below what is
    /// selected, and goes to its end. The captions after it count on.
    pub fn add_caption(&mut self, label: &str, text: &str, below: bool) -> bool {
        let label = label.trim();
        if label.is_empty() {
            return false;
        }
        let (near, _) = self.core.captioned();
        // Numbers as in the script of the label.
        let devanagari = label.contains(|c| ('\u{900}'..='\u{97F}').contains(&c));
        let format = match devanagari {
            true => NumFormat::Devanagari,
            false => NumFormat::Decimal,
        };
        let text = text.trim();
        let text = match text.chars().next() {
            None => String::new(),
            // As people write it: "Figure 1: The team".
            Some(c) if c.is_alphanumeric() => format!(": {text}"),
            Some(_) => format!(" {text}"),
        };
        let doc = &mut self.core.doc;
        let made = doc.insert_caption(near, below, label, &format, &text);
        let Ok((id, mut ops)) = made else {
            return false;
        };
        self.core.mark_new(&mut ops);
        // The page never ends between the two.
        let first = if below { near } else { id };
        if !below || self.core.doc.paragraph(near).is_some() {
            ops.push(DocOp::FormatParagraph {
                block: first,
                props: vec![ParaProp::KeepNext(Some(true))],
            });
        }
        if !self.step_with_numbers("Caption", Plan::new(ops, self.core.sel)) {
            return false;
        }
        let end = Pos::new(id, self.core.para_text(id).len());
        self.select_range(end, end);
        true
    }

    /// Puts a table of all captions with a label at the caret.
    pub fn insert_figures(&mut self, label: &str, title: Option<&str>) -> bool {
        let code = ed_model::doc::Doc::figures_code(label);
        self.insert_contents_of("Table of figures", title, &code)
    }
}

#[cfg(test)]
mod tests {
    use super::super::header_tests::{doc, editor};
    use super::*;
    use ed_model::doc::OBJECT;

    type Ed = DocEditor<ed_text::FakeShaper>;

    fn lines(e: &Ed) -> Vec<String> {
        let doc = e.doc();
        let text = |b: &BlockId| Some(doc.paragraph(*b)?.text.text.replace(OBJECT, ""));
        doc.body().iter().filter_map(text).collect()
    }

    fn put(e: &mut Ed, para: usize) {
        let b = e.doc().body()[para];
        e.select_range(Pos::new(b, 0), Pos::new(b, 0));
    }

    #[test]
    fn captions_count_and_make_room_for_new_ones() {
        let mut e = editor(doc(3));
        let before = e.doc().clone();
        assert_eq!(e.caption_labels()[..2], ["Figure", "Table"]);
        assert!(!e.has_captions());
        put(&mut e, 2);
        assert!(e.add_caption("Figure", "the end", true));
        assert_eq!(lines(&e)[3], "Figure 1: the end");
        assert_eq!(e.selection().head.block, e.doc().body()[3]);
        put(&mut e, 0);
        assert!(e.add_caption("Figure", "", false));
        assert_eq!(lines(&e)[0], "Figure 1");
        assert_eq!(lines(&e)[4], "Figure 2: the end");
        // One step each.
        e.undo();
        assert_eq!(lines(&e)[3], "Figure 1: the end");
        e.undo();
        assert_eq!(*e.doc(), before);
    }

    #[test]
    fn a_table_gets_its_caption_outside_and_labels_have_their_digits() {
        let mut e = editor(doc(2));
        e.insert_table(2, 2);
        assert_eq!(e.caption_for(), CaptionFor::Table);
        assert!(e.add_caption("तालिका", "जनसंख्या", false));
        let doc = e.doc();
        let t = doc.body().iter().position(|b| doc.table(*b).is_some());
        let above = doc.body()[t.unwrap() - 1];
        let p = doc.paragraph(above).unwrap();
        assert_eq!(p.text.text.replace(OBJECT, ""), "तालिका १: जनसंख्या");
        assert_eq!(p.format.keep_next, Some(true));
        assert_eq!(e.caption_labels()[0], "तालिका");
    }

    #[test]
    fn a_table_lists_the_captions() {
        let mut e = editor(doc(3));
        for (para, text) in [(2, "second"), (0, "first")] {
            put(&mut e, para);
            assert!(e.add_caption("Figure", text, true));
        }
        put(&mut e, 0);
        assert!(e.insert_figures("Figure", Some("Figures")));
        let all = lines(&e);
        let at = all.iter().position(|l| l == "Figures").unwrap();
        assert_eq!(
            all[at + 1..at + 3],
            ["Figure 1: first\t1", "Figure 2: second\t1"]
        );
    }
}
