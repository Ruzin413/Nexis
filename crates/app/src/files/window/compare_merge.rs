//! The finished letters of a mail merge: one new document, or the page for
//! printing. Nothing is sent anywhere.

use super::*;
use crate::print::Subject;
use crate::view::{FinishMail, MailTo, people_text as some};

/// For how many it is, and who got none.
fn told(people: usize, skipped: usize) -> String {
    match skipped {
        0 => format!("Made for {}.", some(people)),
        n => format!("Made for {}. A rule left out {}.", some(people), some(n)),
    }
}

async fn finish(
    this: &WeakEntity<Files>,
    ask: FinishMail,
    cx: &mut AsyncWindowContext,
) -> Option<()> {
    let job = this
        .update(cx, |this, cx| {
            let job = this.document.read(cx).mail_job(ask.who.clone())?;
            let text = format!("Writing for {}\u{2026}", some(job.count()));
            this.busy(Some(text), cx);
            Some(job)
        })
        .ok()??;
    let made = cx
        .background_executor()
        .spawn(async move { job.run() })
        .await;
    this.update(cx, |this, cx| this.busy(None, cx)).ok()?;
    let told = told(made.people, made.skipped);
    if made.written == 0 {
        let title = "There is nothing to print";
        tell(cx, PromptLevel::Info, title, &told).await;
        return Some(());
    }
    if ask.to == MailTo::Printer {
        let doc = Box::new(made.doc);
        return this.update(cx, |this, _| this.letters = Some(doc)).ok();
    }
    if !confirm(this, cx, replacing(Kind::Word)).await? {
        return Some(());
    }
    this.update_in(cx, |this, window, cx| {
        let link = this.word.derived();
        this.install_word(made.doc, link, true, cx);
        this.shell.update(cx, |s, cx| {
            s.show_editor(Kind::Word, window, cx);
            // Goes away with the document it is about.
            s.set_file_notice(Kind::Word, Some(told.into()), cx);
        });
        this.update_title(window, cx);
    })
    .ok()
}

impl Files {
    pub(super) fn finish_mail(
        &mut self,
        ask: FinishMail,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if std::mem::replace(&mut self.working, true) {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            finish(&this, ask, cx).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.working = false;
                this.update_title(window, cx);
                if this.letters.is_some() {
                    this.shell.update(cx, |s, cx| s.show_print(window, cx));
                }
            });
        })
        .detach();
    }

    /// The letters that wait to be printed instead of the document.
    pub(super) fn letters_to_print(&mut self) -> Option<Subject> {
        self.letters.take().map(Subject::Word)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_for_how_many() {
        assert_eq!(told(1, 0), "Made for 1 person.");
        assert_eq!(told(1000, 0), "Made for 1,000 people.");
        assert_eq!(told(3, 2), "Made for 3 people. A rule left out 2 people.");
    }
}
