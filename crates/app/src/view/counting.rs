//! The number of pages, which is an estimate until all of the text is laid
//! out: that is done in the pauses, a little at a time.

use std::time::Duration;

use gpui::Context;

use super::DocumentView;

/// How long the document is left alone after a change.
const PAUSE: Duration = Duration::from_millis(400);
/// One turn takes a part of a frame, and the rest of it is for the user.
const TURN: Duration = Duration::from_millis(4);
const REST: Duration = Duration::from_millis(12);
/// In a longer document only the pages that were seen are counted exactly:
/// the lines of all the others would take too much memory.
const MOST: usize = 4000;

impl DocumentView {
    pub fn count_pages(&mut self, cx: &mut Context<Self>) {
        let left = self.word().is_some_and(|e| e.is_page_count_open(MOST));
        if !left || std::mem::replace(&mut self.counting, true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(PAUSE).await;
                let changes = this.update(cx, |v, _| v.word().map(|e| e.changes()));
                while let Ok(true) = this.update(cx, |v, _| {
                    let same = |c: &Option<u64>| v.word().map(|e| e.changes()) == *c;
                    let go_on = changes.as_ref().is_ok_and(same) && !v.is_trial();
                    go_on && v.word_mut().is_some_and(|e| !e.lay_out_some(TURN))
                }) {
                    cx.background_executor().timer(REST).await;
                }
                let done = this.update(cx, |v, cx| {
                    let left = v.word().is_some_and(|e| e.is_page_count_open(MOST));
                    v.counting = left;
                    if !left {
                        cx.notify();
                    }
                    !left
                });
                if done.unwrap_or(true) {
                    break;
                }
            }
        })
        .detach();
    }
}
