//! Citations, the sources of a document and the list of them.

use ed_model::doc::{CharFormat, CiteStyle, Doc, Field, Inline, Pos, RichText, Source};
use ed_model::doc_ops::DocOp;
use ed_text::Shaper;

use super::DocEditor;
use super::edit::Plan;

/// Undo merge key: what follows from a change is one step with it.
const SOURCES: u64 = 5;

impl<S: Shaper> DocEditor<S> {
    /// The citation that the caret is in or at: the tags it names, and the
    /// pages.
    pub fn citation_here(&self) -> Option<(Vec<String>, String)> {
        Some(Doc::cited_by(&self.citation_field()?.code))
    }

    fn citation_field(&self) -> Option<Field> {
        let (a, b) = self.core.ordered();
        let p = self.core.doc.paragraph(a.block)?;
        if p.text.objects.is_empty() {
            return None;
        }
        self.core.doc.fields().into_iter().find(|f| {
            f.name() == "CITATION"
                && f.end.block == b.block
                && f.start.offset <= a.offset
                && b.offset <= after(f).offset
        })
    }

    /// Cites sources in place of the selection, or changes the citation at
    /// the caret. With `sources` those of the document become these first.
    pub fn cite(&mut self, sources: Option<Vec<Source>>, tags: &[String], pages: &str) -> bool {
        if tags.is_empty() {
            return false;
        }
        let old = self.citation_field();
        self.core.composition = None;
        self.history.end_merge();
        if let Some(sources) = sources {
            let style = self.core.doc.cite_style;
            if !self.sources_step("Citation", vec![DocOp::SetSources { sources, style }]) {
                return false;
            }
        }
        let code = Doc::citation_code(tags, pages);
        let done = match self.core.doc.citation_text(&code) {
            Some(shown) => self.put_citation(old, &code, &shown),
            None => false,
        };
        self.follow_sources("Citation");
        self.history.end_merge();
        done
    }

    fn put_citation(&mut self, old: Option<Field>, code: &str, shown: &str) -> bool {
        let (a, b) = match &old {
            Some(f) => (f.start, after(f)),
            None => self.core.ordered(),
        };
        let format = CharFormat {
            origin: None,
            link: None,
            ..self.core.typing_format(a)
        };
        let mut text = RichText::default();
        let line = self.core.para_text(a.block);
        let before = line[..a.offset].chars().next_back();
        if old.is_none() && before.is_some_and(|c| !c.is_whitespace() && !"([\u{201C}".contains(c))
        {
            text.push_str(" ", format.clone());
        }
        text.push_object(Inline::field_start(code), format.clone());
        text.push_str(shown, format.clone());
        text.push_object(Inline::field_end(), format);
        let plan = self.core.plan_put(a, b, text);
        self.run("Citation", Some(SOURCES), plan).is_ok()
    }

    /// Changes the sources and how they are written, everywhere.
    pub fn set_sources(&mut self, sources: Vec<Source>, style: CiteStyle) -> bool {
        let doc = &self.core.doc;
        if doc.sources == sources && doc.cite_style == style {
            return false;
        }
        self.core.composition = None;
        self.history.end_merge();
        let done = self.sources_step("Sources", vec![DocOp::SetSources { sources, style }]);
        self.follow_sources("Sources");
        self.history.end_merge();
        done
    }

    /// Puts the list of the sources at the caret.
    pub fn insert_bibliography(&mut self, title: Option<&str>) -> bool {
        self.insert_list("Bibliography", |doc, after, _| {
            doc.insert_bibliography(after, title).ok().map(|m| m.1)
        })
    }

    /// Writes citations and the list anew after a change of sources.
    pub(crate) fn follow_sources(&mut self, label: &str) {
        let ops = self.core.doc.update_sources();
        self.sources_step(label, ops);
    }

    fn sources_step(&mut self, label: &str, ops: Vec<DocOp>) -> bool {
        if ops.is_empty() {
            return true;
        }
        let plan = Plan {
            then: ops,
            ..Plan::new(Vec::new(), self.core.sel)
        };
        self.run(label, Some(SOURCES), plan).is_ok()
    }
}

/// The place behind the last object of a field.
fn after(f: &Field) -> Pos {
    if f.simple {
        return f.end;
    }
    Pos::new(f.end.block, f.end.offset + ed_model::doc::OBJECT.len_utf8())
}

#[cfg(test)]
mod tests {
    use super::super::header_tests::{doc, editor};
    use super::*;
    use ed_model::doc::{OBJECT, Person, SourceDate};

