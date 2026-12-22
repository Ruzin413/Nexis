//! Bookmarks, cross-references and dates that go with the clock.

use ed_model::doc::{Bookmark, CharFormat, Container, Inline, OBJECT, Pos, is_bookmark_name};
use ed_model::doc_ops::{DocOp, RefShows, RefTarget, date_code, format_moment};
use ed_text::Shaper;

use super::core::Core;
use super::edit::Plan;
use super::{DocEditor, Selection};

/// Longest text of a place in a list, in bytes.
const SHOWN: usize = 120;

/// What a cross-reference can go to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RefKind {
    Headings,
    /// Paragraphs with a number of their own.
    Numbered,
    Bookmarks,
    /// Captions with this label.
    Captions(String),
}

/// The words of a text without what objects take, cut to a line.
pub(super) fn line(text: &str) -> String {
    let mut out = String::new();
    let words = text.split(|c: char| c.is_whitespace() || c == OBJECT);
    for w in words.filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        if out.len() + w.len() > SHOWN {
            out.extend(w.chars().take(SHOWN.saturating_sub(out.len()) / 4));
            out.push('…');
            break;
        }
        out.push_str(w);
    }
    out
}

/// A name for a bookmark on `text`: its first words, or what they leave.
fn name_from(text: &str) -> String {
    let mut out = String::new();
    for word in line(text).split(|c: char| c.is_whitespace() || c == '-') {
        let own = |c: &char| is_bookmark_name(&format!("a{c}"));
        let word: String = word.chars().filter(own).collect();
        if word.is_empty() {
            continue;
        }
        let new = match out.is_empty() {
            true => word,
            false => format!("{out}_{word}"),
        };
        if new.encode_utf16().count() > 30 && !out.is_empty() {
            break;
        }
        out = new;
    }
    if !out.starts_with(|c: char| c.is_alphabetic() || c == '_') {
        out.insert_str(0, "Place_");
    }
    match is_bookmark_name(&out) {
        true => out.trim_end_matches('_').to_string(),
        false => "Place".into(),
    }
}

impl<S: Shaper> Core<S> {
    /// New text in `ops` is tracked when changes are.
    pub(crate) fn mark_new(&self, ops: &mut [DocOp]) {
        for op in ops {
            if let DocOp::InsertText { text, .. } = op {
                for s in &mut text.spans {
                    s.format = self.fresh(&s.format);
                }
            }
        }
    }
}

impl<S: Shaper> DocEditor<S> {
    // ---- Bookmarks ----

    /// The bookmarks people have set, in reading order.
    pub fn bookmarks(&self) -> Vec<Bookmark> {
        let mut all = self.core.doc.bookmarks();
        all.retain(|b| !b.is_hidden());
        all
    }

    /// The words a bookmark is on, for a list.
    pub fn bookmark_text(&self, b: &Bookmark) -> String {
        let text = self.core.para_text(b.start.block);
        let end = match b.start.block == b.end.block {
            true => b.end.offset,
            false => text.len(),
        };
        let own = line(text.get(b.start.offset..end).unwrap_or(""));
        // One at a point stands before something.
        match own.is_empty() {
            true => line(text.get(b.start.offset..).unwrap_or("")),
            false => own,
        }
    }

    /// A name for a bookmark on the selection that is not taken yet.
    pub fn new_bookmark_name(&self) -> String {
        let (a, b) = self.core.ordered();
        let text = self.core.para_text(a.block);
        let end = match a.block == b.block && a != b {
            true => b.offset,
            false => text.len(),
        };
        let name = name_from(text.get(a.offset..end).unwrap_or(""));
        let taken: Vec<String> = self
            .core
            .doc
            .bookmarks()
            .iter()
            .map(|b| b.name.to_lowercase())
            .collect();
        let free = |n: &String| !taken.contains(&n.to_lowercase());
        let mut names = std::iter::once(name.clone()).chain((2..).map(|i| format!("{name}_{i}")));
        names.find(free).unwrap_or(name)
    }

    /// Names the selection, or the place of the caret. A bookmark that has
    /// the name moves here.
    pub fn add_bookmark(&mut self, name: &str) -> bool {
        let (a, b) = self.core.ordered();
        let ops = self.core.doc.insert_bookmark(name, a, b);
        if !ops.is_ok_and(|ops| self.apply_ops("Bookmark", ops).is_ok()) {
            return false;
        }
        // The same text stays selected, without the marks around it.
        a == b || self.go_to_bookmark(name)
    }

    /// Takes a bookmark away; its text stays.
    pub fn remove_bookmark(&mut self, name: &str) -> bool {
        let ops = self.core.doc.remove_bookmark(name);
        !ops.is_empty() && self.apply_ops("Remove bookmark", ops).is_ok()
    }

    /// Goes to a bookmark and selects its text.
    pub fn go_to_bookmark(&mut self, name: &str) -> bool {
        let Some(b) = self.core.doc.bookmark(name) else {
            return false;
        };
        if matches!(
            self.core.doc.story(b.start.block),
            None | Some(Container::Comment(_))
        ) {
            return false;
        }
        self.core.go_to_story_of(b.start.block);
        self.core.sync();
        self.select(Selection {
            anchor: b.start,
            head: b.end,
        });
        true
    }

