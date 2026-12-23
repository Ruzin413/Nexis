//! Comments with replies: what is written on a cell, answered and settled,
//! and the dialog for it. Notes, which nobody answers, are in `notes`.

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use ed_model::sheet::{CellRef, Comment, SheetPart, Thread};
use ed_model::slides::{CommentAuthor, CommentId, Remark};
use gpui::{Context, SharedString};

use crate::book::{Book, BookError};
use crate::form::{Control, Dialog, Row, text};
use crate::nav::{Rect, cell_name};
use crate::view::{SheetView, short_message};

/// Longest text of one remark, as in Excel.
const MAX_REMARK: usize = 32_767;
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Seconds the time here is ahead of UTC.
static AHEAD: AtomicI64 = AtomicI64::new(0);

pub(crate) fn ahead() -> i64 {
    AHEAD.load(Ordering::Relaxed)
}

fn seconds_ahead(unix_ms: i64, date: &str, time: &str) -> Option<i64> {
    let mut date = date.splitn(3, '-').map(|n| n.parse::<i64>().ok());
    let (y, m, d) = (date.next()??, date.next()??, date.next()??);
    let (hour, minute) = time.split_once(':')?;
    let (hour, minute) = (hour.parse::<i64>().ok()?, minute.parse::<i64>().ok()?);
    let (m, d) = (u32::try_from(m).ok()?, u32::try_from(d).ok()?);
    let day = ed_formula::date::serial_from_ymd(y, m, d, false)? - 25_569;
    let here = day * 1440 + hour * 60 + minute;
    let utc = unix_ms.div_euclid(60_000);
    // No place on Earth is further away.
    Some((here - utc) * 60).filter(|s| s.abs() <= 15 * 3600)
}

/// Tells the sheets the time here, for NOW, TODAY and the dates of comments:
/// at `unix_ms` the clock on the wall shows `date` (2026-12-22) and `time`
/// (23:05).
pub fn set_local_time(unix_ms: i64, date: &str, time: &str) {
    if let Some(ahead) = seconds_ahead(unix_ms, date, time) {
        AHEAD.store(ahead, Ordering::Relaxed);
    }
}

fn now_ms() -> i64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    now.map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(0))
}

/// `Dec 22, 2026, 11:05 PM`, the time here.
fn when(unix_ms: i64, ahead: i64) -> String {
    let local = unix_ms.div_euclid(1000).saturating_add(ahead);
    let (day, second) = (local.div_euclid(86_400), local.rem_euclid(86_400));
    let Some((y, m, d)) = ed_formula::date::ymd_from_serial(day + 25_569, false) else {
        return String::new();
    };
    let month = MONTHS.get((m as usize).wrapping_sub(1)).unwrap_or(&"");
    let (hour, minute) = (second / 3600, second / 60 % 60);
    let half = if hour < 12 { "AM" } else { "PM" };
    let hour = (hour + 11) % 12 + 1;
    format!("{month} {d}, {y}, {hour}:{minute:02} {half}")
}

/// Who, when and what, the first one too.
fn remarks(c: &Comment) -> impl Iterator<Item = (&str, Option<i64>, &str)> {
    let first = (
        c.author.as_str(),
        c.thread.as_ref().map(|t| t.created),
        c.text.as_str(),
    );
    let replies = c.thread.iter().flat_map(|t| &t.replies);
    let replies = replies.map(|r| (r.author.name.as_str(), Some(r.created), r.text.as_str()));
    std::iter::once(first).chain(replies)
}

fn name_line(who: &str, created: Option<i64>) -> String {
    let who = if who.is_empty() { "Unknown" } else { who };
    match created.map(|t| when(t, ahead())) {
        Some(t) if !t.is_empty() => format!("{who}, {t}"),
        _ => who.to_owned(),
    }
}

