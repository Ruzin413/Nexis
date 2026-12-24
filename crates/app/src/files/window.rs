//! Carries out file commands in the window: file dialogs, the questions
//! before work is thrown away, the busy cover, the title, autosave and
//! closing, for the workbook and the Word document alike. The rules live in
//! the window-free modules next to this one.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ed_grid::{Book, SheetEvent, SheetView};
use ed_store::{DocId, Store};
use ed_ui::home::RecoveryRow;
use ed_ui::settings::{About, Preferences, Settings, SettingsEvent};
use ed_ui::theme;
use ed_ui::{FileCommand, Kind, Password, Shell, ShellEvent};
use gpui::{
    App, AsyncWindowContext, Context, Entity, PathPromptOptions, PromptLevel, Subscription, Task,
    WeakEntity, Window,
};

use super::Setup;
use super::disk::{self, FileKind, ReadError, RealIo, Stamp, WriteError};
use super::guard::{self, Leave, Question, Then, Work};
use super::link::{Check, SaveError};
use super::recent;
use super::recovery::{self, Autosaver, Job, Left, Session, Timer};
use super::sheet_file::{self, SheetFile};
use super::slides_file::{self, SlidesFile};
use super::word_file::{self, WordFile};
use crate::ai::panel::Assistant;
use crate::ai::saved::{ago, now_ms};
use crate::deck::{LeaveSlide, MakeAlbum, SlidesView, TakeSlides};
use crate::gallery::{self, Gallery};
use crate::habits::Kept;
use crate::pdf_export;
use crate::pdf_view::PdfView;
use crate::pdf_view::file::{PdfFile, Refused};
use crate::preferences;
use crate::view::{DocumentView, FinishMail};

mod album;
mod compare;
mod compare_merge;
mod designed;
mod info;
mod own;
mod print;
mod reuse;
mod several;
mod to_word;
mod updating;

/// The name of a workbook that was never saved.
const UNTITLED: &str = "Book1";
/// The name of a document that was never saved.
const UNTITLED_DOC: &str = "Document1";
/// The name of a presentation that was never saved.
const UNTITLED_SLIDES: &str = "Presentation1";
/// How often autosave looks whether a copy is due.
const TICK: Duration = Duration::from_secs(1);

/// The file extension of each kind.
fn ext(kind: Kind) -> &'static str {
    match kind {
        Kind::Excel => "xlsx",
        Kind::Word => "docx",
        Kind::Presentation => "pptx",
        Kind::Pdf => "pdf",
    }
}

/// The name of an unsaved document of each kind.
fn untitled(kind: Kind) -> &'static str {
    match kind {
        Kind::Excel => UNTITLED,
        Kind::Word => UNTITLED_DOC,
        Kind::Presentation => UNTITLED_SLIDES,
        Kind::Pdf => "Copy",
    }
}

/// What closes when a document of `kind` is replaced.
fn replacing(kind: Kind) -> Leave {
    match kind {
        Kind::Excel => Leave::ReplaceSheet,
        Kind::Word => Leave::ReplaceWord,
        Kind::Presentation => Leave::ReplaceSlides,
        Kind::Pdf => Leave::ReplacePdf,
    }
}

/// "Unsaved workbook" and the like.
fn unsaved_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Excel => "Unsaved workbook",
        Kind::Word => "Unsaved document",
        Kind::Presentation => "Unsaved presentation",
        Kind::Pdf => "PDF file",
    }
}

/// Autosave state of one open document.
#[derive(Default)]
struct Copies {
    timer: Timer,
    /// This window's recovery copy in the store, if one was written.
    copy: Option<DocId>,
}

pub struct Files {
    shell: Entity<Shell>,
    sheet: Entity<SheetView>,
    document: Entity<DocumentView>,
    slides: Entity<SlidesView>,
    pdf: Entity<PdfView>,
    print: Entity<crate::print::PrintPane>,
    templates: Entity<Gallery>,
    /// The letters of a mail merge, on their way to the page for printing.
    letters: Option<Box<ed_model::doc::Doc>>,
    assistant: Entity<Assistant>,
    link: SheetFile,
    word: WordFile,
    deck: SlidesFile,
    /// The PDF file shown.
    pdf_path: Option<PathBuf>,
    store: Arc<Mutex<Store>>,
    session: Session,
    autosaver: Autosaver,
    sheet_copies: Copies,
    word_copies: Copies,
    slides_copies: Copies,
    /// Stays empty: PDF files are only read.
    pdf_copies: Copies,
    /// The Word document's change count when last seen.
    word_changes: u64,
    /// The same for the presentation.
    slides_changes: u64,
    /// Copies left by sessions that crashed, offered on the start page.
    left: Vec<Left>,
    prefs: Preferences,
    /// What the data store has of this.
    kept: Kept,
    /// The run before this one ended in a crash.
    crashed: bool,
    /// A command is running; others are ignored until it ends.
    working: bool,
    /// A Word document is being made of the PDF file.
    making: Option<to_word::Work>,
    /// The user agreed to close; the window may go.
    closing: bool,
    _tick: Task<()>,
    /// Those that show what is open. `shell` and `print` belong to the one
    /// the user works in.
    windows: Vec<several::Open>,
    keys: Option<Subscription>,
    /// Nothing in a Nexis made by hand, which has no newer ones.
    updates: Option<Entity<crate::updates::Updates>>,
}

