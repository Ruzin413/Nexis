//! Several windows on one workbook: each has a frame of its own, and the
//! files behind them are the same.

use gpui::{AnyWindowHandle, WindowId};

use super::*;

/// A window that shows what is open.
pub(super) struct Open {
    handle: AnyWindowHandle,
    shell: Entity<Shell>,
    print: Entity<crate::print::PrintPane>,
    templates: Entity<Gallery>,
    _subscriptions: Vec<Subscription>,
}

impl Open {
    pub(super) fn shell(&self) -> &Entity<Shell> {
        &self.shell
    }

    pub(super) fn keep(&mut self, subscription: Subscription) {
        self._subscriptions.push(subscription);
    }

    pub(super) fn templates(&self) -> &Entity<Gallery> {
        &self.templates
    }
}

fn id_of(window: &Window) -> WindowId {
    window.window_handle().window_id()
}

impl Files {
    /// A window begins to show what is open. Its commands come here.
    pub fn add_window(
        &mut self,
        shell: Entity<Shell>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (print, leaves) = print::pane(&shell, window, cx);
        let templates = gallery::place(&shell, own::folder(&self.prefs), window, cx);
        let assistant = self.assistant.downgrade();
        templates.update(cx, |t, _| t.know_assistant(assistant));
        self.add_window_with(shell, print, templates, leaves, window, cx);
        self.show_updates(window, cx);
        self.one_or_more(cx);
        // Keys go to the window they are pressed in, before anything else.
        let this = cx.weak_entity();
        self.keys = Some(cx.intercept_keystrokes(move |_, window, cx| {
            let _ = this.update(cx, |this, cx| this.enter(window, cx));
        }));
        self.refresh_lists(cx);
        self.update_title(window, cx);
    }

    pub(super) fn add_window_with(
        &mut self,
        shell: Entity<Shell>,
        print: Entity<crate::print::PrintPane>,
        templates: Entity<Gallery>,
        leaves: Subscription,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut subscriptions = self.listen(&shell, window, cx);
        subscriptions.push(leaves);
        let handle = window.window_handle();
        self.sheet
            .update(cx, |s, _| s.add_window(handle.window_id()));
        self.windows.push(Open {
            handle,
            shell,
            print,
            templates,
            _subscriptions: subscriptions,
        });
    }

    pub(super) fn is_front(&self, window: &Window, cx: &App) -> bool {
        self.windows.len() < 2 || self.sheet.read(cx).is_front(id_of(window))
    }

    /// The user works in this window now.
    pub(super) fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.windows.len() < 2 {
            return;
        }
        let id = id_of(window);
        if let Some(open) = self.windows.iter().find(|o| o.handle.window_id() == id) {
            self.shell = open.shell.clone();
            self.print = open.print.clone();
            self.templates = open.templates.clone();
            self.sheet.update(cx, |s, cx| s.enter_window(id, cx));
        }
    }

    /// The workbook and the other pages, for one more window.
    pub fn pages(&self) -> (Entity<SheetView>, crate::Pages) {
        let pages = crate::Pages {
            document: self.document.clone(),
            slides: self.slides.clone(),
            pdf: self.pdf.clone(),
        };
        (self.sheet.clone(), pages)
    }

    /// Another file comes into this window: the others go, as they showed
    /// the one before.
    pub(super) fn close_others(&mut self, cx: &mut Context<Self>) {
        if self.windows.len() < 2 {
            return;
        }
        let here = self.shell.entity_id();
        let (kept, gone): (Vec<_>, Vec<_>) = std::mem::take(&mut self.windows)
            .into_iter()
            .partition(|o| o.shell.entity_id() == here);
        self.windows = kept;
        for open in gone {
            let id = open.handle.window_id();
            self.sheet.update(cx, |s, _| s.remove_window(id));
            // Its own drawing may be under way.
            cx.defer(move |cx| {
                let _ = open
                    .handle
                    .update(cx, |_, window, _| window.remove_window());
            });
        }
        self.one_or_more(cx);
        self.name_windows(None, cx);
    }

    /// While there are several, each shows the workbook only.
    fn one_or_more(&self, cx: &mut Context<Self>) {
        let several = self.windows.len() > 1;
        for open in &self.windows {
            open.shell.update(cx, |s, cx| s.set_only_kind(several, cx));
        }
    }

    /// Closes one of several windows. False when it is the last one.
    pub(super) fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.windows.len() < 2 {
            return false;
        }
        let id = id_of(window);
        self.windows.retain(|o| o.handle.window_id() != id);
        self.sheet.update(cx, |s, cx| {
            s.remove_window(id);
            cx.notify();
        });
        if let Some(next) = self.windows.first() {
            self.shell = next.shell.clone();
            self.print = next.print.clone();
            self.templates = next.templates.clone();
        }
        self.one_or_more(cx);
        self.name_windows(None, cx);
        true
    }

    /// Puts the names of what is open into every window: "Report:2" in the
    /// second of a workbook. `here` is the window that calls.
    pub(super) fn name_windows(&mut self, mut here: Option<&mut Window>, cx: &mut Context<Self>) {
        let modified = self.sheet.read(cx).book().is_modified();
        let name = self.link.name(UNTITLED);
        let word_modified = self.word_modified(cx);
        let word_name = self.word.name(UNTITLED_DOC);
        let slides_modified = self.slides_modified(cx);
        let slides_name = self.deck.name(UNTITLED_SLIDES);
        let pdf_name = self.name(Kind::Pdf);
        let several = self.windows.len() > 1;
        for (i, open) in self.windows.iter().enumerate() {
            let name = match several {
                true => format!("{name}:{}", i + 1),
                false => name.clone(),
            };
            let title = open.shell.update(cx, |s, cx| {
                s.set_sheet_title(name.into(), modified, cx);
                s.set_document_title(word_name.clone().into(), word_modified, cx);
                s.set_slides_title(slides_name.clone().into(), slides_modified, cx);
                s.set_pdf_title(pdf_name.clone().into(), cx);
                s.title()
            });
            let title = match title.is_empty() {
                true => "Nexis".to_owned(),
                false => format!("{title} - Nexis"),
            };
            match &mut here {
                Some(w) if w.window_handle() == open.handle => w.set_window_title(&title),
                _ => {
                    let _ = open
                        .handle
                        .update(cx, |_, window, _| window.set_window_title(&title));
                }
            }
        }
    }
}