/// Title and text of the card of a comment with replies.
pub(crate) fn talk_card(c: &Comment) -> Option<(String, String)> {
    let thread = c.thread.as_ref()?;
    let mut body = c.text.clone();
    for (who, created, text) in remarks(c).skip(1) {
        body.push_str("\n\n");
        body.push_str(&name_line(who, created));
        body.push('\n');
        body.push_str(text);
    }
    let title = name_line(&c.author, Some(thread.created));
    let title = match thread.resolved {
        true => format!("Resolved: {title}"),
        false => title,
    };
    Some((title, body))
}

/// One remark of a comment: who wrote it and when, and the words.
#[derive(Clone, Debug, PartialEq)]
pub struct TalkLine {
    pub by: String,
    pub text: String,
}

impl Book {
    /// The comments of a sheet, row by row: the cell, whether it is settled,
    /// and what was said.
    pub fn talks(&self, sheet: usize) -> impl Iterator<Item = (CellRef, bool, Vec<TalkLine>)> {
        let all = self.sheet(sheet).into_iter().flat_map(|s| &s.comments);
        all.filter_map(|(at, c)| {
            let resolved = c.thread.as_ref()?.resolved;
            let lines = remarks(c).map(|(who, created, text)| TalkLine {
                by: name_line(who, created),
                text: text.to_owned(),
            });
            Some((*at, resolved, lines.collect()))
        })
    }

    /// The comment with replies on a cell; a note is none.
    pub fn talk_at(&self, sheet: usize, at: CellRef) -> Option<&Comment> {
        self.note_at(sheet, at).filter(|c| c.thread.is_some())
    }

    fn change_talk(
        &mut self,
        label: &str,
        sheet: usize,
        at: CellRef,
        f: impl FnOnce(&mut Comment, &mut Thread),
    ) -> Result<(), BookError> {
        let Some(s) = self.sheet(sheet) else {
            return Ok(());
        };
        let mut list = s.comments.clone();
        let Some(c) = list.get_mut(&at) else {
            return Ok(());
        };
        let Some(mut thread) = c.thread.take() else {
            return Ok(());
        };
        f(c, &mut thread);
        c.thread = Some(thread);
        if list == s.comments {
            return Ok(());
        }
        self.set_part(label, sheet, SheetPart::Comments(list))
    }

    /// Writes a comment on a cell, or a reply when it has one. A note that is
    /// there becomes the comment that is answered. `now` is in milliseconds
    /// since 1970, UTC.
    pub fn write_remark(
        &mut self,
        sheet: usize,
        at: CellRef,
        text: &str,
        author: &str,
        now: i64,
    ) -> Result<(), BookError> {
        let Some(s) = self.sheet(sheet) else {
            return Ok(());
        };
        let thread = || Thread {
            id: CommentId::random(),
            created: now,
            resolved: false,
            replies: Vec::new(),
        };
        let mut list = s.comments.clone();
        let label = match list.get_mut(&at) {
            Some(c) => {
                c.thread.get_or_insert_with(thread).replies.push(Remark {
                    id: CommentId::random(),
                    author: Arc::new(CommentAuthor::new(author)),
                    created: now,
                    text: text.to_owned(),
                });
                "Reply"
            }
            None => {
                let new = Comment {
                    author: author.to_owned(),
                    text: text.to_owned(),
                    thread: Some(thread()),
                };
                list.insert(at, new);
                "New comment"
            }
        };
        self.set_part(label, sheet, SheetPart::Comments(list))
    }

    /// Changes the words of a remark; 0 is the comment itself.
    pub fn edit_remark(
        &mut self,
        sheet: usize,
        at: CellRef,
        which: usize,
        text: &str,
    ) -> Result<(), BookError> {
        self.change_talk("Edit comment", sheet, at, |c, t| match which {
            0 => c.text = text.to_owned(),
            n => {
                if let Some(r) = t.replies.get_mut(n - 1) {
                    r.text = text.to_owned();
                }
            }
        })
    }

