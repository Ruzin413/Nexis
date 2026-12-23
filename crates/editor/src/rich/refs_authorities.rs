//! Marking the laws and judgments that a legal text cites, and the tables
//! that list them.

use std::collections::HashSet;

use ed_model::doc::{BlockId, Container, Pos};
use ed_model::doc_ops::{Citation, DocOp};
use ed_text::Shaper;

use super::DocEditor;
use super::edit::Plan;
use super::index::whole_words;
use super::refs::line;

/// The longest text that is offered as a citation.
const LONGEST: usize = 400;

impl<S: Shaper> DocEditor<S> {
    /// The selected text, which would be marked now.
    pub fn authority_here(&self) -> String {
        let (a, b) = self.core.ordered();
        let text = self.core.para_text(a.block);
        let end = if a.block == b.block {
            b.offset
        } else {
            text.len()
        };
        let words = line(text.get(a.offset..end).unwrap_or(""));
        match words.chars().count() <= LONGEST {
            true => words,
            false => String::new(),
        }
    }

    /// The authorities that are marked, each with the number of its places.
    pub fn citations(&self) -> Vec<(Citation, usize)> {
        self.core.doc.citations()
    }

    /// Marks the selection for the table of authorities, and with `all`
    /// every other paragraph that has the short name. Says how many marks
    /// there are now more.
    pub fn mark_citation(&mut self, mark: &Citation, all: bool) -> usize {
        if mark.long.trim().is_empty() || mark.short.trim().is_empty() {
            return 0;
        }
        let short = mark.short.trim().to_lowercase();
        let doc = &self.core.doc;
        let known = doc.citations();
        let known = known
            .iter()
            .any(|(c, _)| c.short.to_lowercase() == short && !c.long.is_empty());
        let (a, b) = self.core.ordered();
        let end = match a.block == b.block {
            true => b,
            false => Pos::new(a.block, self.core.para_text(a.block).len()),
        };
        let mut places = vec![end];
        if all {
            let mut not_in: HashSet<BlockId> = self.core.listed();
            not_in.insert(a.block);
            not_in.extend(doc.citation_places(&mark.short));
            let text = doc.paragraphs_of(Container::Body);
            let text = text.into_iter().filter(|b| !not_in.contains(b));
            places.extend(text.filter_map(|b| {
                let r = whole_words(self.core.para_text(b), mark.short.trim())?;
                Some(Pos::new(b, r.end))
            }));
        }
        let mut ops: Vec<DocOp> = Vec::new();
        for (i, at) in places.iter().enumerate() {
            match doc.insert_citation_mark(*at, mark, i == 0 && !known) {
                Ok(new) => ops.extend(new),
                Err(_) => return 0,
            }
        }
        self.core.mark_new(&mut ops);
        let plan = Plan {
            then: ops,
            ..Plan::new(Vec::new(), self.core.sel)
        };
        match self.put_step("Mark citation", plan) {
            true => places.len(),
            false => 0,
        }
    }

    /// Puts a table for each kind that is cited at the caret, or only that
    /// of `kind`.
    pub fn insert_authorities(&mut self, kind: Option<usize>, passim: bool) -> bool {
        self.insert_list("Table of authorities", |doc, after, page| {
            doc.insert_authorities(after, kind, passim, page).ok()
        })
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

    fn write(e: &mut Ed, para: usize, text: &str) {
        let b = e.doc().body()[para];
        let end = e.doc().paragraph(b).unwrap().text.len();
        e.select_range(Pos::new(b, 0), Pos::new(b, end));
        e.type_text(text);
    }

    #[test]
    fn citations_are_marked_and_listed_by_kind() {
        let mut e = editor(doc(4));
        let long = "Rai v. Thapa, 12 NKP 4 (2020)";
        write(&mut e, 0, &format!("As in {long}."));
        write(&mut e, 1, "Raising is not Rai v. Thapa again.");
        write(&mut e, 2, "नेपालको संविधान, धारा १६");
        let b = e.doc().body().to_vec();
        let before = e.doc().clone();
        e.select_range(Pos::new(b[0], 6), Pos::new(b[0], 6 + long.len()));
        assert_eq!(e.authority_here(), long);
        let rai = Citation {
            long: long.into(),
            short: "Rai v. Thapa".into(),
            kind: 0,
        };
        assert_eq!(e.mark_citation(&rai, true), 2);
        // Once more: only the selection, the others have their marks.
        assert_eq!(e.mark_citation(&rai, true), 1);
        assert!(e.undo());
        let law = "नेपालको संविधान";
        e.select_range(Pos::new(b[2], 0), Pos::new(b[2], law.len()));
        assert_eq!(e.authority_here(), law);
        let mark = Citation {
            long: law.into(),
            short: law.into(),
            kind: 6,
        };
        assert_eq!(e.mark_citation(&mark, false), 1);
        assert_eq!(e.citations(), [(rai, 2), (mark, 1)]);
        assert_eq!(lines(&e)[0], format!("As in {long}."));

        let last = e.doc().body()[3];
        let end = Pos::new(last, e.doc().paragraph(last).unwrap().text.len());
        e.select_range(end, end);
        assert!(e.insert_authorities(None, true));
        let all = lines(&e);
        let at = all.iter().position(|l| l == "Cases").expect("its title");
        // A field for each kind, whose end is in a paragraph of its own, as in
        // Word.
        assert_eq!(
            all[at..at + 5],
            [
                "Cases".to_string(),
                format!("{long}\t1"),
                String::new(),
                "Constitutional Provisions".into(),
                format!("{law}\t1"),
            ]
        );
        // What is listed is not marked itself, and stays with an update.
        e.update_fields();
        assert_eq!(lines(&e), all);
        while e.undo() {
            if *e.doc() == before {
                return;
            }
        }
        panic!("undo brings the document back");
    }
}
