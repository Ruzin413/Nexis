//! The index at the back of a book: marking what it lists, and the list.

use std::collections::HashSet;
use std::ops::Range;

use ed_model::doc::{BlockId, Container, Pos};
use ed_model::doc_ops::{DocOp, IndexMark};
use ed_text::Shaper;

use super::DocEditor;
use super::core::Core;
use super::edit::Plan;
use super::refs::line;

/// The longest text that is offered as an entry.
const LONGEST: usize = 80;

/// Whether `c` belongs to a word: a letter, a digit or a sign on one.
fn in_word(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '\u{900}'..='\u{963}' | '\u{300}'..='\u{36F}')
}

/// The first place in `text` where `entry` stands as words of its own.
pub(super) fn whole_words(text: &str, entry: &str) -> Option<Range<usize>> {
    let edge = |c: Option<char>| !c.is_some_and(in_word);
    text.match_indices(entry)
        .map(|(i, m)| i..i + m.len())
        .find(|r| edge(text[..r.start].chars().next_back()) && edge(text[r.end..].chars().next()))
}

impl<S: Shaper> Core<S> {
    /// The selected words, or the word at the caret.
    fn index_words(&self) -> Range<Pos> {
        let (a, b) = self.ordered();
        if a != b {
            // Of several paragraphs only the first counts.
            let end = match a.block == b.block {
                true => b,
                false => Pos::new(a.block, self.para_text(a.block).len()),
            };
            return a..end;
        }
        let text = self.para_text(a.block);
        let before = text[..a.offset].char_indices().rev();
        let start = before.take_while(|(_, c)| in_word(*c)).last();
        let start = start.map_or(a.offset, |(i, _)| i);
        let after = text[a.offset..].find(|c| !in_word(c));
        let end = after.map_or(text.len(), |n| a.offset + n);
        Pos::new(a.block, start)..Pos::new(a.block, end)
    }

    /// The paragraphs that tables of contents and indexes consist of.
    pub(super) fn listed(&self) -> HashSet<BlockId> {
        let mut out = HashSet::new();
        for f in self.doc.fields() {
            if !matches!(f.name().as_str(), "TOC" | "INDEX" | "TOA") {
                continue;
            }
            let siblings = self.doc.parent(f.start.block);
            let siblings = siblings.and_then(|p| self.doc.children(p));
            let at = |b| self.doc.index_of(b);
            if let (Some(all), Some(i), Some(j)) = (siblings, at(f.start.block), at(f.end.block)) {
                out.extend(all.get(i..=j).unwrap_or_default());
            }
        }
        out
    }
}

impl<S: Shaper> DocEditor<S> {
    /// What would be marked now: the selected text or the word at the caret.
    pub fn index_entry_here(&self) -> String {
        let r = self.core.index_words();
        let text = self.core.para_text(r.start.block);
        let words = line(text.get(r.start.offset..r.end.offset).unwrap_or(""));
        match words.chars().count() <= LONGEST {
            true => words,
            false => String::new(),
        }
    }

    /// The entries that are marked, each with the number of its places.
    pub fn index_entries(&self) -> Vec<(String, usize)> {
        self.core.doc.index_entries()
    }

    /// Marks the selected words, or the word at the caret, for the index.
    /// With `words` every paragraph of the text that has them is marked, at
    /// its first place. Says how many marks there are now more.
    pub fn mark_index(&mut self, mark: &IndexMark, words: Option<&str>) -> usize {
        if mark.entry.trim().is_empty() {
            return 0;
        }
        let words = words.map(str::trim).filter(|w| !w.is_empty());
        let places = match words {
            None => vec![self.core.index_words().end],
            Some(words) => {
                let doc = &self.core.doc;
                let lists = self.core.listed();
                let all = doc.paragraphs_of(Container::Body);
                let all = all.into_iter().filter(|b| !lists.contains(b));
                all.filter_map(|b| {
                    let r = whole_words(self.core.para_text(b), words)?;
                    Some(Pos::new(b, r.end))
                })
                .collect()
            }
        };
        let mut ops: Vec<DocOp> = Vec::new();
        for at in &places {
            match self.core.doc.insert_index_mark(*at, mark) {
                Ok(new) => ops.extend(new),
                Err(_) => return 0,
            }
        }
        if ops.is_empty() {
            return 0;
        }
        self.core.mark_new(&mut ops);
        let plan = Plan {
            then: ops,
            ..Plan::new(Vec::new(), self.core.sel)
        };
        match self.put_step("Mark for the index", plan) {
            true => places.len(),
            false => 0,
        }
    }

