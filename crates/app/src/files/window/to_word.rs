//! Makes a Word document of the PDF file that shows, while the window goes
//! on working. The PDF file stays as it is.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use ed_pdf_word::Error;
use ed_ui::Making;

use super::*;
use crate::pdf_word;

/// Files that take less than this show no bar.
const SOON: Duration = Duration::from_millis(400);
const STEP: Duration = Duration::from_millis(120);

/// The work that goes on; it ends when this goes away.
pub(super) struct Work {
    stop: Arc<AtomicBool>,
}

impl Drop for Work {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Files {
    pub(super) fn stop_making(&mut self, cx: &mut Context<Self>) {
        self.making = None;
        self.shell
            .update(cx, |shell, cx| shell.set_making(false, None, cx));
    }

    pub(super) fn make_word(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(file) = self.pdf.read(cx).file().filter(|_| self.making.is_none()) else {
            return;
        };
        let name = self.name(Kind::Pdf);
        let stop = Arc::new(AtomicBool::new(false));
        self.making = Some(Work { stop: stop.clone() });
        self.shell
            .update(cx, |shell, cx| shell.set_making(true, None, cx));
        cx.spawn_in(window, async move |this, cx| {
            let made = make(&this, file, &name, stop.clone(), cx).await;
            // Another one may have been started after this was stopped.
            if stop.load(Ordering::Relaxed) {
                return;
            }
            let _ = this.update(cx, |this, cx| this.stop_making(cx));
            match made {
                Ok((doc, told)) => {
                    let _ = show(&this, doc, told, cx).await;
                }
                Err(Error::Stopped) => {}
                Err(e) => {
                    let title = format!("No Word document could be made of {name}");
                    tell(cx, PromptLevel::Critical, &title, &e.to_string()).await;
                }
            }
        })
        .detach();
    }
}

type Made = Result<(ed_model::doc::Doc, String), Error>;

/// Reads the pages away from the window and shows how far that is.
async fn make(
    this: &WeakEntity<Files>,
    file: Arc<PdfFile>,
    name: &str,
    stop: Arc<AtomicBool>,
    cx: &mut AsyncWindowContext,
) -> Made {
    let pages = file.pages.len();
    let done = Arc::new(AtomicUsize::new(0));
    let (told, name) = (done.clone(), name.to_owned());
    let (this, ended) = (this.clone(), stop.clone());
    let bar = cx.spawn(async move |cx| {
        cx.background_executor().timer(SOON).await;
        while !ended.load(Ordering::Relaxed) {
            let making = Making {
                name: name.clone().into(),
                done: told.load(Ordering::Relaxed),
                pages,
            };
            let shown = this.update(cx, |this, cx| {
                this.shell
                    .update(cx, |shell, cx| shell.set_making(true, Some(making), cx))
            });
            if shown.is_err() {
                return;
            }
            cx.background_executor().timer(STEP).await;
        }
    });
    let made = cx
        .background_executor()
        .spawn(async move {
            pdf_word::convert(&file.document, &|pages| {
                done.fetch_max(pages, Ordering::Relaxed);
                !stop.load(Ordering::Relaxed)
            })
        })
        .await;
    drop(bar);
    made
}

/// Puts the document on the Word page, without a name, once no other command
/// is at work and unsaved work there is dealt with.
async fn show(
    this: &WeakEntity<Files>,
    doc: ed_model::doc::Doc,
    told: String,
    cx: &mut AsyncWindowContext,
) -> Option<()> {
    loop {
        let is_free = this
            .update(cx, |this, _| !std::mem::replace(&mut this.working, true))
            .ok()?;
        if is_free {
            break;
        }
        cx.background_executor().timer(STEP).await;
    }
    let go = confirm(this, cx, Leave::ReplaceWord).await;
    this.update_in(cx, |this, window, cx| {
        this.working = false;
        if go == Some(true) {
            this.install_word(doc, WordFile::new(), true, cx);
            this.shell.update(cx, |shell, cx| {
                shell.show_editor(Kind::Word, window, cx);
                let told = (!told.is_empty()).then(|| told.into());
                shell.set_file_notice(Kind::Word, told, cx);
            });
        }
        this.update_title(window, cx);
    })
    .ok()
}

/// What to do with a PDF file that was chosen in the Open dialog.
pub(super) async fn open_pdf(
    this: &WeakEntity<Files>,
    path: PathBuf,
    cx: &mut AsyncWindowContext,
) -> Option<()> {
    let answer = ask(
        cx,
        PromptLevel::Info,
        &format!("How do you want to open {}?", file_name(&path)),
        "To change its text, Nexis can make a Word document of it. The PDF file stays as it is.",
        &["Read it", "Edit as a Word document", "Cancel"],
    )
    .await;
    if !matches!(answer, Some(0 | 1)) {
        return Some(());
    }
    open_path(this, path.clone(), None, cx).await?;
    this.update_in(cx, |this, window, cx| {
        if answer == Some(1) && this.path(Kind::Pdf) == Some(&path) {
            this.make_word(window, cx);
        }
    })
    .ok()
}
