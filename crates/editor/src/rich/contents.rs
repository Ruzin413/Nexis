//! Tables of contents, and what fields such as page references show.

use std::collections::HashMap;

use ed_model::doc::{BlockId, Container, Doc, Pos};
use ed_text::Shaper;

use super::DocEditor;
use super::core::{Core, Geom};
use super::edit::Plan;

/// Undo merge key: the table and then its page numbers are one step.
const CONTENTS: u64 = 4;

impl<S: Shaper> Core<S> {
    /// The number of the page every paragraph of the body starts on. Lays
    /// the whole text out.
    fn page_labels(&mut self) -> HashMap<BlockId, String> {
        self.in_body(|c| {
            let mut out = HashMap::new();
            for i in 0..c.items.len() {
                c.ensure_item(i);
                let id = c.items[i].id;
                let top = c.item_top(i);
                let first = match &c.items[i].geom {
                    Some(Geom::Para) => c.layouts.get(&id).map_or(0.0, |l| l.lines[0].top),
                    _ => 0.0,
                };
                let label = c.page_number(c.page_of(top + first as f64)).to_string();
                for b in c.item_paras(id) {
                    out.insert(b, label.clone());
                }
            }
            out
        })
    }
}

impl<S: Shaper> DocEditor<S> {
    /// Puts a table of contents of the headings 1 to 3 at the caret.
    /// Returns false where there can be none.
    pub fn insert_contents(&mut self, title: &str) -> bool {
        self.close_header();
        let at = self.core.ordered().0;
        let doc = &self.core.doc;
        if doc.parent(at.block) != Some(Container::Body) {
            return false;
        }
        let after = match at.offset {
            0 => {
                let k = doc.body().iter().position(|b| *b == at.block);
                k.and_then(|k| k.checked_sub(1)).map(|k| doc.body()[k])
            }
            _ => Some(at.block),
        };
        self.lay_out_all();
        let labels = self.core.page_labels();
        let page = |p: Pos| labels.get(&p.block).cloned();
        let code = Doc::toc_code(1..=3);
        let made = self.core.doc.insert_toc(after, Some(title), &code, &page);
        let Ok((_, ops)) = made else {
            return false;
        };
        let after = self.core.sel;
        let plan = Plan {
            then: ops,
            ..Plan::new(Vec::new(), after)
        };
        self.history.end_merge();
        let done = self.run("Table of contents", Some(CONTENTS), plan).is_ok();
        // It has moved the headings.
        self.refresh_fields("Table of contents");
        self.history.end_merge();
        done
    }

    /// Works out again what contents tables, captions and references show.
    pub fn update_fields(&mut self) {
        self.history.end_merge();
        self.refresh_fields("Update fields");
        self.history.end_merge();
    }

    fn refresh_fields(&mut self, label: &str) {
        // A table that gets longer moves the headings once more.
        for _ in 0..2 {
            self.lay_out_all();
            let labels = self.core.page_labels();
            let page = |p: Pos| labels.get(&p.block).cloned();
            let ops = self.core.doc.update_fields(&page);
            if ops.is_empty() {
                return;
            }
            let plan = Plan {
                then: ops,
                ..Plan::new(Vec::new(), self.core.sel)
            };
            if self.run(label, Some(CONTENTS), plan).is_err() {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::header_tests::{doc, editor, printed};
    use super::*;
    use ed_model::doc::Pos;

    /// Every line that is on paper, by page.
    fn page_with(e: &mut DocEditor<ed_text::FakeShaper>, text: &str) -> Vec<usize> {
        e.lay_out_all();
        let has = |p: &Vec<(i32, String)>| p.iter().any(|l| l.1.trim() == text);
        let pages = printed(e);
        (1..)
            .zip(&pages)
            .filter(|p| has(p.1))
            .map(|p| p.0)
            .collect()
    }

    #[test]
    fn a_contents_table_has_the_pages_of_the_headings_and_leads_to_them() {
        let mut e = editor(doc(200));
        for (k, choice) in [
            (1, crate::rich::StyleChoice::Heading1),
            (60, crate::rich::StyleChoice::Heading2),
            (150, crate::rich::StyleChoice::Heading1),
        ] {
            let b = e.doc().body()[k];
            e.select_range(Pos::new(b, 0), Pos::new(b, 0));
            e.apply_style(choice);
        }
        let headings = e.doc().headings();
        assert_eq!(headings.len(), 3);
        let before = e.doc().clone();
        let b = e.doc().body()[0];
        e.select_range(Pos::new(b, 0), Pos::new(b, 0));
        assert!(e.insert_contents("Contents"));
        let check = |e: &mut DocEditor<ed_text::FakeShaper>| {
            for h in &headings {
                let line = e.doc().body().iter().find_map(|b| {
                    let text = &e.doc().paragraph(*b)?.text;
                    let text = text.text.replace('\u{FFFC}', "");
                    let (name, page) = text.split_once('\t')?;
                    (name == h.text).then(|| page.to_string())
                });
                let real = page_with(e, &h.text);
                // The heading itself; its line in the table goes on.
                assert_eq!(line, Some(real[real.len() - 1].to_string()), "{}", h.text);
            }
        };
        check(&mut e);
        // More text before the last heading, then an update.
        let b = headings[1].block;
        e.select_range(Pos::new(b, 0), Pos::new(b, 0));
        for _ in 0..60 {
            e.newline();
        }
        e.update_fields();
        check(&mut e);
        e.undo();
        while e.doc() != &before && e.undo() {}
        assert_eq!(e.doc(), &before);
    }
}
