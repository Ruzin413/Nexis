//! Mail merge: the fields in the text, whose values they show, and the
//! pages for labels and envelopes. The list of people is kept outside.

use std::ops::Range;
use std::sync::Arc;

use ed_model::doc::{
    BlockId, CharFormat, FIELD_IN, FIELD_OUT, Field, Inline, MailMerge, MergeRow, MergeRule,
    MergeStep, OBJECT, Pos, Recipients, RichText, unresolved,
};
use ed_model::doc_ops::{DocOp, LabelSize, MergeProblem};
use ed_text::Shaper;

use super::core::Core;
use super::edit::Plan;
use super::table_design::prefix;
use super::{DocEditor, Selection};

/// Undo merge key: looking at one person after the other is one step.
const PEOPLE: u64 = 40;

const MARK: usize = OBJECT.len_utf8();

/// The place behind the last object of a field.
fn after(f: &Field) -> Pos {
    match f.simple {
        true => f.end,
        false => Pos::new(f.end.block, f.end.offset + MARK),
    }
}

impl<S: Shaper> Core<S> {
    /// The parts of a paragraph that are fields of a mail merge, if they
    /// are to be shown.
    pub(crate) fn merge_ranges(&self, id: BlockId) -> Vec<Range<usize>> {
        if self.printing || !self.merge_shade {
            return Vec::new();
        }
        self.doc.merge_ranges(id)
    }
}

impl<S: Shaper> DocEditor<S> {
    pub fn mail_merge(&self) -> Option<&Arc<MailMerge>> {
        self.core.doc.mail_merge.as_ref()
    }

    /// Whether the fields of a mail merge have a grey ground.
    pub fn shades_merge(&self) -> bool {
        self.core.merge_shade
    }

    pub fn shade_merge(&mut self, on: bool) {
        self.core.merge_shade = on;
    }

    /// Sets what the merge is about, and lets the fields show it, as one
    /// step. Going from person to person joins the step before.
    pub fn set_merge(&mut self, label: &str, merge: Option<MailMerge>, data: &Recipients) -> bool {
        let old = self.core.doc.mail_merge.as_deref();
        let new = merge.map(Arc::new);
        // Only who is shown is different.
        let looks = old.zip(new.as_deref()).is_some_and(|(old, new)| {
            let same = MailMerge {
                at: new.at,
                preview: new.preview,
                ..old.clone()
            };
            same == *new
        });
        let mut ops = Vec::new();
        if old != new.as_deref() {
            ops.push(DocOp::SetMailMerge(new.clone()));
        }
        ops.extend(self.shown(new.as_deref(), data));
        if ops.is_empty() {
            return true;
        }
        self.core.composition = None;
        if !looks {
            self.history.end_merge();
        }
        let plan = Plan {
            then: ops,
            ..Plan::new(Vec::new(), self.core.sel)
        };
        let done = self.run(label, looks.then_some(PEOPLE), plan).is_ok();
        if !looks {
            self.history.end_merge();
        }
        done
    }

    fn shown(&self, merge: Option<&MailMerge>, data: &Recipients) -> Vec<DocOp> {
        let none = MailMerge::default();
        let m = merge.unwrap_or(&none);
        self.core.doc.show_merge(m, data, &m.chosen(data))
    }

    /// Lets the fields show the values of the list as it is now, after it
    /// was read again.
    pub fn refresh_merge(&mut self, data: &Recipients) -> bool {
        let ops = self.shown(self.core.doc.mail_merge.as_deref(), data);
        ops.is_empty() || {
            let plan = Plan {
                then: ops,
                ..Plan::new(Vec::new(), self.core.sel)
            };
            self.run("Mail merge", Some(PEOPLE), plan).is_ok()
        }
    }

    /// Puts a field in place of the selection. It shows the value of the
    /// person who is shown.
    pub fn insert_merge_field(&mut self, label: &str, code: &str, data: &Recipients) -> bool {
        let shown = self.field_shows(code, data);
        self.put_field(label, code, &shown)
    }