    /// Deletes a reply, the first one being 1.
    pub fn delete_reply(
        &mut self,
        sheet: usize,
        at: CellRef,
        which: usize,
    ) -> Result<(), BookError> {
        self.change_talk("Delete reply", sheet, at, |_, t| {
            if (1..=t.replies.len()).contains(&which) {
                t.replies.remove(which - 1);
            }
        })
    }

    /// Settles what was asked, or takes it up again.
    pub fn resolve_talk(
        &mut self,
        sheet: usize,
        at: CellRef,
        resolved: bool,
    ) -> Result<(), BookError> {
        let label = match resolved {
            true => "Resolve comment",
            false => "Reopen comment",
        };
        self.change_talk(label, sheet, at, |_, t| t.resolved = resolved)
    }

    /// Deletes the comments with their replies in `r`, or the notes there.
    pub fn delete_written(
        &mut self,
        sheet: usize,
        r: Rect,
        comments: bool,
    ) -> Result<(), BookError> {
        let Some(s) = self.sheet(sheet) else {
            return Ok(());
        };
        let goes = |at: &CellRef, c: &Comment| r.contains(*at) && c.thread.is_some() == comments;
        if !s.comments.iter().any(|(at, c)| goes(at, c)) {
            return Ok(());
        }
        let mut list = s.comments.clone();
        list.retain(|at, c| !goes(at, c));
        let label = if comments {
            "Delete comment"
        } else {
            "Delete note"
        };
        self.set_part(label, sheet, SheetPart::Comments(list))
    }
}

const DELETE: usize = 0;
const RESOLVE: usize = 1;
/// Two buttons for each remark come after these.
const FIRST: usize = 2;

struct Talk {
    at: CellRef,
    now: Option<Comment>,
    me: String,
    /// The remark whose words are in the box.
    editing: Option<usize>,
}

impl Talk {
    fn thread(&self) -> Option<&Thread> {
        self.now.as_ref()?.thread.as_ref()
    }

    fn resolved(&self) -> bool {
        self.thread().is_some_and(|t| t.resolved)
    }

    fn save(
        &self,
        view: &mut SheetView,
        words: &str,
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let length = words.encode_utf16().count();
        if length > MAX_REMARK {
            return Err(format!(
                "A comment holds {MAX_REMARK} characters, this one has {length}"
            ));
        }
        let (sheet, book) = (view.sheet, &mut view.book);
        let result = match self.editing {
            Some(which) => book.edit_remark(sheet, self.at, which, words),
            None => book.write_remark(sheet, self.at, words, &self.me, now_ms()),
        };
        result.map_err(|e| short_message(&e))?;
        view.after_book_change(cx);
        Ok(())
    }
}

impl Dialog for Talk {
    fn title(&self) -> SharedString {
        let cell = cell_name(self.at);
        match (&self.now, self.resolved()) {
            (None, _) => format!("New comment on {cell}").into(),
            (_, true) => format!("Comment on {cell}: resolved").into(),
            (_, false) => format!("Comment on {cell}").into(),
        }
    }

    fn rows(&self, _: &[Control]) -> Vec<Row> {
        let mut out = Vec::new();
        let resolved = self.resolved();
        for (i, (who, created, words)) in self.now.iter().flat_map(remarks).enumerate() {
            let mut name = Row::new(name_line(who, created), []);
            if self.thread().is_some() && !resolved {
                // Nobody's words are changed by somebody else.
                if who == self.me {
                    name.buttons.push(("Edit", FIRST + 2 * i));
                }
                if i > 0 {
                    name.buttons.push(("Delete", FIRST + 2 * i + 1));
                }
            }
            out.push(name);
            out.push(Row::new(words.to_owned(), []));
        }
        if !resolved {
            out.push(Row::new("", [0]));
        }
        out
    }

