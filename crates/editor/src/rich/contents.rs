//! Tables of contents, and what fields such as page references show.

use std::collections::HashMap;

use ed_model::doc::{BlockId, Container, Doc, OBJECT, PAGE_BREAK, Pos};
use ed_model::doc_ops::{DocOp, DocTarget};
use ed_model::suggest::Inspect;
use ed_text::Shaper;

use super::DocEditor;
use super::core::{Core, Geom};
use super::edit::Plan;
use super::para::ParaLayout;

/// Undo merge key: the table and then its page numbers are one step.
const CONTENTS: u64 = 4;

impl<S: Shaper> Core<S> {
    /// The number of the page every paragraph of the body starts on. Lays
    /// the whole text out.
    pub(crate) fn page_labels(&mut self) -> HashMap<BlockId, String> {
        self.on_sheets(|c| {
            let mut out = HashMap::new();
            for i in 0..c.items.len() {
                c.ensure_item(i);
                let id = c.items[i].id;
                let top = c.item_top(i);
                let first = match &c.items[i].geom {
                    Some(Geom::Para) => {
                        // Its words may begin after a page break, and that
                        // after a bookmark.
                        let text = c.doc.paragraph(id).map_or("", |p| &p.text.text);
                        let words =
                            text.len() - text.trim_start_matches([PAGE_BREAK, OBJECT]).len();
                        let line = |l: &ParaLayout| {
                            let of = l.lines.iter().find(|l| l.end > words);
                            of.or(l.lines.first()).map_or(0.0, |l| l.top)
                        };
                        c.layouts.get(&id).map_or(0.0, |l| line(l))
                    }
                    _ => 0.0,
                };
                let label = c.strip_number(c.strip_of(top + first as f64)).to_string();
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
        let code = Doc::toc_code(1..=3);
        self.insert_contents_of("Table of contents", Some(title), &code)
    }

    /// Puts the table that a field code describes at the caret.
    pub(crate) fn insert_contents_of(
        &mut self,
        label: &str,
        title: Option<&str>,
        code: &str,
    ) -> bool {
        self.insert_list(label, |doc, after, page| {
            doc.insert_toc(after, title, code, page).ok().map(|m| m.1)
        })
    }

    /// Puts a list with pages, which `make` creates after a block of the
    /// body, at the caret.
    pub(crate) fn insert_list(
        &mut self,
        label: &str,
        make: impl FnOnce(
            &mut Doc,
            Option<BlockId>,
            &dyn Fn(Pos) -> Option<String>,
        ) -> Option<Vec<DocOp>>,
    ) -> bool {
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
        let Some(ops) = make(&mut self.core.doc, after, &page) else {
            return false;
        };
        let after = self.core.sel;
        let plan = Plan {
            then: ops,
            ..Plan::new(Vec::new(), after)
        };
        self.history.end_merge();
        let done = self.run(label, Some(CONTENTS), plan).is_ok();
        // It has moved the headings.
        self.refresh_fields(label);
        self.history.end_merge();
        done
    }

    /// Applies `plan` and works out the numbers of captions again, and what
    /// refers to them, as one step. Page numbers stay as they are.
    pub(crate) fn step_with_numbers(&mut self, label: &str, plan: Plan) -> bool {
        self.core.composition = None;
        self.history.end_merge();
        let done = self.run(label, Some(CONTENTS), plan).is_ok();
        if done {
            let plan = Plan {
                then: self.core.doc.update_fields(&|_| None),
                ..Plan::new(Vec::new(), self.core.sel)
            };
            let _ = self.run(label, Some(CONTENTS), plan);
        }
        self.history.end_merge();
        done
    }

    /// Works out again what contents tables, captions and references show.
    pub fn update_fields(&mut self) {
        self.history.end_merge();
        let sources = self.core.doc.update_sources();
        self.refresh_step("Update fields", sources);
        let info = self.core.doc.update_properties();
        self.refresh_step("Update fields", info);
        self.refresh_fields("Update fields");
        self.history.end_merge();
    }

    /// Whether something in the document counts pages of others.
    fn has_contents(&self) -> bool {
        let fields = self.core.doc.fields();
        fields.iter().any(|f| f.name() == "TOC")
    }

    /// Whether what a table of contents says is right, or there is none. One
    /// that the user left old, or changed by hand, stays as it is.
    pub fn contents_are_right(&mut self) -> bool {
        if self.contents_wait || !self.has_contents() {
            return true;
        }
        self.lay_out_all();
        let labels = self.core.page_labels();
        let page = |p: Pos| labels.get(&p.block).cloned();
        self.core.doc.update_fields(&page).is_empty()
    }

    /// Brings a table of contents up to date after the last step, as part
    /// of it: what the step brought in may have moved the headings. For one
    /// that was right before. Not where that would change what is in
    /// `busy`, on which suggestions still wait.
    pub fn renew_contents(&mut self, busy: &[DocTarget]) {
        let keep = self.history.steps();
        if keep == 0 || !self.has_contents() {
            return;
        }
        let label = self.history.undo_label().unwrap_or_default().to_owned();
        // A table that gets longer moves the headings once more.
        for _ in 0..2 {
            self.lay_out_all();
            let labels = self.core.page_labels();
            let page = |p: Pos| labels.get(&p.block).cloned();
            let doc = &self.core.doc;
            let ops = doc.update_fields(&page);
            let waits = |op: &DocOp| doc.targets(op).iter().any(|t| busy.contains(t));
            self.contents_wait = ops.iter().any(waits);
            if ops.is_empty() || self.contents_wait || !self.refresh_step(&label, ops) {
                break;
            }
        }
        self.history.end_merge();
        self.history.join_steps(keep - 1, label);
    }

    fn refresh_fields(&mut self, label: &str) {
        let dates = self.core.doc.update_dates(&self.moment());
        if !self.refresh_step(label, dates) {
            return;
        }
        // A table that gets longer moves the headings once more.
        for _ in 0..2 {
            self.lay_out_all();
            let labels = self.core.page_labels();
            let page = |p: Pos| labels.get(&p.block).cloned();
            let ops = self.core.doc.update_fields(&page);
            if ops.is_empty() {
                break;
            }
            if !self.refresh_step(label, ops) {
                return;
            }
        }
        // The index last, as it stands behind what it lists.
        self.lay_out_all();
        let labels = self.core.page_labels();
        let page = |p: Pos| labels.get(&p.block).cloned();
        let index = self.core.doc.update_index(&page);
        let laws = self.core.doc.update_authorities(&page);
        self.refresh_step(label, index);
        self.refresh_step(label, laws);
    }

    /// One of several steps that are undone together.
    fn refresh_step(&mut self, label: &str, ops: Vec<DocOp>) -> bool {
        if ops.is_empty() {
            return true;
        }
        let plan = Plan {
            then: ops,
            ..Plan::new(Vec::new(), self.core.sel)
        };
        self.run(label, Some(CONTENTS), plan).is_ok()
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
