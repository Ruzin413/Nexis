//! Takes slides out of another presentation, off the window's thread.

use super::*;
use crate::deck::TakeSlides;

/// How often the work is done anew because the user went on editing.
const TRIES: usize = 4;

async fn take(
    this: &WeakEntity<Files>,
    ask: &TakeSlides,
    cx: &mut AsyncWindowContext,
) -> Option<Result<(), String>> {
    for _ in 0..TRIES {
        let (base, (pres, after, changes)) = this
            .update(cx, |this, cx| {
                let base = this.deck.base();
                (base, this.slides.update(cx, |s, cx| s.ready_to_take(cx)))
            })
            .ok()?;
        let Some(base) = base else {
            return Some(Err("Save this presentation first.".into()));
        };
        let place = ask.place;
        let ask = ask.clone();
        let work = cx
            .background_executor()
            .spawn(async move { base.reuse(&pres, &ask.file, &ask.which, ask.keep_design, after) });
        let taken = match work.await {
            Ok(taken) => taken,
            Err(e) => return Some(Err(e.to_string())),
        };
        let done = this
            .update_in(cx, |this, window, cx| {
                if this.slides.read(cx).editor().changes() != changes {
                    return false;
                }
                this.deck.set_base(Arc::new(taken.file.clone()));
                this.slides
                    .update(cx, |s, cx| s.put_taken(taken, place, window, cx));
                true
            })
            .ok()?;
        if done {
            return Some(Ok(()));
        }
    }
    Some(Err("The presentation changed meanwhile. Try again.".into()))
}

impl Files {
    pub(super) fn take_slides(&mut self, ask: TakeSlides, w: &mut Window, cx: &mut Context<Self>) {
        if self.working {
            return;
        }
        self.working = true;
        self.busy(Some(format!("Taking slides from {}\u{2026}", ask.name)), cx);
        cx.spawn_in(w, async move |this, cx| {
            let result = take(&this, &ask, cx).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.working = false;
                this.busy(None, cx);
                this.update_title(window, cx);
            });
            if let Some(Err(why)) = result {
                let title = format!("The slides of {} could not be taken", ask.name);
                tell(cx, PromptLevel::Info, &title, &why).await;
            }
        })
        .detach();
    }
}