    fn field_shows(&self, code: &str, data: &Recipients) -> String {
        let names = || unresolved(code).unwrap_or_default();
        let Some(m) = self.core.doc.mail_merge.as_deref().filter(|m| m.preview) else {
            return names();
        };
        let row = MergeRow {
            merge: m,
            data,
            row: m.chosen(data).get(m.at).copied(),
            record: m.at + 1,
            sequence: 1,
        };
        match row.step(code) {
            Some(MergeStep::Text(text)) => text,
            Some(_) => String::new(),
            None => names(),
        }
    }

    /// The field of a mail merge that the caret is in or at.
    pub fn merge_field_here(&self) -> Option<Field> {
        let (a, b) = self.core.ordered();
        if a.block != b.block || self.core.doc.paragraph(a.block)?.text.objects.is_empty() {
            return None;
        }
        self.core.doc.merge_fields().into_iter().find(|f| {
            f.start.block == a.block
                && f.end.block == a.block
                && f.start.offset <= a.offset
                && b.offset <= after(f).offset
        })
    }

    /// The rule that the caret is in, as far as a dialog can change it.
    pub fn merge_rule_here(&self) -> Option<MergeRule> {
        MergeRule::read(&self.merge_field_here()?.code)
    }

    /// Puts another code in place of that of the field at the caret, or a
    /// new field when there is none.
    pub fn change_merge_field(&mut self, label: &str, code: &str, data: &Recipients) -> bool {
        let Some(f) = self.merge_field_here() else {
            return self.insert_merge_field(label, code, data);
        };
        let shown = self.field_shows(code, data);
        let format = CharFormat {
            origin: None,
            ..self
                .core
                .doc
                .paragraph(f.start.block)
                .and_then(|p| p.text.format_at(f.start.offset))
                .cloned()
                .unwrap_or_default()
        };
        let mut text = RichText::default();
        text.push_object(Inline::field_start(code), format.clone());
        text.push_str(&shown, format.clone());
        text.push_object(Inline::field_end(), format);
        let plan = self.core.plan_put(f.start, after(&f), text);
        self.put_step(label, plan)
    }

    /// Goes to a place that the check named.
    pub fn go_to_merge_field(&mut self, at: Pos) {
        let end = self
            .core
            .doc
            .merge_fields()
            .into_iter()
            .find(|f| f.start == at);
        let end = end.map_or(at, |f| after(&f));
        self.select_range(at, if end.block == at.block { end } else { at });
    }

    pub fn merge_problems(&self, data: &Recipients) -> Vec<MergeProblem> {
        let none = Arc::default();
        let m: &Arc<MailMerge> = self.core.doc.mail_merge.as_ref().unwrap_or(&none);
        self.core.doc.merge_problems(m, data, &m.chosen(data))
    }

    /// Makes the document a sheet of labels with an address in each, for
    /// the people of a list if there is one yet.
    pub fn make_labels(
        &mut self,
        size: &LabelSize,
        code: &str,
        merge: MailMerge,
        data: Option<&Recipients>,
    ) -> bool {
        self.close_header();
        let first = field_text(code);
        let p = prefix(&self.core.doc);
        let doc = &mut self.core.doc;
        let ops = doc.label_page(size, first, &p);
        if ops.is_empty() {
            return false;
        }
        let done = self.new_page("Labels", ops, Some(merge));
        if let Some(data) = data.filter(|_| done) {
            self.fill_labels("Labels", data);
        }
        self.history.end_merge();
        done
    }

    /// The same words in every label, for a sheet without a list.
    pub fn plain_labels(&mut self, size: &LabelSize, text: &str) -> bool {
        self.close_header();
        let p = prefix(&self.core.doc);
        let words = RichText::plain(&ed_model::doc::clean_text(text), CharFormat::default());
        let ops = self.core.doc.label_page(size, words, &p);
        if ops.is_empty() || !self.new_page("Labels", ops, None) {
            return false;
        }
        let ops = self.core.doc.copy_first_label(false);
        let done = self.join_step("Labels", ops);
        self.history.end_merge();
        done
    }