impl Files {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        shell: Entity<Shell>,
        sheet: Entity<SheetView>,
        document: Entity<DocumentView>,
        slides: Entity<SlidesView>,
        pdf: Entity<PdfView>,
        assistant: Entity<Assistant>,
        setup: Setup,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let session = Session::start(setup.sessions.as_deref(), now_ms());
        let (left, prefs) = match setup.store.lock() {
            Ok(store) => (
                recovery::left_behind(&store, &session),
                preferences::load(&store),
            ),
            Err(_) => Default::default(),
        };
        let settings = shell.read(cx).settings();
        let (print, print_leaves) = print::pane(&shell, window, cx);
        let templates = gallery::place(&shell, own::folder(&prefs), window, cx);
        templates.update(cx, |t, _| t.know_assistant(assistant.downgrade()));
        let tick = cx.spawn(async move |this: WeakEntity<Files>, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                if this.update(cx, |this, cx| this.tick(cx)).is_err() {
                    break;
                }
            }
        });
        // Asked either way, so that the news is told once.
        let crashed = crate::crash::take_mark();
        let news = setup.problem.or_else(|| {
            (crashed && !left.is_empty()).then(|| {
                "Nexis closed unexpectedly last time. The work it kept is on the start page, \
                 under \u{201c}Recover unsaved work\u{201d}."
                    .to_owned()
            })
        });
        if let Some(problem) = news {
            shell.update(cx, |s, cx| s.set_notice(Some(problem.into()), cx));
        }
        let link = SheetFile::new(sheet.read(cx).book());
        let mut this = Files {
            shell,
            sheet,
            document,
            slides,
            pdf,
            print,
            templates,
            letters: None,
            assistant,
            link,
            word: WordFile::new(),
            deck: slides_file::blank().1,
            pdf_path: None,
            autosaver: Autosaver::start(setup.store.clone()),
            store: setup.store,
            session,
            sheet_copies: Copies::default(),
            word_copies: Copies::default(),
            slides_copies: Copies::default(),
            pdf_copies: Copies::default(),
            word_changes: 0,
            slides_changes: 0,
            left,
            prefs,
            kept: Kept::now(cx),
            crashed,
            working: false,
            making: None,
            closing: false,
            _tick: tick,
            windows: Vec::new(),
            keys: None,
            updates: None,
        };
        let (shell, print) = (this.shell.clone(), this.print.clone());
        let templates = this.templates.clone();
        this.add_window_with(shell, print, templates, print_leaves, window, cx);
        settings.update(cx, |s, cx| {
            s.set_preferences(this.prefs.clone(), cx);
            s.set_about(about(false), cx);
        });
        this.apply_look(window, cx);
        this.renew_blank_word(cx);
        this.refresh_lists(cx);
        this.update_title(window, cx);
        this
    }

    /// What a window that shows the files is listened to for.
    fn listen(
        &self,
        shell: &Entity<Shell>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Subscription> {
        let settings = shell.read(cx).settings();
        vec![
            cx.subscribe_in(&settings, window, |this, _, event, window, cx| {
                this.enter(window, cx);
                this.on_settings(event, window, cx)
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.enter(window, cx);
                }
            }),
            cx.observe_window_appearance(window, |this, window, cx| this.apply_look(window, cx)),
            cx.subscribe_in(
                shell,
                window,
                |this, _, event: &ShellEvent, window, cx| match event {
                    ShellEvent::KindChanged(kind) => {
                        if *kind != Kind::Excel {
                            this.close_others(cx);
                        }
                        this.update_title(window, cx)
                    }
                    ShellEvent::File(command) => {
                        this.enter(window, cx);
                        this.command(command.clone(), window, cx)
                    }
                    _ => {}
                },
            ),
            cx.subscribe_in(
                &self.sheet.clone(),
                window,
                |this, sheet, event: &SheetEvent, window, cx| {
                    if !this.is_front(window, cx) {
                        return;
                    }
                    if *event == SheetEvent::Changed {
                        if this.sheet.read(cx).book().is_modified() {
                            this.sheet_copies.timer.changed(now_ms());
                        }
                        this.update_title(window, cx);
                    }
                    crate::sheet::answer(sheet, event, window, cx);
                },
            ),
            cx.observe_in(
                &self.document.clone(),
                window,
                |this, document, window, cx| {
                    let (changes, modified) = document
                        .read(cx)
                        .word()
                        .map_or((0, false), |e| (e.changes(), e.is_modified()));
                    if changes != this.word_changes {
                        this.word_changes = changes;
                        if modified {
                            this.word_copies.timer.changed(now_ms());
                        }
                        this.update_title(window, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &self.document.clone(),
                window,
                |this, _, ask: &FinishMail, window, cx| {
                    if this.is_front(window, cx) {
                        this.finish_mail(ask.clone(), window, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &self.slides.clone(),
                window,
                |this, _, ask: &LeaveSlide, window, cx| {
                    if this.is_front(window, cx) {
                        let (base, ask) = (this.deck.base(), ask.clone());
                        let (mark, ending) = (ask.mark.clone(), ask.ending);
                        let write = move || ask.write(base.as_deref());
                        crate::copied::leave(&mark, ending, write, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &self.slides.clone(),
                window,
                |this, _, ask: &TakeSlides, window, cx| {
                    if this.is_front(window, cx) {
                        this.take_slides(ask.clone(), window, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &self.slides.clone(),
                window,
                |this, _, ask: &MakeAlbum, window, cx| {
                    if this.is_front(window, cx) {
                        this.make_album(ask.clone(), window, cx);
                    }
                },
            ),
            cx.observe_in(&self.slides.clone(), window, |this, slides, window, cx| {
                let e = slides.read(cx).editor();
                let (changes, modified) = (e.changes(), e.is_modified());
                if changes != this.slides_changes {
                    this.slides_changes = changes;
                    if modified {
                        this.slides_copies.timer.changed(now_ms());
                    }
                    this.update_title(window, cx);
                }
            }),
        ]
    }

    /// Opens what the window starts with: `file`, or the last file if the
    /// user wants that and the start page would show otherwise.
    pub fn start(
        &mut self,
        file: Option<PathBuf>,
        on_start_page: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // After an update everything is as it was before.
        if file.is_none() && self.reopen(window, cx) {
            return;
        }
        // Work to recover is offered on the start page, and a file that made
        // Nexis crash must not do so again at every start.
        let last = self.prefs.open_last && on_start_page && self.left.is_empty() && !self.crashed;
        let file = file.or_else(|| {
            let store = self.store.lock().ok().filter(|_| last)?;
            let recent = store.list_recent_files(1).ok()?;
            Some(PathBuf::from(&recent.first()?.path)).filter(|p| p.is_file())
        });
        if let Some(path) = file {
            self.command(FileCommand::OpenPath(path), window, cx);
        }
    }

    fn on_settings(&mut self, event: &SettingsEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            SettingsEvent::Changed(prefs) => self.set_preferences(prefs.clone(), window, cx),
            SettingsEvent::PickFolder => cx
                .spawn_in(window, async move |this, cx| pick_folder(&this, cx).await)
                .detach(),
            SettingsEvent::LicenceTexts => {
                if let Some(file) = licence_texts() {
                    ed_ui::outside::open_file(&file, cx);
                }
            }
            SettingsEvent::LookForUpdate => self.look_now(cx),
            SettingsEvent::Spelling => crate::view::spell_dialogs::open_options(0, window, cx),
            SettingsEvent::Close => {}
        }
    }

    /// Keeps the settings and puts them into effect.
    fn set_preferences(&mut self, prefs: Preferences, window: &mut Window, cx: &mut Context<Self>) {
        let saved = match self.store.lock() {
            Ok(mut store) => preferences::save(&mut store, &prefs),
            Err(_) => Err("The settings could not be saved.".to_owned()),
        };
        if let Err(why) = saved {
            self.shell
                .update(cx, |s, cx| s.set_notice(Some(why.into()), cx));
        }
        if (&prefs.font, prefs.size) != (&self.prefs.font, self.prefs.size) {
            crate::view::design_default::letters_changed(&prefs);
        }
        let looks = prefs.look_for_updates != self.prefs.look_for_updates;
        self.prefs = prefs;
        if looks {
            self.follow_updates(cx);
        }
        self.apply_look(window, cx);
        self.renew_blank_word(cx);
        if !self.prefs.copies {
            Kind::ALL.into_iter().for_each(|kind| self.drop_copy(kind));
        }
    }

    fn apply_look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let look = theme::set_look(self.prefs.look, window.appearance());
        let pages = crate::dark::set_pages(self.prefs.dark_pages && theme::is_dark());
        if look || pages {
            cx.refresh_windows();
        }
    }

    /// Gives a document nobody has typed in or named the font and size for
    /// new ones.
    fn renew_blank_word(&mut self, cx: &mut Context<Self>) {
        let blank = preferences::blank_word(&self.prefs);
        let untouched = self.document.read(cx).word().is_some_and(|e| {
            let doc = e.doc();
            self.word.path().is_none()
                && !e.is_modified()
                && doc.defaults != blank.defaults
                && preferences::is_blank(doc)
        });
        if untouched {
            // Not `install_word`: a chat that has begun goes on.
            self.word = WordFile::new();
            self.document.update(cx, |d, cx| d.set_document(blank, cx));
            self.word_changes = self.document.read(cx).word().map_or(0, |e| e.changes());
        }
    }

    /// Carries out a command from the shell, a key or the command line.
    pub fn command(&mut self, command: FileCommand, window: &mut Window, cx: &mut Context<Self>) {
        if let FileCommand::RemoveRecent(path) = &command {
            if let Ok(mut store) = self.store.lock() {
                let _ = store.remove_recent_file(&path.to_string_lossy());
            }
            self.refresh_lists(cx);
            return;
        }
        if command == FileCommand::StopPdfToWord {
            return self.stop_making(cx);
        }
        if self.working {
            return;
        }
        if command == FileCommand::Close && self.leave(window, cx) {
            return window.remove_window();
        }
        self.working = true;
        cx.spawn_in(window, async move |this, cx| {
            run(&this, command, cx).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.working = false;
                this.update_title(window, cx);
            });
        })
        .detach();
    }

    /// Called when the window is asked to close. Returns false to keep it
    /// open while the user is asked about unsaved work; the window closes
    /// itself after.
    pub fn should_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.closing {
            return true;
        }
        // Only the last window asks about unsaved work.
        if self.windows.len() > 1 {
            return !self.working && self.leave(window, cx);
        }
        self.keep_habits(cx);
        if guard::questions(Leave::CloseWindow, self.work(cx)).is_empty() {
            self.closed();
            return true;
        }
        if self.working {
            return false;
        }
        self.working = true;
        cx.spawn_in(window, async move |this, cx| {
            let agreed = confirm(&this, cx, Leave::CloseWindow)
                .await
                .unwrap_or(false);
            let _ = this.update_in(cx, |this, window, _| {
                this.working = false;
                if agreed {
                    this.closed();
                    window.remove_window();
                }
            });
        })
        .detach();
        false
    }

    fn closed(&mut self) {
        self.closing = true;
        self.drop_copy(Kind::Excel);
        self.drop_copy(Kind::Word);
        self.drop_copy(Kind::Presentation);
        self.autosaver.flush();
        self.session.end();
    }

    fn word_modified(&self, cx: &Context<Self>) -> bool {
        self.document
            .read(cx)
            .word()
            .is_some_and(|e| e.is_modified())
    }

    fn slides_modified(&self, cx: &Context<Self>) -> bool {
        self.slides.read(cx).editor().is_modified()
    }

    fn work(&self, cx: &Context<Self>) -> Work {
        let sheet = self.sheet.read(cx);
        Work {
            sheet_modified: sheet.book().is_modified() || sheet.is_editing(),
            word_modified: self.word_modified(cx),
            slides_modified: self.slides_modified(cx),
        }
    }

    fn name(&self, kind: Kind) -> String {
        match kind {
            Kind::Excel => self.link.name(UNTITLED),
            Kind::Word => self.word.name(UNTITLED_DOC),
            Kind::Presentation => self.deck.name(UNTITLED_SLIDES),
            Kind::Pdf => self.pdf_path.as_deref().map(file_name).unwrap_or_default(),
        }
    }

    fn path(&self, kind: Kind) -> Option<&Path> {
        match kind {
            Kind::Excel => self.link.path(),
            Kind::Word => self.word.path(),
            Kind::Presentation => self.deck.path(),
            Kind::Pdf => self.pdf_path.as_deref(),
        }
    }

    fn update_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self
            .word
            .path()
            .and_then(Path::parent)
            .map(Path::to_path_buf);
        self.document
            .update(cx, |d, _| d.set_folder(folder.as_deref()));
        let folder = self.deck.path().and_then(Path::parent);
        let folder = folder.map(Path::to_path_buf);
        self.slides.update(cx, |s, _| s.set_folder(folder));
        self.tell_pages(cx);
        self.tell_instructions(cx);
        self.name_windows(Some(window), cx);
    }

    fn copies(&mut self, kind: Kind) -> &mut Copies {
        match kind {
            Kind::Excel => &mut self.sheet_copies,
            Kind::Word => &mut self.word_copies,
            Kind::Presentation => &mut self.slides_copies,
            Kind::Pdf => &mut self.pdf_copies,
        }
    }

    /// Writes recovery copies when due, and drops them once the changes
    /// are saved or undone.
    fn tick(&mut self, cx: &mut Context<Self>) {
        self.keep_habits(cx);
        self.tidy_print(cx);
        while let Ok(problem) = self.autosaver.problems.try_recv() {
            self.shell
                .update(cx, |s, cx| s.set_notice(Some(problem.into()), cx));
        }
        let now = now_ms();
        let every = self.prefs.copies.then_some(self.prefs.copy_secs);
        for kind in Kind::ALL {
            let modified = match kind {
                Kind::Excel => self.sheet.read(cx).book().is_modified(),
                Kind::Word => self.word_modified(cx),
                Kind::Presentation => self.slides_modified(cx),
                Kind::Pdf => false,
            };
            let copies = self.copies(kind);
            if modified && every.is_some_and(|secs| copies.timer.due(now, secs)) {
                copies.timer.reset();
                self.write_copy(kind, cx);
            } else if !modified && copies.copy.is_some() {
                self.drop_copy(kind);
            }
        }
    }

    /// Saves what was used last, if that has changed.
    fn keep_habits(&mut self, cx: &App) {
        let now = Kept::now(cx);
        if now != self.kept
            && let Ok(mut store) = self.store.try_lock()
        {
            now.save(&mut store);
            self.kept = now;
        }
    }

    fn write_copy(&mut self, kind: Kind, cx: &mut Context<Self>) {
        let made = match kind {
            Kind::Excel => {
                let book = self.sheet.read(cx).book();
                self.link.snapshot(book).map(|s| {
                    (
                        recovery::Snapshot::from(s),
                        self.session.doc_id(self.link.path()),
                        self.link.stamp(),
                    )
                })
            }
            Kind::Word => match self.document.read(cx).word() {
                Some(e) => Ok((
                    self.word.snapshot(e.doc()).into(),
                    self.session.word_doc_id(self.word.path()),
                    self.word.stamp(),
                )),
                None => return,
            },
            Kind::Presentation => {
                let pres = self.slides.read(cx).editor().presentation();
                Ok((
                    self.deck.snapshot(pres).into(),
                    self.session.id_for(Kind::Presentation, self.deck.path()),
                    self.deck.stamp(),
                ))
            }
            Kind::Pdf => return,
        };
        match made {
            Ok((snapshot, doc, stamp)) => {
                let old = self.copies(kind).copy.take().filter(|old| *old != doc);
                if let Some(old) = old {
                    self.autosaver.send(Job::Delete(old));
                }
                self.autosaver.send(Job::Save {
                    doc: doc.clone(),
                    snapshot,
                    file_modified_at: stamp.and_then(|s| s.modified_ms),
                    at: now_ms(),
                });
                self.copies(kind).copy = Some(doc);
            }
            Err(e) => self.shell.update(cx, |s, cx| {
                s.set_notice(
                    Some(format!("No recovery copy could be made: {e}").into()),
                    cx,
                )
            }),
        }
    }

    fn drop_copy(&mut self, kind: Kind) {
        let copies = self.copies(kind);
        copies.timer.reset();
        if let Some(doc) = copies.copy.take() {
            self.autosaver.send(Job::Delete(doc));
        }
    }

    /// Puts another workbook in the spreadsheet.
    fn install(&mut self, book: Book, link: SheetFile, cx: &mut Context<Self>) {
        self.close_others(cx);
        self.drop_copy(Kind::Excel);
        self.link = link;
        self.sheet.update(cx, |view, cx| view.set_book(book, cx));
        let path = self.path_text();
        self.assistant
            .update(cx, |a, cx| a.sheet_replaced(path, cx));
    }

    /// Puts another document on the Word page.
    fn install_word(
        &mut self,
        doc: ed_model::doc::Doc,
        link: WordFile,
        unsaved: bool,
        cx: &mut Context<Self>,
    ) {
        self.drop_copy(Kind::Word);
        self.shell
            .update(cx, |s, cx| s.set_file_notice(Kind::Word, None, cx));
        self.word = link;
        self.document.update(cx, |d, cx| {
            d.set_document(doc, cx);
            if unsaved && let Some(e) = d.word_mut() {
                e.mark_unsaved();
            }
        });
        self.word_changes = self.document.read(cx).word().map_or(0, |e| e.changes());
        self.assistant.update(cx, |a, cx| a.word_replaced(cx));
    }

    /// Puts another presentation in the view.
    fn install_slides(
        &mut self,
        pres: ed_model::slides::Presentation,
        link: SlidesFile,
        unsaved: bool,
        cx: &mut Context<Self>,
    ) {
        self.drop_copy(Kind::Presentation);
        self.deck = link;
        self.slides.update(cx, |s, cx| {
            s.set_presentation(pres, cx);
            if unsaved {
                s.editor_mut().mark_unsaved();
            }
        });
        self.slides_changes = self.slides.read(cx).editor().changes();
        self.assistant.update(cx, |a, cx| a.slides_replaced(cx));
    }

    /// Shows another PDF file, or none.
    fn install_pdf(&mut self, file: Option<(PdfFile, PathBuf)>, cx: &mut Context<Self>) {
        self.pdf_path = file.as_ref().map(|(_, path)| path.clone());
        self.pdf.update(cx, |view, cx| match file {
            Some((file, _)) => view.show(file, cx),
            None => view.close(cx),
        });
        self.assistant.update(cx, |a, cx| a.pdf_replaced(cx));
    }

    /// Tells the user which fonts of the document are drawn with others.
    fn notice_fonts(&mut self, cx: &mut Context<Self>) {
        let fonts = self
            .document
            .update(cx, |d, _| d.word_mut().map(|e| e.substituted_fonts()))
            .unwrap_or_default();
        let text = (!fonts.is_empty()).then(|| {
            format!(
                "This document uses fonts Nexis does not have, shown with similar ones: {}. Lines may break differently than in Word.",
                fonts.join(", ")
            )
        });
        self.shell.update(cx, |s, cx| {
            s.set_file_notice(Kind::Word, text.map(Into::into), cx)
        });
    }

    fn path_text(&self) -> Option<String> {
        self.link.path().map(|p| p.to_string_lossy().into_owned())
    }

    fn touch_recent(&mut self, path: &Path) {
        if let Ok(mut store) = self.store.lock() {
            let _ = store.touch_recent_file(&path.to_string_lossy(), now_ms());
        }
    }

    fn refresh_lists(&mut self, cx: &mut Context<Self>) {
        let now = now_ms();
        let files = match self.store.lock() {
            Ok(store) => store.list_recent_files(recent::LIMIT).unwrap_or_default(),
            Err(_) => Vec::new(),
        };
        let rows = recent::rows(&files, now, Path::exists);
        let recoveries = self
            .left
            .iter()
            .enumerate()
            .map(|(id, left)| {
                let unsaved = unsaved_name(left.kind);
                let name = left
                    .path
                    .as_deref()
                    .and_then(Path::file_name)
                    .map_or_else(|| unsaved.to_owned(), |n| n.to_string_lossy().into_owned());
                let mut detail = format!("Unsaved changes from {}", ago(now, left.saved_at));
                if let Some(folder) = left.path.as_deref().and_then(Path::parent) {
                    detail += &format!("  ·  {}", folder.to_string_lossy());
                }
                RecoveryRow {
                    id,
                    name: name.into(),
                    detail: detail.into(),
                }
            })
            .collect();
        self.shell.update(cx, |s, cx| {
            s.set_recent(rows, cx);
            s.set_recoveries(recoveries, cx);
        });
    }

    /// Saves the workbook or the document to `target`. Runs on the
    /// window's thread: the document cannot change while it is written.
    fn save_to(
        &mut self,
        kind: Kind,
        target: &Path,
        check: Check,
        cx: &mut Context<Self>,
    ) -> Result<(), SaveError> {
        let before = self.path(kind).map(Path::to_path_buf);
        self.keep_version(target);
        match kind {
            Kind::Excel => {
                let link = &mut self.link;
                self.sheet.update(cx, |view, cx| {
                    view.remember();
                    view.update_book(cx, |book| link.save(book, target, check, &mut RealIo))
                })?;
            }
            Kind::Word => {
                let word = &mut self.word;
                self.document.update(cx, |d, cx| {
                    let r = match d.word_mut() {
                        Some(e) => word.save(e, target, check, &mut RealIo),
                        None => Err(SaveError::Encode("there is no document".into())),
                    };
                    cx.notify();
                    r
                })?;
            }
            Kind::Presentation => {
                let deck = &mut self.deck;
                self.slides.update(cx, |s, cx| {
                    let r = deck.save(s.editor_mut(), target, check, &mut RealIo);
                    cx.notify();
                    r
                })?;
            }
            Kind::Pdf => return Ok(()),
        }
        self.drop_copy(kind);
        self.touch_recent(target);
        if kind == Kind::Excel && before.as_deref() != Some(target) {
            let path = target.to_string_lossy().into_owned();
            self.assistant.update(cx, |a, _| a.sheet_saved_as(path));
        }
        self.refresh_lists(cx);
        Ok(())
    }

    fn busy(&mut self, text: Option<String>, cx: &mut Context<Self>) {
        self.shell
            .update(cx, |s, cx| s.set_busy(text.map(Into::into), cx));
    }
}

/// One command, start to end.
async fn run(this: &WeakEntity<Files>, command: FileCommand, cx: &mut AsyncWindowContext) {
    let _ = match command {
        FileCommand::New(kind) => new(this, kind, cx).await,
        FileCommand::Open => open(this, cx).await,
        FileCommand::OpenPath(path) => open_path(this, path, None, cx).await,
        FileCommand::Unlock(path, password) => open_path(this, path, Some(password), cx).await,
        FileCommand::Save => save_command(this, false, cx).await,
        FileCommand::SaveAs => save_command(this, true, cx).await,
        FileCommand::SavePdf => save_pdf(this, cx).await,
        FileCommand::PdfToWord => this
            .update_in(cx, |this, window, cx| this.make_word(window, cx))
            .ok(),
        FileCommand::Compare(with) => compare::compare(this, with, cx).await,
        FileCommand::Home | FileCommand::Close => home(this, cx).await,
        FileCommand::Restore(id) => restore(this, id, cx).await,
        FileCommand::DiscardRecovery(id) => discard(this, id, cx).await,
        FileCommand::ShowInfo => this.update(cx, |this, cx| this.show_info(cx)).ok(),
        FileCommand::SetProperties(to) => this
            .update(cx, |this, cx| this.set_properties(*to, cx))
            .ok(),
        FileCommand::RemoveInstructions => this
            .update(cx, |this, cx| {
                let kind = this.shell.read(cx).kind();
                this.set_instructions(kind, "", cx);
                this.tell_instructions(cx);
                this.show_info(cx);
            })
            .ok(),
        FileCommand::OpenVersion { id, copy } => info::open_version(this, id, copy, cx).await,
        FileCommand::NewFrom => info::new_from(this, cx).await,
        FileCommand::Template(command) => own::run(this, command, cx).await,
        FileCommand::ShowInFolder(path) => cx.update(|_, cx| cx.reveal_path(&path)).ok(),
        FileCommand::NewWindow => cx
            .update(|window, cx| crate::windows::open(this, window, cx))
            .ok(),
        FileCommand::ShowPrint => this.update(cx, |this, cx| this.show_print(cx)).ok(),
        FileCommand::RemoveRecent(_) | FileCommand::StopPdfToWord => Some(()),
    };
}

/// Shows a message with an OK button and waits for it.
async fn tell(cx: &mut AsyncWindowContext, level: PromptLevel, title: &str, detail: &str) {
    if let Ok(answer) =
        cx.update(|window, cx| window.prompt(level, title, Some(detail), &["OK"], cx))
    {
        let _ = answer.await;
    }
}

/// Asks a question; `None` when it was closed without an answer.
async fn ask(
    cx: &mut AsyncWindowContext,
    level: PromptLevel,
    title: &str,
    detail: &str,
    answers: &[&str],
) -> Option<usize> {
    let answer = cx
        .update(|window, cx| window.prompt(level, title, Some(detail), answers, cx))
        .ok()?;
    answer.await.ok()
}

/// Asks about unsaved work before `leave`. True when it may go ahead.
async fn confirm(
    this: &WeakEntity<Files>,
    cx: &mut AsyncWindowContext,
    leave: Leave,
) -> Option<bool> {
    let work = this.update(cx, |this, cx| this.work(cx)).ok()?;
    for question in guard::questions(leave, work) {
        let kind = match question {
            Question::SaveSheet => Kind::Excel,
            Question::SaveWord => Kind::Word,
            Question::SaveSlides => Kind::Presentation,
        };
        let name = this.update(cx, |this, _| this.name(kind)).ok()?;
        let answer = ask(
            cx,
            PromptLevel::Warning,
            &format!("Save changes to {name}?"),
            "If you don't save, your changes are lost.",
            &guard::SAVE_ANSWERS,
        )
        .await;
        match guard::answer(question, answer) {
            Then::Save => {
                if !save(this, kind, false, cx).await? {
                    return Some(false);
                }
            }
            Then::Discard => this.update(cx, |this, _| this.drop_copy(kind)).ok()?,
            Then::Cancel => return Some(false),
        }
    }
    Some(true)
}

async fn new(this: &WeakEntity<Files>, kind: Kind, cx: &mut AsyncWindowContext) -> Option<()> {
    if kind == Kind::Pdf {
        return Some(());
    }
    if !confirm(this, cx, replacing(kind)).await? {
        return Some(());
    }
    this.update_in(cx, |this, window, cx| {
        match kind {
            Kind::Excel => {
                let book = Book::new();
                let link = SheetFile::new(&book);
                this.install(book, link, cx);
            }
            Kind::Word => {
                let blank = preferences::blank_word(&this.prefs);
                this.install_word(blank, WordFile::new(), false, cx)
            }
            Kind::Presentation => {
                let (pres, link) = slides_file::blank();
                this.install_slides(pres, link, false, cx);
            }
            Kind::Pdf => {}
        }
        this.shell
            .update(cx, |s, cx| s.show_editor(kind, window, cx));
    })
    .ok()
}

async fn home(this: &WeakEntity<Files>, cx: &mut AsyncWindowContext) -> Option<()> {
    if !confirm(this, cx, Leave::GoHome).await? {
        return Some(());
    }
    this.update_in(cx, |this, window, cx| {
        let book = Book::new();
        let link = SheetFile::new(&book);
        this.install(book, link, cx);
        let blank = preferences::blank_word(&this.prefs);
        this.install_word(blank, WordFile::new(), false, cx);
        let (pres, link) = slides_file::blank();
        this.install_slides(pres, link, false, cx);
        this.install_pdf(None, cx);
        this.refresh_lists(cx);
        this.close_others(cx);
        this.shell.update(cx, |s, cx| s.show_home(window, cx));
    })
    .ok()
}

async fn open(this: &WeakEntity<Files>, cx: &mut AsyncWindowContext) -> Option<()> {
    let picked = cx
        .update(|_, cx| {
            cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some("Open".into()),
            })
        })
        .ok()?
        .await
        .ok()?;
    let path = match picked {
        Ok(Some(paths)) => paths.into_iter().next()?,
        Ok(None) => return Some(()),
        Err(e) => {
            tell(
                cx,
                PromptLevel::Critical,
                "The Open dialog did not work",
                &ed_ui::outside::no_dialog(&e),
            )
            .await;
            return Some(());
        }
    };
    if disk::kind_of(&path) == FileKind::Pdf {
        return to_word::open_pdf(this, path, cx).await;
    }
    open_path(this, path, None, cx).await
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(|| path.to_string_lossy(), |n| n.to_string_lossy())
        .into_owned()
}

/// What was read from a file, before it replaces what is open.
enum Read {
    Sheet(Box<(Book, SheetFile)>),
    Word(Box<(ed_model::doc::Doc, WordFile)>),
    Slides(Box<(ed_model::slides::Presentation, SlidesFile)>),
    Pdf(Box<PdfFile>),
    /// A PDF file that needs a password.
    Locked,
}

/// Reads a workbook or document off the window's thread, then shows it once
/// unsaved work it replaces is dealt with. A file that cannot be read
/// changes nothing.
async fn open_path(
    this: &WeakEntity<Files>,
    path: PathBuf,
    password: Option<Password>,
    cx: &mut AsyncWindowContext,
) -> Option<()> {
    let name = file_name(&path);
    if let Some(kind) = super::form::template_kind(&path) {
        return own::open_new(this, kind, path, cx).await;
    }
    let kind = match disk::kind_of(&path) {
        FileKind::Xlsx => Kind::Excel,
        FileKind::Docx => Kind::Word,
        FileKind::Pptx => Kind::Presentation,
        FileKind::Pdf => Kind::Pdf,
        FileKind::NotYet(what) => {
            tell(
                cx,
                PromptLevel::Info,
                &format!("{what} cannot be opened yet"),
                &format!(
                    "{name} was not opened. Nexis opens Word documents (.docx), Excel workbooks (.xlsx), PowerPoint presentations (.pptx) and PDF files for now."
                ),
            )
            .await;
            return Some(());
        }
        FileKind::Unknown => {
            tell(
                cx,
                PromptLevel::Info,
                &format!("Nexis cannot open {name}"),
                "Nexis opens Word documents (.docx), Excel workbooks (.xlsx), PowerPoint presentations (.pptx) and PDF files for now.",
            )
            .await;
            return Some(());
        }
    };
    let already = this
        .update(cx, |this, _| {
            this.path(kind).is_some_and(|p| {
                p == path
                    || cfg!(windows)
                        && p.to_string_lossy().to_lowercase()
                            == path.to_string_lossy().to_lowercase()
            })
        })
        .ok()?;
    if already {
        // It is open: show it as it is, with any unsaved changes.
        return this
            .update_in(cx, |this, window, cx| {
                this.shell
                    .update(cx, |s, cx| s.show_editor(kind, window, cx))
            })
            .ok();
    }
    this.update(cx, |this, cx| {
        this.busy(Some(format!("Opening {name}\u{2026}")), cx)
    })
    .ok()?;
    let reading = path.clone();
    let again = password.is_some();
    let read = cx
        .background_executor()
        .spawn(async move {
            // The stamp is taken first: a change while reading makes the
            // next save ask, never the reverse.
            let stamp = disk::stamp(&reading).ok().flatten();
            let bytes =
                disk::read(&reading).map_err(|e| (e == ReadError::NotFound, e.to_string()))?;
            let read = match kind {
                Kind::Excel => {
                    let (book, link) = sheet_file::read_xlsx(&bytes).map_err(|e| (false, e))?;
                    Read::Sheet(Box::new((book, link.opened(reading, stamp))))
                }
                Kind::Word => {
                    let (doc, link) = word_file::read_docx(&bytes).map_err(|e| (false, e))?;
                    Read::Word(Box::new((doc, link.opened(reading, stamp))))
                }
                Kind::Presentation => {
                    let (pres, link) = slides_file::read_pptx(&bytes).map_err(|e| (false, e))?;
                    Read::Slides(Box::new((pres, link.opened(reading, stamp))))
                }
                Kind::Pdf => {
                    let password = password.map(|p| p.0).unwrap_or_default();
                    match PdfFile::open(bytes, &password) {
                        Ok(file) => Read::Pdf(Box::new(file)),
                        Err(Refused::Locked) => Read::Locked,
                        Err(Refused::Failed(why)) => return Err((false, why)),
                    }
                }
            };
            Ok::<_, (bool, String)>(read)
        })
        .await;
    this.update(cx, |this, cx| this.busy(None, cx)).ok()?;
    let read = match read {
        Ok(Read::Locked) => {
            return this
                .update_in(cx, |this, window, cx| {
                    this.shell
                        .update(cx, |s, cx| s.ask_pdf_password(path, again, window, cx))
                })
                .ok();
        }
        Ok(read) => read,
        Err((true, _)) => {
            let answer = ask(
                cx,
                PromptLevel::Warning,
                &format!("{name} is not there any more"),
                "It may have been moved, renamed or deleted.",
                &["Remove from recent files", "OK"],
            )
            .await;
            if answer == Some(0) {
                this.update(cx, |this, cx| {
                    if let Ok(mut store) = this.store.lock() {
                        let _ = store.remove_recent_file(&path.to_string_lossy());
                    }
                    this.refresh_lists(cx);
                })
                .ok()?;
            }
            return Some(());
        }
        Err((false, why)) => {
            tell(
                cx,
                PromptLevel::Critical,
                &format!("{name} could not be opened"),
                &why,
            )
            .await;
            return Some(());
        }
    };
    if !confirm(this, cx, replacing(kind)).await? {
        return Some(());
    }
    this.update_in(cx, |this, window, cx| {
        match read {
            Read::Sheet(read) => this.install(read.0, read.1, cx),
            Read::Word(read) => this.install_word(read.0, read.1, false, cx),
            Read::Slides(read) => this.install_slides(read.0, read.1, false, cx),
            Read::Pdf(file) => this.install_pdf(Some((*file, path.clone())), cx),
            Read::Locked => {}
        }
        this.touch_recent(&path);
        this.refresh_lists(cx);
        this.shell
            .update(cx, |s, cx| s.show_editor(kind, window, cx));
        this.update_title(window, cx);
    })
    .ok()?;
    if kind == Kind::Word {
        // The fonts are known once the first page is laid out.
        cx.background_executor()
            .timer(Duration::from_millis(300))
            .await;
        this.update(cx, |this, cx| this.notice_fonts(cx)).ok()?;
    }
    Some(())
}

async fn save_command(
    this: &WeakEntity<Files>,
    save_as: bool,
    cx: &mut AsyncWindowContext,
) -> Option<()> {
    let (home, kind) = this
        .update(cx, |this, cx| {
            let shell = this.shell.read(cx);
            (shell.is_home(), shell.kind())
        })
        .ok()?;
    if home {
        return Some(());
    }
    if kind == Kind::Pdf {
        // It is only read, so there is nothing to save but a copy.
        return if save_as {
            copy_pdf(this, cx).await
        } else {
            Some(())
        };
    }
    save(this, kind, save_as, cx).await.map(|_| ())
}

/// Saves the PDF file shown under another name as well.
async fn copy_pdf(this: &WeakEntity<Files>, cx: &mut AsyncWindowContext) -> Option<()> {
    let from = this.update(cx, |this, _| this.pdf_path.clone()).ok()??;
    let target = ask_path(this, Kind::Pdf, Some(&from), cx).await?;
    if target == from {
        return Some(());
    }
    let to = target.clone();
    let copied = cx
        .background_executor()
        .spawn(async move {
            let bytes = disk::read(&from).map_err(|e| e.to_string())?;
            disk::replace_safely(&to, &bytes, &mut RealIo).map_err(|e| e.to_string())
        })
        .await;
    if let Err(why) = copied {
        let title = format!("{} was not saved", file_name(&target));
        tell(cx, PromptLevel::Warning, &title, &why).await;
    }
    Some(())
}

/// Saves the workbook or the document, asking for a name when it has none
/// or `save_as` says so. True when it was saved.
async fn save(
    this: &WeakEntity<Files>,
    kind: Kind,
    save_as: bool,
    cx: &mut AsyncWindowContext,
) -> Option<bool> {
    if kind == Kind::Excel {
        let committed = this
            .update(cx, |this, cx| {
                this.sheet.update(cx, |v, cx| v.commit_edit(cx))
            })
            .ok()?;
        if !committed {
            tell(
                cx,
                PromptLevel::Warning,
                "The cell being edited cannot be entered",
                "Correct the entry or press Esc, then save again.",
            )
            .await;
            return Some(false);
        }
    }
    let current = this
        .update(cx, |this, _| this.path(kind).map(Path::to_path_buf))
        .ok()?;
    let mut target = match (&current, save_as) {
        (Some(path), false) => path.clone(),
        _ => match ask_path(this, kind, current.as_deref(), cx).await {
            Some(path) => path,
            None => return Some(false),
        },
    };
    let mut check = Check::IfUnchanged;
    loop {
        let name = file_name(&target);
        let saved = this
            .update(cx, |this, cx| this.save_to(kind, &target, check, cx))
            .ok()?;
        let error = match saved {
            Ok(()) => return Some(true),
            Err(e) => e,
        };
        match error {
            SaveError::Changed => {
                let answer = ask(
                    cx,
                    PromptLevel::Warning,
                    &format!("{name} was changed by another program"),
                    "It changed on disk after you opened it. Overwriting replaces those changes with yours; Save as keeps both.",
                    &["Overwrite", "Save as", "Cancel"],
                )
                .await;
                match answer {
                    Some(0) => check = Check::Overwrite,
                    Some(1) => match ask_path(this, kind, Some(&target), cx).await {
                        Some(path) => {
                            target = path;
                            check = Check::IfUnchanged;
                        }
                        None => return Some(false),
                    },
                    _ => return Some(false),
                }
            }
            SaveError::Write(
                e @ (WriteError::ReadOnly | WriteError::InUse | WriteError::Denied),
            ) => {
                let answer = ask(
                    cx,
                    PromptLevel::Warning,
                    &format!("{name} cannot be saved"),
                    &format!("{e} You can save a copy under another name."),
                    &["Save as", "Cancel"],
                )
                .await;
                if answer != Some(0) {
                    return Some(false);
                }
                match ask_path(this, kind, Some(&target), cx).await {
                    Some(path) => {
                        target = path;
                        check = Check::IfUnchanged;
                    }
                    None => return Some(false),
                }
            }
            e @ SaveError::Verify(_) => {
                tell(
                    cx,
                    PromptLevel::Critical,
                    &format!("{name} may be damaged"),
                    &e.to_string(),
                )
                .await;
                return Some(false);
            }
            e => {
                tell(
                    cx,
                    PromptLevel::Critical,
                    &format!("{name} was not saved"),
                    &format!("{e} The file on disk is unchanged."),
                )
                .await;
                return Some(false);
            }
        }
    }
}

/// The sheets that go into the PDF: the one that shows, or all with content
/// when the user wants that. `None` when the user cancels.
async fn sheets_for_pdf(
    this: &WeakEntity<Files>,
    cx: &mut AsyncWindowContext,
) -> Option<Vec<usize>> {
    let (shown, filled) = this
        .update(cx, |this, cx| {
            if !this.sheet.update(cx, |view, cx| view.commit_edit(cx)) {
                return None;
            }
            let view = this.sheet.read(cx);
            let sheets = view.book().workbook().sheets.iter().enumerate();
            let filled = sheets.filter(|(_, s)| !s.cells.is_empty() || !s.drawings.is_empty());
            let filled: Vec<_> = filled.map(|(i, _)| i).collect();
            Some((view.sheet_index(), filled))
        })
        .ok()??;
    if filled.iter().all(|&i| i == shown) {
        return Some(vec![shown]);
    }
    let answer = ask(
        cx,
        PromptLevel::Info,
        "Which sheets go into the PDF?",
        "Every sheet starts on a page of its own.",
        &["This sheet", "All sheets", "Cancel"],
    );
    match answer.await? {
        0 => Some(vec![shown]),
        1 => Some(filled),
        _ => None,
    }
}

/// Writes the document or the slides to a PDF file. What is open keeps its
/// own file, name and unsaved state.
async fn save_pdf(this: &WeakEntity<Files>, cx: &mut AsyncWindowContext) -> Option<()> {
    let (home, kind, current, name) = this
        .update(cx, |this, cx| {
            let shell = this.shell.read(cx);
            let (home, kind) = (shell.is_home(), shell.kind());
            let current = this.path(kind).map(Path::to_path_buf);
            (home, kind, current, this.name(kind))
        })
        .ok()?;
    if home || kind == Kind::Pdf {
        return Some(());
    }
    let sheets = match kind {
        Kind::Excel => sheets_for_pdf(this, cx).await?,
        _ => Vec::new(),
    };
    let suggested = pdf_name(&name);
    let title = suggested
        .strip_suffix(".pdf")
        .unwrap_or(&suggested)
        .to_owned();
    let mut target = ask_path_as(this, "pdf", current.as_deref(), &suggested, cx).await?;
    this.update(cx, |this, cx| {
        this.busy(Some("Making the PDF\u{2026}".into()), cx)
    })
    .ok()?;
    let made = match kind {
        Kind::Presentation => {
            let pres = this
                .update(cx, |this, cx| {
                    this.slides.read(cx).editor().presentation().clone()
                })
                .ok()?;
            cx.background_executor()
                .spawn(async move { pdf_export::slides(&pres, &title) })
                .await
        }
        Kind::Excel => {
            let book = this
                .update(cx, |this, cx| this.sheet.read(cx).book().workbook().clone())
                .ok()?;
            let folder = current.as_deref().and_then(Path::parent);
            let folder = folder.map_or(String::new(), |f| {
                format!("{}{}", f.display(), std::path::MAIN_SEPARATOR)
            });
            cx.background_executor()
                .spawn(async move { pdf_export::sheets(book, &sheets, &title, (name, folder)) })
                .await
        }
        _ => {
            let doc = this
                .update(cx, |this, cx| {
                    this.document.read(cx).word().map(|e| e.doc().clone())
                })
                .ok()?;
            cx.background_executor()
                .spawn(async move {
                    let doc = doc.ok_or("There is no document.")?;
                    pdf_export::word(doc, &title)
                })
                .await
        }
    };
    this.update(cx, |this, cx| this.busy(None, cx)).ok()?;
    let bytes = match made {
        Ok(bytes) => Arc::new(bytes),
        Err(e) => {
            tell(cx, PromptLevel::Critical, "The PDF was not made", &e).await;
            return Some(());
        }
    };
    loop {
        let (path, data) = (target.clone(), bytes.clone());
        let written = cx
            .background_executor()
            .spawn(async move { disk::replace_safely(&path, &data, &mut RealIo) })
            .await;
        let Err(e) = written else {
            return Some(());
        };
        let reason = match e {
            WriteError::InUse => {
                "The file is open in another program. Close it there, or use another name.".into()
            }
            e => e.to_string(),
        };
        let answer = ask(
            cx,
            PromptLevel::Warning,
            &format!("{} was not saved", file_name(&target)),
            &reason,
            &["Save as", "Cancel"],
        )
        .await;
        if answer != Some(0) {
            return Some(());
        }
        target = ask_path_as(this, "pdf", Some(&target), &file_name(&target), cx).await?;
    }
}

/// `Report.pdf` for `Report.docx`; a name without an Office ending keeps
/// all of it.
fn pdf_name(name: &str) -> String {
    let stem = [Kind::Word, Kind::Presentation, Kind::Excel]
        .into_iter()
        .find_map(|kind| {
            let at = name.len().checked_sub(ext(kind).len() + 1)?;
            let (stem, end) = name.split_at_checked(at)?;
            let end = end.strip_prefix('.')?;
            (!stem.is_empty() && end.eq_ignore_ascii_case(ext(kind))).then_some(stem)
        });
    format!("{}.pdf", stem.unwrap_or(name))
}

/// What the template of a file with this extension ends with.
fn template_of(ends: &str) -> Option<&'static str> {
    let kind = Kind::ALL.into_iter().find(|k| ext(*k) == ends)?;
    super::form::template_ext(kind)
}

/// Asks where to save, suggesting the current file's folder and name.
/// `None` when the user cancels.
async fn ask_path(
    this: &WeakEntity<Files>,
    kind: Kind,
    current: Option<&Path>,
    cx: &mut AsyncWindowContext,
) -> Option<PathBuf> {
    let suggested = current.map_or_else(|| format!("{}.{}", untitled(kind), ext(kind)), file_name);
    ask_path_as(this, ext(kind), current, &suggested, cx).await
}

/// Asks for the name of a file ending in `ext`, suggesting `suggested` in
/// the folder of `current`, or the one in the settings. `None` when the user cancels.
async fn ask_path_as(
    this: &WeakEntity<Files>,
    ext: &str,
    current: Option<&Path>,
    suggested: &str,
    cx: &mut AsyncWindowContext,
) -> Option<PathBuf> {
    let chosen = this
        .update(cx, |this, _| this.prefs.folder.clone())
        .ok()?
        .filter(|f| f.is_dir());
    let dir = current
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .or(chosen)
        .or_else(super::documents)
        .unwrap_or_default();
    let picked = cx
        .update(|_, cx| cx.prompt_for_new_path(&dir, Some(suggested)))
        .ok()?
        .await
        .ok()?;
    let chosen = match picked {
        Ok(Some(path)) => path,
        Ok(None) => return None,
        Err(e) => {
            tell(
                cx,
                PromptLevel::Critical,
                "The Save dialog did not work",
                &ed_ui::outside::no_dialog(&e),
            )
            .await;
            return None;
        }
    };
    // A template stays one when it is called so.
    let template = super::form::template_kind(&chosen).and_then(super::form::template_ext);
    let path = match template {
        Some(end) if Some(end) == template_of(ext) => disk::with_ext(chosen.clone(), end),
        _ => disk::with_ext(chosen.clone(), ext),
    };
    // The dialog asked about the name typed, not the one with the extension
    // added.
    if path != chosen && path.exists() {
        let answer = ask(
            cx,
            PromptLevel::Warning,
            &format!("{} already exists", file_name(&path)),
            "Do you want to replace it?",
            &["Replace", "Cancel"],
        )
        .await;
        if answer != Some(0) {
            return None;
        }
    }
    Some(path)
}

/// Asks for the folder new files are saved in.
async fn pick_folder(this: &WeakEntity<Files>, cx: &mut AsyncWindowContext) {
    let asked = cx.update(|_, cx| {
        cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose".into()),
        })
    });
    let Ok(answer) = asked else { return };
    let folder = match answer.await {
        Ok(Ok(Some(paths))) => paths.into_iter().next(),
        Ok(Err(e)) => {
            let title = "The folder dialog did not work";
            return tell(
                cx,
                PromptLevel::Critical,
                title,
                &ed_ui::outside::no_dialog(&e),
            )
            .await;
        }
        _ => None,
    };
    let Some(folder) = folder else { return };
    let _ = this.update_in(cx, |this, window, cx| {
        let prefs = Preferences {
            folder: Some(folder),
            ..this.prefs.clone()
        };
        let settings = this.shell.read(cx).settings();
        settings.update(cx, |s, cx| s.set_preferences(prefs.clone(), cx));
        this.set_preferences(prefs, window, cx);
    });
}

