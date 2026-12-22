//! What the Review tab does: comments, tracked changes and the word count.

use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use ed_editor::rich::ShowChanges;
use ed_ui::actions::{ReviewCommand, ReviewState, ShowMarkup};
use gpui::{Context, Window};

use super::DocumentView;
use super::bar::BarKind;
use super::comments::seconds;

fn unix_now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |d| d.as_secs() as i64)
}

/// Seconds the local time is ahead of UTC, as it was at `unix`.
fn ahead(unix: i64) -> Option<i64> {
    let local = ed_store::local_time(unix.checked_mul(1000)?)?;
    let local = seconds(&format!("{}T{}:00Z", local.date, local.time))?;
    Some(local - unix.div_euclid(60) * 60)
}

/// Seconds the local time is ahead of UTC. Dates in Word files are local.
pub(super) fn local_ahead() -> i64 {
    static AHEAD: OnceLock<i64> = OnceLock::new();
    *AHEAD.get_or_init(|| ahead(unix_now()).unwrap_or(0))
}

/// The local time as seconds since 1970 began.
pub(super) fn local_now() -> i64 {
    unix_now() + local_ahead()
}

fn shown(show: ShowMarkup) -> ShowChanges {
    match show {
        ShowMarkup::All => ShowChanges::All,
        ShowMarkup::Simple => ShowChanges::Simple,
        ShowMarkup::Final => ShowChanges::Final,
        ShowMarkup::Original => ShowChanges::Original,
    }
}

impl DocumentView {
    pub(super) fn review_state(&self) -> ReviewState {
        let Some(m) = self.word().map(|e| e.markup()) else {
            return ReviewState::default();
        };
        let show = ShowMarkup::ALL.map(|s| s.0);
        let show = show.into_iter().find(|s| shown(*s) == m.show);
        ReviewState {
            show: show.unwrap_or_default(),
            text: m.text,
            formatting: m.formatting,
            comments: m.comments,
            without: !m.without.is_empty(),
            pane: self.pane_open(),
            spelling: self.spelling_open(),
            reading: self.is_reading(),
            access: self.access_open(),
            cite_style: self.cite_style(),
            protected: self
                .word()
                .and_then(|e| e.protection())
                .map(|p| super::protect::restrict(p.allowed)),
        }
    }

    pub(super) fn review_command(
        &mut self,
        command: ReviewCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use ReviewCommand as R;
        match command {
            R::WordCount => return self.open_bar(BarKind::Count, window, cx),
            R::Access => return self.toggle_access(window, cx),
            R::Spelling => return self.check_spelling(window, cx),
            R::ReadAloud => return self.read_aloud(cx),
            R::Thesaurus => return self.open_thesaurus(window, cx),
            R::Language => return self.ask_language(window, cx),
            R::Proofing => return self.ask_proofing(0, window, cx),
            R::Protect(to) => return self.protect_command(to, window, cx),
            R::Pane => return self.toggle_pane(window, cx),
            R::Show(show) => return self.set_markup(cx, |m| m.show = shown(show)),
            R::ToggleText => return self.set_markup(cx, |m| m.text = !m.text),
            R::ToggleFormatting => {
                return self.set_markup(cx, |m| m.formatting = !m.formatting);
            }
            R::ToggleComments => return self.set_markup(cx, |m| m.comments = !m.comments),
            R::NewComment | R::NextComment | R::PreviousComment => {
                // What one asks for must be seen.
                self.set_markup(cx, |m| m.comments = true);
                if command == R::NewComment {
                    return self.draft_comment(window, cx);
                }
                let forward = command == R::NextComment;
                let found = self.word_mut().and_then(|e| e.next_comment(forward));
                self.choose_comment(found, window, cx);
                return self.follow_change(window, cx);
            }
            _ => {}
        }
        self.word_edit(window, cx, |e| match command {
            R::ToggleTracking => e.set_tracking(!e.is_tracking()),
            R::Accept | R::Reject => {
                e.settle_here(command == R::Accept);
            }
            R::AcceptAll => e.settle_all(true),
            R::RejectAll => e.settle_all(false),
            R::AcceptShown | R::RejectShown => {
                e.settle_shown(command == R::AcceptShown);
            }
            R::NextChange | R::PreviousChange => {
                e.next_change(command == R::NextChange);
            }
            R::DeleteComment => {
                if let Some(id) = e.comment_here() {
                    e.delete_comment(id);
                }
            }
            R::DeleteResolved => e.delete_comments(true),
            R::DeleteAllComments => e.delete_comments(false),
            // Done above.
            R::WordCount
            | R::Pane
            | R::Access
            | R::Spelling
            | R::Thesaurus
            | R::ReadAloud
            | R::Language
            | R::Proofing
            | R::Protect(_)
            | R::Show(_)
            | R::ToggleText
            | R::ToggleFormatting
            | R::ToggleComments
            | R::NewComment
            | R::NextComment
            | R::PreviousComment => {}
        });
        self.follow_change(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_local_time_is_that_of_this_pc() {
        // Around midnight in every time zone there is.
        for hour in 0..24 {
            let unix = 1_797_940_800 + hour * 3_600 + 1_234;
            let local = ed_store::local_time(unix * 1000).unwrap();
            let at = unix + ahead(unix).unwrap();
            let clock = seconds(&format!("{}T{}:00Z", local.date, local.time)).unwrap();
            assert_eq!(at.div_euclid(60) * 60, clock);
        }
    }
}