    /// Writes the first label into all others, each for the next person.
    pub fn update_labels(&mut self, data: &Recipients) -> bool {
        self.history.end_merge();
        let done = self.fill_labels("Update labels", data);
        self.history.end_merge();
        done
    }

    fn fill_labels(&mut self, label: &str, data: &Recipients) -> bool {
        let ops = self.core.doc.copy_first_label(true);
        if ops.is_empty() || !self.join_step(label, ops) {
            return false;
        }
        let ops = self.shown(self.core.doc.mail_merge.as_deref(), data);
        self.join_step(label, ops)
    }

    /// Whether the document begins with a sheet of labels.
    pub fn has_labels(&self) -> bool {
        self.core.doc.label_count() > 1
    }

    /// Puts an envelope before the text or in place of it. `to` is an
    /// address, or the code of a field with `merge`.
    pub fn insert_envelope(
        &mut self,
        size: (i32, i32),
        sender: &str,
        to: &str,
        merge: Option<MailMerge>,
        instead: bool,
    ) -> bool {
        self.close_header();
        let to = match merge {
            Some(_) => field_text(to),
            None => RichText::plain(&ed_model::doc::clean_text(to), CharFormat::default()),
        };
        let p = prefix(&self.core.doc);
        let ops = self.core.doc.envelope(size, sender, to, instead, &p);
        self.new_page("Envelope", ops, merge)
    }

    fn new_page(&mut self, label: &str, mut ops: Vec<DocOp>, merge: Option<MailMerge>) -> bool {
        self.core.composition = None;
        self.history.end_merge();
        if let Some(m) = merge {
            ops.push(DocOp::SetMailMerge(Some(Arc::new(m))));
        }
        let done = self.join_step(label, ops);
        if done && let Some(first) = self.core.first_para() {
            // Selecting would end the step, and more of it may follow.
            let first = Pos::new(first, 0);
            let caret = Selection {
                anchor: first,
                head: first,
            };
            let _ = self.run(label, None, Plan::new(Vec::new(), caret));
        }
        done
    }

    /// One of several steps that are undone together.
    fn join_step(&mut self, label: &str, ops: Vec<DocOp>) -> bool {
        let plan = Plan {
            then: ops,
            ..Plan::new(Vec::new(), self.core.sel)
        };
        self.run(label, Some(PEOPLE + 1), plan).is_ok()
    }
}

/// A field as text that is put into a new page.
fn field_text(code: &str) -> RichText {
    let mut out = RichText::default();
    if code.is_empty() {
        return out;
    }
    let f = CharFormat::default();
    out.push_object(Inline::field_start(code), f.clone());
    out.push_str(&unresolved(code).unwrap_or_default(), f.clone());
    out.push_object(Inline::field_end(), f);
    out
}