/// Written by packaging\licences.ps1, which also makes the file with the
/// full texts.
const LICENCES: &str = include_str!("../../licences.txt");

fn about(can_update: bool) -> About {
    About {
        version: env!("CARGO_PKG_VERSION").into(),
        build: crate::updates::build_text().into(),
        can_update,
        licences: LICENCES.lines().map(Into::into).collect(),
        has_texts: licence_texts().is_some(),
    }
}

/// The full licence texts, which the installer puts beside the program.
fn licence_texts() -> Option<PathBuf> {
    const NAME: &str = "THIRD-PARTY-LICENSES.txt";
    let program = std::env::current_exe().ok()?;
    let beside = program.with_file_name(NAME);
    if beside.is_file() {
        return Some(beside);
    }
    // Where the package for Linux puts it.
    let folder = program.parent()?.join("../share/doc/nexis");
    Some(folder.join(NAME)).filter(|f| cfg!(not(windows)) && f.is_file())
}

/// Opens a recovered copy as unsaved work that still knows its file.
async fn restore(this: &WeakEntity<Files>, id: usize, cx: &mut AsyncWindowContext) -> Option<()> {
    let (left, store) = this
        .update(cx, |this, _| {
            (this.left.get(id).cloned(), this.store.clone())
        })
        .ok()?;
    let left = left?;
    let copy = store
        .lock()
        .ok()
        .and_then(|s| s.load_recovery(&left.doc).ok().flatten());
    let Some(copy) = copy else {
        tell(
            cx,
            PromptLevel::Warning,
            "This recovered work is not there any more",
            "Another Nexis window may have restored or discarded it.",
        )
        .await;
        this.update(cx, |this, cx| {
            this.left.retain(|l| l.doc != left.doc);
            this.refresh_lists(cx);
        })
        .ok()?;
        return Some(());
    };
    this.update(cx, |this, cx| {
        this.busy(Some("Restoring\u{2026}".into()), cx)
    })
    .ok()?;
    let bytes = copy.bytes;
    let kind = left.kind;
    let read = cx
        .background_executor()
        .spawn(async move {
            match kind {
                Kind::Word => word_file::read_docx(&bytes).map(|r| Read::Word(Box::new(r))),
                Kind::Excel => sheet_file::read_xlsx(&bytes).map(|r| Read::Sheet(Box::new(r))),
                Kind::Presentation => {
                    slides_file::read_pptx(&bytes).map(|r| Read::Slides(Box::new(r)))
                }
                Kind::Pdf => Err("PDF files have no recovery copies.".into()),
            }
        })
        .await;
    this.update(cx, |this, cx| this.busy(None, cx)).ok()?;
    let read = match read {
        Ok(read) => read,
        Err(why) => {
            tell(
                cx,
                PromptLevel::Critical,
                "The recovered work could not be read",
                &why,
            )
            .await;
            return Some(());
        }
    };
    if !confirm(this, cx, replacing(kind)).await? {
        return Some(());
    }
    let stamp = copy.file_modified_at.map(|m| Stamp {
        modified_ms: Some(m),
        len: None,
    });
    this.update_in(cx, |this, window, cx| {
        match read {
            Read::Sheet(read) => {
                let (mut book, mut link) = *read;
                if let Some(path) = &left.path {
                    link = link.opened(path.clone(), stamp);
                }
                book.mark_unsaved();
                this.install(book, link, cx);
            }
            Read::Word(read) => {
                let (doc, mut link) = *read;
                if let Some(path) = &left.path {
                    link = link.opened(path.clone(), stamp);
                }
                this.install_word(doc, link, true, cx);
            }
            Read::Slides(read) => {
                let (pres, mut link) = *read;
                if let Some(path) = &left.path {
                    link = link.opened(path.clone(), stamp);
                }
                this.install_slides(pres, link, true, cx);
            }
            Read::Pdf(_) | Read::Locked => {}
        }
        // Our own copy first, then the old one goes: a crash in between
        // leaves two copies, never none.
        this.write_copy(kind, cx);
        this.autosaver.send(Job::Delete(left.doc.clone()));
        this.left.retain(|l| l.doc != left.doc);
        this.refresh_lists(cx);
        this.shell
            .update(cx, |s, cx| s.show_editor(kind, window, cx));
        this.update_title(window, cx);
    })
    .ok()
}

