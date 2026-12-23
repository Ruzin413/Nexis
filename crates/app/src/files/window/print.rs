//! Hands what is open to the page for printing.

use ed_grid::Selection;
use gpui::{AppContext, Focusable};

use super::*;
use crate::print::{Leaves, OfWorkbook, PrintPane, Subject};

/// Makes the page and puts it in the File tab.
pub(super) fn pane(
    shell: &Entity<Shell>,
    window: &mut Window,
    cx: &mut Context<Files>,
) -> (Entity<PrintPane>, Subscription) {
    let pane = cx.new(PrintPane::new);
    let focus = pane.focus_handle(cx);
    shell.update(cx, |s, cx| s.set_print_page(pane.clone().into(), focus, cx));
    let leaves = cx.subscribe_in(&pane, window, |this, pane, event: &Leaves, window, cx| {
        let notice = event.0.clone();
        let seen = this.shell.read(cx).shows_print();
        this.shell.update(cx, |s, cx| {
            if let Some(notice) = notice {
                s.set_notice(Some(notice.into()), cx);
            }
            if seen {
                let kind = s.kind();
                s.show_editor(kind, window, cx);
            }
        });
        if seen {
            pane.update(cx, |p, cx| p.close(cx));
        }
    });
    (pane, leaves)
}

impl Files {
    #[cfg(test)]
    pub fn print_page(&self) -> Entity<PrintPane> {
        self.print.clone()
    }

    pub(super) fn show_print(&mut self, cx: &mut Context<Self>) {
        let kind = self.shell.read(cx).kind();
        let name = self.name(kind);
        let title = Path::new(&name).file_stem();
        let title = title.map_or(name.clone(), |t| t.to_string_lossy().into_owned());
        let (subject, current) = match kind {
            Kind::Word => {
                let page = self.document.update(cx, |d, _| {
                    d.word_mut().map(|e| (e.doc().clone(), e.page_info().0))
                });
                match page {
                    Some(_) if self.letters.is_some() => match self.letters_to_print() {
                        Some(letters) => (letters, 0),
                        None => return,
                    },
                    Some((doc, page)) => (Subject::Word(Box::new(doc)), page.saturating_sub(1)),
                    None => return,
                }
            }
            Kind::Presentation => {
                let editor = self.slides.read(cx).editor();
                let pres = editor.presentation().clone();
                // Hidden slides are not printed and not counted.
                let shown = |id: &&_| pres.slide(**id).is_some_and(|s| !s.hidden);
                let before = pres.slide_ids().iter().take(editor.current());
                let before = before.filter(shown).count();
                (Subject::Slides(Box::new(pres)), before)
            }
            Kind::Excel => {
                if !self.sheet.update(cx, |view, cx| view.commit_edit(cx)) {
                    return;
                }
                let view = self.sheet.read(cx);
                let selection: Selection = view.selection();
                let folder = self.folder(kind);
                let book = OfWorkbook {
                    workbook: Arc::new(view.book().workbook().clone()),
                    shown: view.sheet_index(),
                    selected: (!selection.is_cell()).then(|| selection.rect().into()),
                    file: name,
                    folder,
                };
                (Subject::Sheets(Box::new(book)), 0)
            }
            Kind::Pdf => match self.pdf.read(cx).file() {
                Some(file) => {
                    let page = self.pdf.read(cx).current_page();
                    (Subject::Pdf(file.document.clone()), page)
                }
                None => return,
            },
        };
        self.print
            .update(cx, |p, cx| p.open(subject, title, current, cx));
    }

    /// The folder of the file, as headers of pages show it.
    fn folder(&self, kind: Kind) -> String {
        let folder = self.path(kind).and_then(Path::parent);
        folder.map_or(String::new(), |f| {
            format!("{}{}", f.display(), std::path::MAIN_SEPARATOR)
        })
    }

    /// Page Layout view shows the name of the file in headers.
    pub(super) fn tell_pages(&mut self, cx: &mut Context<Self>) {
        let about = ed_grid::PageAbout {
            file: self.name(Kind::Excel),
            folder: self.folder(Kind::Excel),
            ..Default::default()
        };
        self.sheet.update(cx, |s, cx| s.set_page_about(about, cx));
    }

    /// The pages for printing take memory: they go once nobody looks.
    pub(super) fn tidy_print(&mut self, cx: &mut Context<Self>) {
        if self.print.read(cx).is_open() && !self.shell.read(cx).shows_print() {
            self.print.update(cx, |p, cx| p.close(cx));
        }
    }
}