    fn confirm(&self) -> &'static str {
        match (&self.now, self.editing) {
            (_, Some(_)) => "Save",
            (None, _) => "Comment",
            _ if self.resolved() => "Reopen",
            _ => "Reply",
        }
    }

    fn extras(&self) -> Vec<(&'static str, usize)> {
        match self.thread() {
            None => Vec::new(),
            Some(t) if t.resolved => vec![("Delete All", DELETE)],
            Some(_) => vec![("Resolve", RESOLVE), ("Delete All", DELETE)],
        }
    }

    fn press(
        &mut self,
        view: &mut SheetView,
        controls: &mut Vec<Control>,
        which: usize,
        cx: &mut Context<SheetView>,
    ) -> bool {
        let at = self.at;
        match which {
            DELETE => {
                let r = Rect::cell(at);
                view.formatting(cx, |book, sheet, _| book.delete_written(sheet, r, true));
                return true;
            }
            RESOLVE => {
                // What is in the box is not lost.
                let words = text(controls, 0, cx).trim().to_owned();
                let (me, editing) = (self.me.clone(), self.editing);
                view.formatting(cx, |book, sheet, _| match words.is_empty() {
                    true => book.resolve_talk(sheet, at, true),
                    false => book.as_one("Resolve comment", |book| {
                        match editing {
                            Some(i) => book.edit_remark(sheet, at, i, &words)?,
                            None => book.write_remark(sheet, at, &words, &me, now_ms())?,
                        }
                        book.resolve_talk(sheet, at, true)
                    }),
                });
                return true;
            }
            _ => {}
        }
        let i = (which - FIRST) / 2;
        let words = match (which - FIRST).is_multiple_of(2) {
            true => {
                let mut all = self.now.iter().flat_map(remarks);
                let Some(words) = all.nth(i).map(|(_, _, t)| t.to_owned()) else {
                    return false;
                };
                self.editing = Some(i);
                words
            }
            false => {
                view.formatting(cx, |book, sheet, _| book.delete_reply(sheet, at, i));
                self.now = view.book.note_at(view.sheet, at).cloned();
                if self.editing.is_none() {
                    return false;
                }
                self.editing = None;
                String::new()
            }
        };
        if let Some(Control::Text(f)) = controls.first() {
            f.update(cx, |f, cx| {
                f.set_text(&words, cx);
                f.move_to_end(cx);
            });
        }
        false
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        if self.resolved() {
            let result = view.book.resolve_talk(view.sheet, self.at, false);
            result.map_err(|e| short_message(&e))?;
            view.after_book_change(cx);
            return Ok(());
        }
        let words = text(controls, 0, cx);
        match words.trim() {
            "" => Err("Write something first.".into()),
            words => self.save(view, words, cx),
        }
    }
}

impl SheetView {
    /// The active cell has a comment that can be answered.
    pub fn has_talk(&self) -> bool {
        self.book.talk_at(self.sheet, self.note_cell()).is_some()
    }

    /// Goes to the cell of a comment and shows it.
    pub fn go_to_comment(&mut self, sheet: usize, at: CellRef, cx: &mut Context<Self>) {
        self.set_sheet(sheet, cx);
        if self.sheet == sheet {
            self.select(Rect::cell(at), cx);
            self.hovered = Some(at);
            cx.notify();
        }
    }

    /// Settles a comment, or opens it again.
    pub fn resolve_comment(
        &mut self,
        sheet: usize,
        at: CellRef,
        resolved: bool,
        cx: &mut Context<Self>,
    ) {
        self.go_to_comment(sheet, at, cx);
        self.formatting(cx, |book, _, _| book.resolve_talk(sheet, at, resolved));
    }

    /// Opens the comment of the active cell to answer it, or a new one.
    pub fn write_comment(&mut self, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let at = self.note_cell();
        let now = self.book.note_at(self.sheet, at).cloned();
        let hint = match now.is_some() {
            true => "Write a reply. Ctrl+Enter sends it.",
            false => "Write a comment. Ctrl+Enter sends it.",
        };
        let field = self.new_text("", hint, cx);
        self.hovered = None;
        let talk = Talk {
            at,
            now,
            me: self.author.clone(),
            editing: None,
        };
        self.open_form(talk, vec![field], cx);
    }

