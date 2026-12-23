//! Asks the window for the finished letters: it has the place for another
//! document and the page for printing.

use std::ops::Range;
use std::sync::Arc;

use ed_model::doc::{Doc, MailMerge, Recipients};
use gpui::EventEmitter;

use super::DocumentView;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MailTo {
    /// One document with all letters.
    Document,
    Printer,
}

#[derive(Clone, Debug)]
pub struct FinishMail {
    pub to: MailTo,
    /// Places among the people chosen.
    pub who: Range<usize>,
}

impl EventEmitter<FinishMail> for DocumentView {}

/// "1,200 people".
pub fn people_text(n: usize) -> String {
    match n {
        1 => "1 person".to_string(),
        n => format!("{} people", super::bar::grouped(n)),
    }
}

/// All that is needed to make the letters away from the window's thread.
pub struct MailJob {
    doc: Doc,
    merge: Arc<MailMerge>,
    data: Arc<Recipients>,
    who: Vec<(usize, usize)>,
}

/// The letters, for how many people they are, and how many a rule left out.
pub struct Letters {
    pub doc: Doc,
    pub written: usize,
    pub people: usize,
    pub skipped: usize,
}

impl MailJob {
    pub fn run(&self) -> Letters {
        let made = self.doc.merged(&self.merge, &self.data, &self.who);
        Letters {
            doc: made.doc,
            written: made.written,
            people: made.people,
            skipped: made.skipped,
        }
    }

    pub fn count(&self) -> usize {
        self.who.len()
    }
}

impl DocumentView {
    pub fn mail_job(&self, who: Range<usize>) -> Option<MailJob> {
        let e = self.word()?;
        let rows = self.chosen_people();
        let who = who.start.min(rows.len())..who.end.min(rows.len());
        let first = who.start;
        let chosen = rows[who].iter().enumerate();
        Some(MailJob {
            doc: e.doc().clone(),
            merge: e.mail_merge()?.clone(),
            data: self.people()?.clone(),
            // The number of a person is that among all.
            who: chosen.map(|(i, row)| (*row, first + i + 1)).collect(),
        })
    }
}