async fn discard(this: &WeakEntity<Files>, id: usize, cx: &mut AsyncWindowContext) -> Option<()> {
    let left = this
        .update(cx, |this, _| this.left.get(id).cloned())
        .ok()??;
    let unsaved = format!("this {}", unsaved_name(left.kind).to_lowercase());
    let name = left
        .path
        .as_deref()
        .map_or_else(|| unsaved.clone(), file_name);
    let answer = ask(
        cx,
        PromptLevel::Warning,
        &format!("Discard the unsaved work in {name}?"),
        "The recovered changes are deleted. This cannot be undone.",
        &["Discard", "Cancel"],
    )
    .await;
    if answer != Some(0) {
        return Some(());
    }
    this.update(cx, |this, cx| {
        this.autosaver.send(Job::Delete(left.doc.clone()));
        this.left.retain(|l| l.doc != left.doc);
        this.refresh_lists(cx);
    })
    .ok()
}

#[cfg(test)]
mod tests {
    use super::pdf_name;

    #[test]
    fn a_pdf_is_named_after_its_document() {
        assert_eq!(pdf_name("Report.docx"), "Report.pdf");
        assert_eq!(pdf_name("नेपाली v1.2.PPTX"), "नेपाली v1.2.pdf");
        assert_eq!(pdf_name("Document1"), "Document1.pdf");
        assert_eq!(pdf_name("v1.2"), "v1.2.pdf");
        assert_eq!(pdf_name("नमस्ते"), "नमस्ते.pdf");
    }
}