    // ---- Cross-references ----

    /// The kinds of places there are to refer to.
    pub fn ref_kinds(&self) -> Vec<RefKind> {
        let doc = &self.core.doc;
        let mut out = Vec::new();
        if !doc.headings().is_empty() {
            out.push(RefKind::Headings);
        }
        if !doc.list_labels().is_empty() {
            out.push(RefKind::Numbered);
        }
        if !self.bookmarks().is_empty() {
            out.push(RefKind::Bookmarks);
        }
        out.extend(doc.caption_labels().into_iter().map(RefKind::Captions));
        out
    }

    /// The places of a kind in reading order, each with its text for a
    /// list.
    pub fn ref_targets(&self, kind: &RefKind) -> Vec<(RefTarget, String)> {
        let doc = &self.core.doc;
        let text = |b| line(self.core.para_text(b));
        let numbered = |labels: &std::collections::HashMap<_, String>, b| {
            let label = labels.get(&b).map_or("", |l| l.as_str());
            format!("{label} {}", text(b)).trim_start().to_string()
        };
        match kind {
            RefKind::Headings => {
                let labels = doc.list_labels();
                let all = doc.headings().into_iter().filter(|h| !h.text.is_empty());
                all.map(|h| {
                    let indent = "    ".repeat(usize::from(h.level.saturating_sub(1)));
                    let shown = format!("{indent}{}", numbered(&labels, h.block));
                    (RefTarget::Paragraph(h.block), shown)
                })
                .collect()
            }
            RefKind::Numbered => {
                let labels = doc.list_labels();
                let all = doc.blocks_in_order().into_iter();
                all.filter(|b| {
                    labels
                        .get(b)
                        .is_some_and(|l| l.chars().any(char::is_alphanumeric))
                })
                .map(|b| (RefTarget::Paragraph(b), numbered(&labels, b)))
                .collect()
            }
            RefKind::Bookmarks => self
                .bookmarks()
                .into_iter()
                .map(|b| {
                    let shown = format!("{}: {}", b.name, self.bookmark_text(&b));
                    (RefTarget::Bookmark(b.name), shown)
                })
                .collect(),
            RefKind::Captions(label) => {
                let mut out: Vec<(RefTarget, String)> = Vec::new();
                for f in doc.fields() {
                    let mut words = f.code.split_whitespace();
                    let is = words.next().is_some_and(|w| w.eq_ignore_ascii_case("SEQ"))
                        && words.next().is_some_and(|w| w.trim_matches('"') == label);
                    let target = RefTarget::Caption(f.start.block);
                    if is && out.last().is_none_or(|l| l.0 != target) {
                        out.push((target, text(f.start.block)));
                    }
                }
                out
            }
        }
    }

    /// Puts a reference to `target` after the selection. It follows its
    /// target when fields are updated, and leads there.
    pub fn insert_reference(&mut self, target: &RefTarget, shows: RefShows) -> bool {
        let at = self.core.ordered().1;
        let labels = match shows {
            RefShows::Page => {
                self.lay_out_all();
                self.core.page_labels()
            }
            _ => Default::default(),
        };
        let page = |p: Pos| labels.get(&p.block).cloned();
        let made = self
            .core
            .doc
            .insert_cross_reference(at, target, shows, &page);
        let Ok(mut ops) = made else {
            return false;
        };
        self.core.mark_new(&mut ops);
        let Some(DocOp::InsertText { at, text }) = ops.last() else {
            return false;
        };
        let after = Pos::new(at.block, at.offset + text.len());
        self.put_step("Cross-reference", Plan::at(ops, after))
    }

    // ---- Fields ----

    /// Puts a field that shows `result` in place of the selection.
    pub(crate) fn put_field(&mut self, label: &str, code: &str, result: &str) -> bool {
        let (a, b) = self.core.ordered();
        let format = CharFormat {
            origin: None,
            link: None,
            ..self.core.typing_format(a)
        };
        let mut text = ed_model::doc::RichText::default();
        text.push_object(Inline::field_start(code), format.clone());
        text.push_str(result, format.clone());
        text.push_object(Inline::field_end(), format);
        let plan = self.core.plan_put(a, b, text);
        self.put_step(label, plan)
    }

    /// One undo step of its own.
    pub(crate) fn put_step(&mut self, label: &str, plan: Plan) -> bool {
        self.core.composition = None;
        self.history.end_merge();
        let done = self.run(label, None, plan).is_ok();
        self.history.end_merge();
        done
    }

    /// The present moment, as `2026-12-22T18:05:09Z` in local time.
    pub fn moment(&self) -> String {
        self.core.reviewer.now()
    }