    /// Deletes the comments of the selected cells with their replies.
    pub fn delete_comments(&mut self, cx: &mut Context<Self>) {
        self.hovered = None;
        self.on_each("Delete comments", cx, |book, sheet, r| {
            book.delete_written(sheet, r, true)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: CellRef = CellRef { row: 1, col: 1 };
    /// Tuesday, 22 December 2026, 17:20 in Greenwich.
    const NOW: i64 = 1_797_960_000_000;

    #[test]
    fn the_time_on_the_wall() {
        let nepal = seconds_ahead(NOW, "2026-12-22", "23:05").unwrap();
        assert_eq!(nepal, 5 * 3600 + 45 * 60);
        assert_eq!(when(NOW, nepal), "Dec 22, 2026, 11:05 PM");
        assert_eq!(when(NOW + 3_600_000, nepal), "Dec 23, 2026, 12:05 AM");
        assert_eq!(seconds_ahead(NOW, "2026-12-22", "12:20"), Some(-5 * 3600));
        assert_eq!(seconds_ahead(NOW, "2030-01-01", "12:20"), None);
        assert_eq!(seconds_ahead(NOW, "", "x"), None);
        when(i64::MAX, nepal);
        when(i64::MIN, 0);
    }

    #[test]
    fn a_comment_is_answered_settled_and_taken_back() {
        let mut b = Book::new();
        b.write_remark(0, AT, "Is this right?", "Sita", NOW)
            .unwrap();
        b.write_remark(0, AT, "हो, ठीक छ।", "राम", NOW + 60_000)
            .unwrap();
        b.resolve_talk(0, AT, true).unwrap();
        let c = b.talk_at(0, AT).unwrap();
        assert_eq!(
            (c.author.as_str(), c.text.as_str()),
            ("Sita", "Is this right?")
        );
        let t = c.thread.as_ref().unwrap();
        assert!(t.resolved && t.created == NOW);
        assert_eq!(t.replies[0].author.name, "राम");
        assert_ne!(t.replies[0].id, t.id);

        b.undo();
        assert!(!b.talk_at(0, AT).unwrap().thread.as_ref().unwrap().resolved);
        b.edit_remark(0, AT, 1, "Yes").unwrap();
        assert_eq!(remarks(b.talk_at(0, AT).unwrap()).nth(1).unwrap().2, "Yes");
        b.delete_reply(0, AT, 1).unwrap();
        b.delete_reply(0, AT, 1).unwrap();
        assert_eq!(remarks(b.talk_at(0, AT).unwrap()).count(), 1);
        b.undo();
        b.undo();
        b.undo();
        assert_eq!(remarks(b.talk_at(0, AT).unwrap()).count(), 1);
        b.undo();
        assert!(b.talk_at(0, AT).is_none());
        b.redo();
        b.delete_written(0, Rect::cell(AT), false).unwrap();
        assert!(b.talk_at(0, AT).is_some());
        b.delete_written(0, Rect::cell(AT), true).unwrap();
        assert!(b.note_at(0, AT).is_none());
    }

    #[test]
    fn a_note_that_is_answered_becomes_a_comment() {
        let mut b = Book::new();
        b.set_note(0, AT, "Old", "Sita").unwrap();
        assert!(b.talk_at(0, AT).is_none());
        b.write_remark(0, AT, "New", "Ram", NOW).unwrap();
        let all: Vec<_> = remarks(b.talk_at(0, AT).unwrap()).map(|r| r.2).collect();
        assert_eq!(all, ["Old", "New"]);
        b.undo();
        assert_eq!(b.note_at(0, AT).unwrap().text, "Old");
        assert!(b.talk_at(0, AT).is_none());
    }
}
