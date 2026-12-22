//! The list of everything that people changed or said, for the pane beside
//! the page.

use std::collections::HashMap;

use ed_model::doc::{BlockId, Change, ChangeKind, CommentId, Container, OBJECT, Pos};
use ed_model::history::Document;
use ed_text::Shaper;

use super::{DocEditor, Selection};

/// The most of a change's text that the list has, in bytes.
const EXCERPT: usize = 160;

/// A tracked change or a comment thread.
#[derive(Clone, Debug, PartialEq)]
pub struct ReviewEntry {
    pub what: ReviewWhat,
    pub author: String,
    /// ISO 8601.
    pub date: Option<String>,
    /// The beginning of the text that changed, or of the comment.
    pub text: String,
    pub start: Pos,
    pub end: Pos,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ReviewWhat {
    Change(Change),
    Comment {
        id: CommentId,
        resolved: bool,
        replies: usize,
    },
}

impl ReviewEntry {
    /// What happened, in a word or two.
    pub fn label(&self) -> &'static str {
        match &self.what {
            ReviewWhat::Comment { resolved: true, .. } => "Comment, resolved",
            ReviewWhat::Comment { .. } => "Comment",
            ReviewWhat::Change(c) => match (c.kind, c.moved) {
                (ChangeKind::Inserted, true) => "Moved here",
                (ChangeKind::Deleted, true) => "Moved away",
                (kind, _) => super::change_label(kind),
            },
        }
    }
}