    /// Writes the date or time in a format such as `d MMMM yyyy`. With
    /// `follow` it shows that of the day when the document is opened.
    pub fn insert_date(&mut self, format: &str, nepali: bool, follow: bool) -> bool {
        let Some(now) = format_moment(&self.moment(), format, nepali) else {
            return false;
        };
        if follow {
            return self.put_field("Date", &date_code(format), &now);
        }
        self.history.end_merge();
        self.type_text(&now);
        self.history.end_merge();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::StyleChoice;
    use super::super::header_tests::{doc, editor};
    use super::*;
    use ed_model::history::Document;

    type Ed = DocEditor<ed_text::FakeShaper>;

    fn shown(e: &Ed, para: usize) -> String {
        let doc = e.doc();
        let text = &doc.paragraph(doc.body()[para]).unwrap().text.text;
        text.replace(OBJECT, "")
    }

    fn choose(e: &mut Ed, para: usize, from: usize, to: usize) {
        let b = e.doc().body()[para];
        e.select_range(Pos::new(b, from), Pos::new(b, to));
    }

    #[test]
    fn names_come_from_the_text() {
        assert_eq!(name_from("The plan, for 2026!"), "The_plan_for_2026");
        assert_eq!(name_from("2026 budget"), "Place_2026_budget");
        assert_eq!(name_from("नयाँ योजना"), "नयाँ_योजना");
        assert_eq!(name_from(" \u{FFFC} "), "Place");
        assert_eq!(name_from("..."), "Place");
        for t in [
            "Donaudampfschifffahrtsgesellschaftskapitänsmütze",
            "a b",
            "क्षत्रिय-वंश",
        ] {
            assert!(is_bookmark_name(&name_from(t)), "{t}");
        }
    }

    #[test]
    fn a_bookmark_is_set_found_moved_and_taken_away() {
        let mut e = editor(doc(3));
        let before = e.doc().clone();
        choose(&mut e, 1, 0, 0);
        e.type_text("Our plan for you");
        choose(&mut e, 1, 4, 8);
        assert_eq!(e.new_bookmark_name(), "plan");
        assert!(!e.add_bookmark("two words"));
        assert!(e.add_bookmark("plan"));
        assert_eq!(e.selected_text(), "plan");
        assert_eq!(e.new_bookmark_name(), "plan_2");
        let all = e.bookmarks();
        assert_eq!((all.len(), all[0].name.as_str()), (1, "plan"));
        assert_eq!(e.bookmark_text(&all[0]), "plan");
        choose(&mut e, 2, 0, 0);
        assert!(e.go_to_bookmark("PLAN"));
        assert_eq!(e.selected_text(), "plan");
        assert!(!e.go_to_bookmark("nothing"));
        assert!(e.remove_bookmark("plan"));
        assert!(e.bookmarks().is_empty());
        while e.undo() {}
        assert_eq!(*e.doc(), before);
    }

    #[test]
    fn a_reference_follows_its_heading() {
        let mut e = editor(doc(4));
        choose(&mut e, 2, 0, 0);
        e.type_text("योजना ");
        e.apply_style(StyleChoice::Heading2);
        assert_eq!(e.ref_kinds(), [RefKind::Headings]);
        let all = e.ref_targets(&RefKind::Headings);
        assert_eq!(all.len(), 1);
        assert!(all[0].1.starts_with("    योजना"), "{}", all[0].1);
        choose(&mut e, 0, 0, 0);
        e.type_text("See ");
        assert!(e.insert_reference(&all[0].0, RefShows::Text));
        e.type_text("!");
        let heading = shown(&e, 2);
        assert!(shown(&e, 0).starts_with(&format!("See {}!", heading.trim())));
        // The heading changes, and the reference with it.
        choose(&mut e, 2, OBJECT.len_utf8(), OBJECT.len_utf8());
        e.type_text("नयाँ ");
        e.update_fields();
        assert!(
            shown(&e, 0).starts_with("See नयाँ योजना"),
            "{}",
            shown(&e, 0)
        );
        assert!(e.insert_reference(&all[0].0, RefShows::Page));
    }

    #[test]
    fn a_date_is_text_or_goes_with_the_clock() {
        let mut e = editor(doc(2));
        choose(&mut e, 0, 0, 0);
        assert!(e.insert_date("yyyy", false, false));
        let year = e.moment()[..4].to_string();
        assert!(shown(&e, 0).starts_with(&year));
        assert!(e.doc().fields().is_empty());
        assert!(e.insert_date("yyyy MMMM d", true, true));
        assert_eq!(e.doc().fields()[0].name(), "DATE");
        e.undo();
        assert!(e.doc().fields().is_empty() && shown(&e, 0).starts_with(&year));
        // One of an older document shows today's date once that is open.
        let mut old = e.doc().clone();
        let at = Pos::new(old.body()[0], 0);
        let ops = old.insert_field(at, r#"DATE \@ "yyyy""#, "1999 ");
        ops.unwrap()
            .iter()
            .for_each(|op| drop(old.apply(op).unwrap()));
        assert!(old.paragraph(at.block).unwrap().text.text.contains("1999"));
        e.set_document(old);
        assert!(!shown(&e, 0).contains("1999"));
        assert!(!e.can_undo());
    }
}