/// A code with the fields in it in braces, for showing it to people.
pub fn readable_code(code: &str) -> String {
    let code = code.replace(FIELD_IN, "{").replace(FIELD_OUT, "}");
    code.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::super::header_tests::{doc, editor};
    use super::*;
    use ed_model::doc::{MergeKind, RuleKind, merge_field_code};
    use ed_model::doc_ops::{ENVELOPES, LABELS};

    fn people() -> Recipients {
        let own = |r: &[&str]| r.iter().map(|c| c.to_string()).collect::<Vec<_>>();
        Recipients::new(
            own(&["Name", "City"]),
            vec![
                own(&["Asha", "Pokhara"]),
                own(&["हरि", "Kathmandu"]),
                own(&["Bina", "Pokhara"]),
            ],
        )
    }

    fn text(e: &DocEditor<ed_text::FakeShaper>, i: usize) -> String {
        let d = e.doc();
        d.paragraph(d.body()[i])
            .unwrap()
            .text
            .text
            .replace(OBJECT, "")
    }

    #[test]
    fn fields_follow_the_person_and_undo_takes_all_looking_back() {
        let data = people();
        let mut e = editor(doc(2));
        let start = Pos::new(e.doc().body()[0], 0);
        e.select_range(start, start);
        e.type_text("Dear ");
        assert!(e.insert_merge_field("Field", &merge_field_code("Name"), &data));
        e.type_text(",");
        assert!(text(&e, 0).starts_with("Dear \u{AB}Name\u{BB},"));
        let mut m = MailMerge::default();
        assert!(e.set_merge("Recipients", Some(m.clone()), &data));
        m.preview = true;
        for (at, name) in [(0, "Asha"), (1, "हरि"), (2, "Bina")] {
            m.at = at;
            assert!(e.set_merge("Preview", Some(m.clone()), &data));
            assert!(text(&e, 0).starts_with(&format!("Dear {name},")), "{at}");
        }
        assert!(e.undo());
        assert!(text(&e, 0).starts_with("Dear \u{AB}Name\u{BB},"));
        assert!(e.mail_merge().is_some());
        assert!(e.undo());
        assert!(e.mail_merge().is_none());
    }

    #[test]
    fn a_rule_is_changed_where_the_caret_is() {
        let data = people();
        let mut e = editor(doc(1));
        let start = Pos::new(e.doc().body()[0], 0);
        e.select_range(start, start);
        let mut rule = MergeRule {
            kind: RuleKind::If,
            column: "City".into(),
            value: "Pokhara".into(),
            yes: "lake".into(),
            no: "hill".into(),
            ..MergeRule::default()
        };
        assert!(e.merge_rule_here().is_none());
        assert!(e.change_merge_field("Rule", &rule.code(), &data));
        assert_eq!(e.merge_rule_here(), Some(rule.clone()));
        rule.no = "पहाड".into();
        assert!(e.change_merge_field("Rule", &rule.code(), &data));
        assert_eq!(e.doc().merge_fields().len(), 1);
        let m = MailMerge {
            preview: true,
            at: 1,
            ..MailMerge::default()
        };
        assert!(e.set_merge("Preview", Some(m), &data));
        assert!(text(&e, 0).starts_with("पहाड"));
    }

    #[test]
    fn labels_and_envelopes_are_one_step_each() {
        let data = people();
        let mut e = editor(doc(3));
        let before = e.doc().clone();
        let m = MailMerge {
            kind: MergeKind::Labels,
            ..MailMerge::default()
        };
        assert!(e.make_labels(&LABELS[1], "ADDRESSBLOCK", m, Some(&data)));
        assert!(e.has_labels());
        assert_eq!(e.doc().merge_fields().len(), 41);
        // The sheet and what is in it are one step.
        assert!(e.undo());
        assert_eq!(e.doc().body(), before.body());
        assert!(e.redo());
        assert!(e.update_labels(&data));
        assert_eq!(e.doc().merge_fields().len(), 41);
        e.lay_out_all();
        assert_eq!(e.page_list().len(), 1);
        assert!(e.undo());
        assert!(e.has_labels());
        assert!(e.undo());
        assert_eq!(e.doc().body(), before.body());
        assert!(!e.has_labels());
        assert!(e.plain_labels(&LABELS[1], "Asha\nPokhara"));
        e.lay_out_all();
        assert_eq!(e.page_list().len(), 1);
        assert!(e.undo());
        assert_eq!(e.doc().body(), before.body());
        let size = (ENVELOPES[0].width, ENVELOPES[0].height);
        assert!(e.insert_envelope(size, "Asha", "हरि\nPokhara", None, false));
        assert_eq!(e.doc().sections().len(), 2);
        assert!(e.undo());
        assert_eq!(e.doc().sections().len(), 1);
    }
}