    type Ed = DocEditor<ed_text::FakeShaper>;

    fn source(tag: &str, author: &str, title: &str, year: &str) -> Source {
        Source {
            tag: tag.into(),
            authors: Person::list(author),
            title: title.into(),
            date: SourceDate::year(year),
            ..Source::default()
        }
    }

    fn lines(e: &Ed) -> Vec<String> {
        let doc = e.doc();
        let all = doc.body().iter().filter_map(|b| doc.paragraph(*b));
        all.map(|p| p.text.text.replace(OBJECT, "")).collect()
    }

    fn put(e: &mut Ed, para: usize, at: usize) {
        let b = e.doc().body()[para];
        e.select_range(Pos::new(b, at), Pos::new(b, at));
    }

    #[test]
    fn a_citation_behind_a_note_is_no_part_of_its_number() {
        use ed_model::doc::NoteKind;
        let mut e = editor(doc(3));
        let b = e.doc().body()[0];
        put(&mut e, 0, 0);
        e.type_text("Water runs.");
        assert!(e.add_note(NoteKind::Footnote).is_some());
        e.close_header();
        let end = e.doc().paragraph(b).unwrap().text.len();
        put(&mut e, 0, end);
        let soils = source("Rai20", "Rai, Asha", "Soils", "2020");
        assert!(e.cite(Some(vec![soils]), &["Rai20".into()], ""));
        assert_eq!(lines(&e)[0], "Water runs. (Rai, 2020)");
        let last = |e: &Ed| {
            let t = &e.doc().paragraph(b).unwrap().text;
            (t.format_at(t.len() - 1).cloned(), t.format_at(0).cloned())
        };
        assert_eq!(last(&e).0, last(&e).1);
        e.undo();
        put(&mut e, 0, end);
        e.type_text("x");
        assert_eq!(last(&e).0, last(&e).1);
    }

    #[test]
    fn citing_changing_and_listing_are_each_one_step() {
        let mut e = editor(doc(3));
        let b = e.doc().body()[0];
        let end = e.doc().paragraph(b).unwrap().text.len();
        e.select_range(Pos::new(b, 0), Pos::new(b, end));
        e.type_text("Water runs. पानी");
        let before = e.doc().clone();
        let soils = source("Rai20", "Rai, Asha", "Soils", "2020");
        let wells = source("शर्मा18", "शर्मा, प्रकाश", "नदीहरू", "2018");
        put(&mut e, 0, "Water runs".len());
        e.type_text(" ");
        let typed = e.doc().clone();
        let all = vec![soils.clone(), wells.clone()];
        assert!(e.cite(Some(all.clone()), &["Rai20".into()], "4"));
        assert_eq!(lines(&e)[0], "Water runs (Rai, 2020, p. 4). पानी");
        // Typing goes on behind it.
        e.type_text("!");
        assert_eq!(lines(&e)[0], "Water runs (Rai, 2020, p. 4)!. पानी");
        e.undo();
        e.undo();
        assert_eq!(e.doc(), &typed);
        e.redo();

        // The citation at the caret changes instead of a second one.
        put(&mut e, 0, "Water runs ".len() + 6);
        assert_eq!(e.citation_here(), Some((vec!["Rai20".into()], "4".into())));
        assert!(e.cite(None, &["Rai20".into(), "शर्मा18".into()], ""));
        assert_eq!(lines(&e)[0], "Water runs (Rai, 2020; शर्मा, 2018). पानी");
        assert!(!e.cite(None, &["Nobody".into()], ""));

        put(&mut e, 2, 0);
        assert!(e.insert_bibliography(Some("References")));
        let all_lines = lines(&e);
        let at = all_lines.iter().position(|l| l == "References").unwrap();
        assert_eq!(all_lines[at + 1], "Rai, A. (2020). Soils.");
        assert_eq!(all_lines[at + 2], "शर्मा, प्र. (2018). नदीहरू.");

        // Another year reaches both.
        let was = e.doc().clone();
        let new = vec![source("Rai20", "Rai, Asha", "Soils", "2021"), wells];
        assert!(e.set_sources(new.clone(), CiteStyle::Mla));
        assert_eq!(lines(&e)[0], "Water runs (Rai; शर्मा). पानी");
        assert_eq!(lines(&e)[at + 1], "Rai, Asha. Soils. 2021.");
        assert!(!e.set_sources(new, CiteStyle::Mla));
        e.undo();
        assert_eq!(e.doc(), &was);
        while e.undo() {
            if *e.doc() == before {
                return;
            }
        }
        panic!("undo brings the document back");
    }
}