    /// Puts the index at the caret: after its paragraph, or before that when
    /// the caret is at its start.
    pub fn insert_index(&mut self, title: Option<&str>) -> bool {
        self.insert_list("Index", |doc, after, page| {
            doc.insert_index_list(after, title, page).ok().map(|m| m.1)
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

    fn mark(entry: &str) -> IndexMark {
        IndexMark {
            entry: entry.into(),
            ..IndexMark::default()
        }
    }

    #[test]
    fn whole_words_only() {
        assert_eq!(whole_words("price of rice", "rice"), Some(9..13));
        assert_eq!(whole_words("prices", "rice"), None);
        // A vowel sign makes another word.
        assert_eq!(whole_words("घरको घर", "घर"), Some(13..19));
    }

    #[test]
    fn words_are_marked_and_listed() {
        let mut e = editor(doc(4));
        write(&mut e, 0, "The price of rice. More rice.");
        write(&mut e, 1, "नेपालमा धान, rice in English");
        write(&mut e, 2, "Prices only");
        let b = e.doc().body().to_vec();
        let before = e.doc().clone();
        // The word at the caret.
        let at = Pos::new(b[1], "नेपालमा धा".len());
        e.select_range(at, at);
        assert_eq!(e.index_entry_here(), "धान");
        assert_eq!(e.mark_index(&mark("धान"), None), 1);
        e.select_range(Pos::new(b[0], 13), Pos::new(b[0], 17));
        assert_eq!(e.index_entry_here(), "rice");
        assert_eq!(e.mark_index(&mark("rice"), Some("rice")), 2);
        assert_eq!(
            e.index_entries(),
            [("rice".to_string(), 2), ("धान".to_string(), 1)]
        );
        // What is seen stays the same.
        assert_eq!(lines(&e)[0], "The price of rice. More rice.");
        let end = e.doc().body()[3];
        let end = Pos::new(end, e.doc().paragraph(end).unwrap().text.len());
        e.select_range(end, end);
        assert!(e.insert_index(Some("Index")));
        let all = lines(&e);
        let at = all.iter().position(|l| l == "Index").expect("its title");
        assert_eq!(all[at + 1..at + 5], ["R", "rice, 1", "ध", "धान, 1"]);
        // Its own lines are not marked.
        assert_eq!(e.mark_index(&mark("rice"), Some("rice")), 2);
        while e.undo() {
            if *e.doc() == before {
                return;
            }
        }
        panic!("undo brings the document back");
    }

    #[test]
    fn the_index_follows_with_update_fields() {
        let mut e = editor(doc(3));
        write(&mut e, 0, "Tea and salt");
        let b = e.doc().body()[0];
        e.select_range(Pos::new(b, 0), Pos::new(b, 3));
        assert_eq!(e.mark_index(&mark("tea"), None), 1);
        let end = e.doc().body()[2];
        let end = Pos::new(end, e.doc().paragraph(end).unwrap().text.len());
        e.select_range(end, end);
        assert!(e.insert_index(None));
        assert!(!lines(&e).iter().any(|l| l.starts_with("salt")));
        let b = e.doc().body()[0];
        let end = Pos::new(b, e.doc().paragraph(b).unwrap().text.len());
        e.select_range(end, end);
        assert_eq!(e.mark_index(&mark("salt"), None), 1);
        e.update_fields();
        assert!(lines(&e).iter().any(|l| l == "salt, 1"), "{:?}", lines(&e));
    }
}