/// The first line or so of a text, cut between two words.
fn excerpt(text: &str) -> String {
    let mut out = String::new();
    for word in text.split(|c: char| c.is_whitespace() || c == OBJECT) {
        if word.is_empty() {
            continue;
        }
        if out.len() + word.len() > EXCERPT {
            if out.is_empty() {
                // One endless word.
                out.extend(word.chars().take(EXCERPT / 4));
            }
            out.push('…');
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

impl<S: Shaper> DocEditor<S> {
    /// Every tracked change and comment thread that [`Self::markup`] lets
    /// show, in reading order: the text first, then headers, notes and text
    /// boxes. This goes through the whole document: ask again after a pause
    /// in typing, not at every key.
    pub fn review_entries(&self) -> Vec<ReviewEntry> {
        let doc = &self.core.doc;
        let markup = &self.core.markup;
        let mut out = Vec::new();
        for story in doc.stories() {
            if matches!(story, Container::Comment(_)) {
                continue;
            }
            for c in doc.changes_of(story) {
                let text = matches!(c.kind, ChangeKind::Inserted | ChangeKind::Deleted);
                let rows = matches!(
                    c.kind,
                    ChangeKind::RowInserted
                        | ChangeKind::RowDeleted
                        | ChangeKind::CellInserted
                        | ChangeKind::CellDeleted
                );
                let on = if text || rows {
                    markup.text
                } else {
                    markup.formatting
                };
                if !on || markup.without.contains(&c.author) {
                    continue;
                }
                out.push(ReviewEntry {
                    author: c.author.clone(),
                    date: c.date.clone(),
                    text: self.excerpt_of(&c),
                    start: c.start,
                    end: c.end,
                    what: ReviewWhat::Change(c),
                });
            }
        }
        let changes = out.len();
        if markup.comments {
            let mut replies: HashMap<CommentId, usize> = HashMap::new();
            for id in doc.comments() {
                let thread = doc.comment_thread(id);
                if thread != id {
                    *replies.entry(thread).or_default() += 1;
                }
            }
            for r in doc.comment_ranges() {
                let info = doc.comment(r.id).unwrap_or_default();
                if doc.comment_thread(r.id) != r.id || markup.without.contains(&info.author) {
                    continue;
                }
                out.push(ReviewEntry {
                    what: ReviewWhat::Comment {
                        id: r.id,
                        resolved: info.resolved,
                        replies: replies.get(&r.id).copied().unwrap_or(0),
                    },
                    author: info.author,
                    date: info.date,
                    text: excerpt(&doc.story_text(Container::Comment(r.id))),
                    start: r.start,
                    end: r.end,
                });
            }
        }
        if changes > 0 && out.len() > changes {
            let order = doc.stories().into_iter().flat_map(|s| doc.paragraphs_of(s));
            let order: HashMap<BlockId, usize> = order.enumerate().map(|(i, b)| (b, i)).collect();
            out.sort_by_key(|e| (order.get(&e.start.block).copied(), e.start.offset));
        }
        out
    }

    fn excerpt_of(&self, c: &Change) -> String {
        let doc = &self.core.doc;
        let part = |b: BlockId, from: usize, to: Option<usize>| {
            let text = doc.paragraph(b).map_or("", |p| p.text.text.as_str());
            let text = text.get(from..to.unwrap_or(text.len())).unwrap_or("");
            excerpt(text)
        };
        let same = c.start.block == c.end.block;
        let mut out = part(c.start.block, c.start.offset, same.then_some(c.end.offset));
        if !same && out.len() < EXCERPT / 2 {
            // The next paragraph says what this is about, not the last one.
            let next = self
                .core
                .sibling_index(c.start.block)
                .and_then(|(p, i)| doc.children(p)?.get(i + 1).copied());
            if let Some(next) = next {
                let to = (next == c.end.block).then_some(c.end.offset);
                let more = part(next, 0, to);
                if !more.is_empty() {
                    if !out.is_empty() {
                        out.push_str(" ¶ ");
                    }
                    out.push_str(&more);
                }
            }
        }
        out
    }

    /// Goes to what an entry of the list is about and selects it. False when
    /// it is not there any more.
    pub fn go_to_entry(&mut self, e: &ReviewEntry) -> bool {
        if self.core.doc.paragraph(e.start.block).is_none()
            || self.core.doc.paragraph(e.end.block).is_none()
        {
            return false;
        }
        self.core.go_to_story_of(e.start.block);
        self.core.sync();
        self.select(Selection {
            anchor: e.start,
            head: e.end,
        });
        true
    }

    /// Accepts or rejects one change of the list.
    pub fn settle_entry(&mut self, e: &ReviewEntry, accept: bool) -> bool {
        let ReviewWhat::Change(c) = &e.what else {
            return false;
        };
        if !self.check_settle() {
            return false;
        }
        let label = if accept {
            "Accept change"
        } else {
            "Reject change"
        };
        let ops = self.core.doc.settle_change(c, accept);
        ops.is_ok_and(|ops| !ops.is_empty() && self.apply_ops(label, ops).is_ok())
    }

    /// Accepts or rejects what shows: all changes but those of the people
    /// and kinds that [`Self::markup`] leaves out.
    pub fn settle_shown(&mut self, accept: bool) -> bool {
        if !self.check_settle() {
            return false;
        }
        let m = &self.core.markup;
        if m.text && m.formatting && m.without.is_empty() {
            self.settle_all(accept);
            return true;
        }
        let label = if accept {
            "Accept changes shown"
        } else {
            "Reject changes shown"
        };
        // From the end, so that the places of the others stay right.
        let mut trial = self.core.doc.clone();
        let mut ops = Vec::new();
        for e in self.review_entries().iter().rev() {
            let ReviewWhat::Change(c) = &e.what else {
                continue;
            };
            let Ok(step) = trial.settle_change(c, accept) else {
                continue;
            };
            for op in step {
                if trial.apply(&op).is_err() {
                    return false;
                }
                ops.push(op);
            }
        }
        !ops.is_empty() && self.apply_ops(label, ops).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::excerpt;

    #[test]
    fn excerpts_end_between_words() {
        assert_eq!(excerpt("  one\ttwo\nthree "), "one two three");
        assert_eq!(excerpt(""), "");
        let long = "नमस्ते ".repeat(40);
        let cut = excerpt(&long);
        assert!(cut.ends_with("नमस्ते…") && cut.len() <= 170);
        assert_eq!(excerpt(&"अ".repeat(500)).chars().count(), 41);
    }
}
