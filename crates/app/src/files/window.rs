//! Carries out file commands in the window: file dialogs, the questions
//! before work is thrown away, the busy cover, the title, autosave and
//! closing. The rules live in the window-free modules next to this one.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ed_grid::{Book, SheetEvent, SheetView};
use ed_store::{DocId, Store};
use ed_ui::home::RecoveryRow;
use ed_ui::{FileCommand, Kind, Shell, ShellEvent};
use gpui::{
    AsyncWindowContext, ClipboardItem, Context, Entity, PathPromptOptions, PromptLevel,
    Subscription, Task, WeakEntity, Window,
};

use super::Setup;
use super::disk::{self, FileKind, ReadError, RealIo, Stamp, WriteError};
use super::guard::{self, Leave, Question, Then, Work};
use super::recent;
use super::recovery::{self, Autosaver, Job, Left, Session, Timer};
use super::sheet_file::{self, Check, SaveError, SheetFile};
use crate::ai::panel::Assistant;
use crate::ai::saved::{ago, now_ms};
use crate::view::DocumentView;

/// The name of a workbook that was never saved.
const UNTITLED: &str = "Book1";
/// How often autosave looks whether a copy is due.
const TICK: Duration = Duration::from_secs(1);

pub struct Files {
    shell: Entity<Shell>,
    sheet: Entity<SheetView>,
    document: Entity<DocumentView>,
    assistant: Entity<Assistant>,
    link: SheetFile,
    store: Arc<Mutex<Store>>,
    session: Session,
    autosaver: Autosaver,
    timer: Timer,
    /// This window's recovery copy in the store, if one was written.
    copy: Option<DocId>,
    /// Copies left by sessions that crashed, offered on the start page.
    left: Vec<Left>,
    /// A command is running; others are ignored until it ends.
    working: bool,
    /// The user agreed to close; the window may go.
    closing: bool,
    _tick: Task<()>,
    _subscriptions: Vec<Subscription>,
}

impl Files {
    pub fn new(
        shell: Entity<Shell>,
        sheet: Entity<SheetView>,
        document: Entity<DocumentView>,
        assistant: Entity<Assistant>,
        setup: Setup,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let session = Session::start(setup.sessions.as_deref(), now_ms());
        let left = match setup.store.lock() {
            Ok(store) => recovery::left_behind(&store, &session),
            Err(_) => Vec::new(),
        };
        let subscriptions =
            vec![
                cx.subscribe_in(&shell, window, |this, _, event: &ShellEvent, window, cx| {
                    match event {
                        ShellEvent::KindChanged(_) => this.update_title(window, cx),
                        ShellEvent::File(command) => this.command(command.clone(), window, cx),
                    }
                }),
                cx.subscribe_in(&sheet, window, |this, _, event: &SheetEvent, window, cx| {
                    if *event == SheetEvent::Changed {
                        if this.sheet.read(cx).book().is_modified() {
                            this.timer.changed(now_ms());
                        }
                        this.update_title(window, cx);
                    }
                }),
            ];
        let tick = cx.spawn(async move |this: WeakEntity<Files>, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                if this.update(cx, |this, cx| this.tick(cx)).is_err() {
                    break;
                }
            }
        });
        if let Some(problem) = setup.problem {
            shell.update(cx, |s, cx| s.set_notice(Some(problem.into()), cx));
        }
        let link = SheetFile::new(sheet.read(cx).book());
        let mut this = Files {
            shell,
            sheet,
            document,
            assistant,
            link,
            autosaver: Autosaver::start(setup.store.clone()),
            store: setup.store,
            session,
            timer: Timer::default(),
            copy: None,
            left,
            working: false,
            closing: false,
            _tick: tick,
            _subscriptions: subscriptions,
        };
        this.refresh_lists(cx);
        this.update_title(window, cx);
        this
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
        if self.working {
            return;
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
        self.drop_copy();
        self.autosaver.flush();
        self.session.end();
    }

    fn work(&self, cx: &Context<Self>) -> Work {
        let sheet = self.sheet.read(cx);
        Work {
            sheet_modified: sheet.book().is_modified() || sheet.is_editing(),
            word_text: !self.document.read(cx).text().trim().is_empty(),
        }
    }

    fn update_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let modified = self.sheet.read(cx).book().is_modified();
        let name = self.link.name(UNTITLED);
        self.shell
            .update(cx, |s, cx| s.set_sheet_title(name.into(), modified, cx));
        let title = self.shell.read(cx).title();
        window.set_window_title(&if title.is_empty() {
            "Nexis".to_owned()
        } else {
            format!("{title} - Nexis")
        });
    }

    /// Writes a recovery copy when one is due, and drops it once the
    /// changes are saved or undone.
    fn tick(&mut self, cx: &mut Context<Self>) {
        while let Ok(problem) = self.autosaver.problems.try_recv() {
            self.shell
                .update(cx, |s, cx| s.set_notice(Some(problem.into()), cx));
        }
        let now = now_ms();
        let modified = self.sheet.read(cx).book().is_modified();
        if modified && self.timer.due(now) {
            self.timer.reset();
            self.write_copy(cx);
        } else if !modified && self.copy.is_some() {
            self.drop_copy();
        }
    }

    fn write_copy(&mut self, cx: &mut Context<Self>) {
        let book = self.sheet.read(cx).book();
        match self.link.snapshot(book) {
            Ok(snapshot) => {
                let doc = self.session.doc_id(self.link.path());
                if let Some(old) = self.copy.take().filter(|old| *old != doc) {
                    self.autosaver.send(Job::Delete(old));
                }
                self.autosaver.send(Job::Save {
                    doc: doc.clone(),
                    snapshot,
                    file_modified_at: self.link.stamp().and_then(|s| s.modified_ms),
                    at: now_ms(),
                });
                self.copy = Some(doc);
            }
            Err(e) => self.shell.update(cx, |s, cx| {
                s.set_notice(
                    Some(format!("No recovery copy could be made: {e}").into()),
                    cx,
                )
            }),
        }
    }

    fn drop_copy(&mut self) {
        if let Some(doc) = self.copy.take() {
            self.autosaver.send(Job::Delete(doc));
        }
        self.timer.reset();
    }

    /// Puts another workbook in the spreadsheet.
    fn install(&mut self, book: Book, link: SheetFile, cx: &mut Context<Self>) {
        self.drop_copy();
        self.link = link;
        self.sheet.update(cx, |view, cx| view.set_book(book, cx));
        let path = self.path_text();
        self.assistant
            .update(cx, |a, cx| a.sheet_replaced(path, cx));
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
                let name = left.path.as_deref().and_then(Path::file_name).map_or_else(
                    || "Unsaved workbook".to_owned(),
                    |n| n.to_string_lossy().into_owned(),
                );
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

    /// Saves the workbook to `target`. Runs on the window's thread: the
    /// book cannot change while it is written.
    fn save_to(
        &mut self,
        target: &Path,
        check: Check,
        cx: &mut Context<Self>,
    ) -> Result<(), SaveError> {
        let before = self.link.path().map(Path::to_path_buf);
        let link = &mut self.link;
        self.sheet.update(cx, |view, cx| {
            view.update_book(cx, |book| link.save(book, target, check, &mut RealIo))
        })?;
        self.drop_copy();
        self.touch_recent(target);
        if before.as_deref() != Some(target) {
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
        FileCommand::OpenPath(path) => open_path(this, path, cx).await,
        FileCommand::Save => save_command(this, false, cx).await,
        FileCommand::SaveAs => save_command(this, true, cx).await,
        FileCommand::Home => home(this, cx).await,
        FileCommand::Restore(id) => restore(this, id, cx).await,
        FileCommand::DiscardRecovery(id) => discard(this, id, cx).await,
        FileCommand::RemoveRecent(_) => Some(()),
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
    let (work, name) = this
        .update(cx, |this, cx| (this.work(cx), this.link.name(UNTITLED)))
        .ok()?;
    for question in guard::questions(leave, work) {
        let answer = match question {
            Question::SaveSheet => {
                ask(
                    cx,
                    PromptLevel::Warning,
                    &format!("Save changes to {name}?"),
                    "If you don't save, your changes are lost.",
                    &guard::SAVE_ANSWERS,
                )
                .await
            }
            Question::WordText => {
                ask(
                    cx,
                    PromptLevel::Warning,
                    "The text on the Word page will be lost",
                    "Word documents cannot be saved yet. Copy the text to paste it into another program before you go on.",
                    &guard::WORD_ANSWERS,
                )
                .await
            }
        };
        match guard::answer(question, answer) {
            Then::Save => {
                if !save(this, false, cx).await? {
                    return Some(false);
                }
            }
            Then::Discard => this.update(cx, |this, _| this.drop_copy()).ok()?,
            Then::CopyWordText => {
                let text = this
                    .update(cx, |this, cx| this.document.read(cx).text())
                    .ok()?;
                cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string(text)))
                    .ok()?;
            }
            Then::GoOn => {}
            Then::Cancel => return Some(false),
        }
    }
    Some(true)
}

async fn new(this: &WeakEntity<Files>, kind: Kind, cx: &mut AsyncWindowContext) -> Option<()> {
    let leave = match kind {
        Kind::Excel => Leave::ReplaceSheet,
        Kind::Word => Leave::ReplaceWord,
    };
    if !confirm(this, cx, leave).await? {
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
                this.document.update(cx, |d, cx| d.clear(cx));
                this.assistant.update(cx, |a, cx| a.word_replaced(cx));
            }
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
        this.document.update(cx, |d, cx| d.clear(cx));
        this.assistant.update(cx, |a, cx| a.word_replaced(cx));
        this.refresh_lists(cx);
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
                &e.to_string(),
            )
            .await;
            return Some(());
        }
    };
    open_path(this, path, cx).await
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(|| path.to_string_lossy(), |n| n.to_string_lossy())
        .into_owned()
}

/// Reads a workbook off the window's thread, then puts it in the
/// spreadsheet once unsaved work there is dealt with. A file that cannot be
/// read changes nothing.
async fn open_path(
    this: &WeakEntity<Files>,
    path: PathBuf,
    cx: &mut AsyncWindowContext,
) -> Option<()> {
    let name = file_name(&path);
    match disk::kind_of(&path) {
        FileKind::Xlsx => {}
        FileKind::NotYet(what) => {
            tell(
                cx,
                PromptLevel::Info,
                &format!("{what} cannot be opened yet"),
                &format!("{name} was not opened. Nexis opens Excel workbooks (.xlsx) for now."),
            )
            .await;
            return Some(());
        }
        FileKind::Unknown => {
            tell(
                cx,
                PromptLevel::Info,
                &format!("Nexis cannot open {name}"),
                "Nexis opens Excel workbooks (.xlsx) for now.",
            )
            .await;
            return Some(());
        }
    }
    let already = this
        .update(cx, |this, _| {
            this.link.path().is_some_and(|p| {
                p.to_string_lossy().to_lowercase() == path.to_string_lossy().to_lowercase()
            })
        })
        .ok()?;
    if already {
        // It is open: show it as it is, with any unsaved changes.
        return this
            .update_in(cx, |this, window, cx| {
                this.shell
                    .update(cx, |s, cx| s.show_editor(Kind::Excel, window, cx))
            })
            .ok();
    }
    this.update(cx, |this, cx| {
        this.busy(Some(format!("Opening {name}\u{2026}")), cx)
    })
    .ok()?;
    let reading = path.clone();
    let read = cx
        .background_executor()
        .spawn(async move {
            // The stamp is taken first: a change while reading makes the
            // next save ask, never the reverse.
            let stamp = disk::stamp(&reading).ok().flatten();
            let bytes =
                disk::read(&reading).map_err(|e| (e == ReadError::NotFound, e.to_string()))?;
            let (book, link) = sheet_file::read_xlsx(&bytes).map_err(|e| (false, e))?;
            Ok::<_, (bool, String)>((book, link.opened(reading, stamp)))
        })
        .await;
    this.update(cx, |this, cx| this.busy(None, cx)).ok()?;
    let (book, link) = match read {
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
    if !confirm(this, cx, Leave::ReplaceSheet).await? {
        return Some(());
    }
    this.update_in(cx, |this, window, cx| {
        this.install(book, link, cx);
        this.touch_recent(&path);
        this.refresh_lists(cx);
        this.shell
            .update(cx, |s, cx| s.show_editor(Kind::Excel, window, cx));
        this.update_title(window, cx);
    })
    .ok()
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
    if kind == Kind::Word {
        tell(
            cx,
            PromptLevel::Info,
            "Word documents cannot be saved yet",
            "Saving .docx files is being built. To save the workbook, switch to Excel.",
        )
        .await;
        return Some(());
    }
    save(this, save_as, cx).await.map(|_| ())
}

/// Saves the workbook, asking for a name when it has none or `save_as`
/// says so. True when it was saved.
async fn save(
    this: &WeakEntity<Files>,
    save_as: bool,
    cx: &mut AsyncWindowContext,
) -> Option<bool> {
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
    let current = this
        .update(cx, |this, _| this.link.path().map(Path::to_path_buf))
        .ok()?;
    let mut target = match (&current, save_as) {
        (Some(path), false) => path.clone(),
        _ => match ask_path(current.as_deref(), cx).await {
            Some(path) => path,
            None => return Some(false),
        },
    };
    let mut check = Check::IfUnchanged;
    loop {
        let name = file_name(&target);
        let saved = this
            .update(cx, |this, cx| this.save_to(&target, check, cx))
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
                    Some(1) => match ask_path(Some(&target), cx).await {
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
                match ask_path(Some(&target), cx).await {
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

/// Asks where to save, suggesting the current file's folder and name.
/// `None` when the user cancels.
async fn ask_path(current: Option<&Path>, cx: &mut AsyncWindowContext) -> Option<PathBuf> {
    let dir = current
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .or_else(|| std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join("Documents")))
        .unwrap_or_default();
    let suggested = current.map_or_else(|| format!("{UNTITLED}.xlsx"), file_name);
    let picked = cx
        .update(|_, cx| cx.prompt_for_new_path(&dir, Some(&suggested)))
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
                &e.to_string(),
            )
            .await;
            return None;
        }
    };
    let path = disk::with_xlsx(chosen.clone());
    // The dialog asked about the name typed, not the one with .xlsx added.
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
    let read = cx
        .background_executor()
        .spawn(async move { sheet_file::read_xlsx(&bytes) })
        .await;
    this.update(cx, |this, cx| this.busy(None, cx)).ok()?;
    let (mut book, mut link) = match read {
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
    if !confirm(this, cx, Leave::ReplaceSheet).await? {
        return Some(());
    }
    if let Some(path) = &left.path {
        let stamp = copy.file_modified_at.map(|m| Stamp {
            modified_ms: Some(m),
            len: None,
        });
        link = link.opened(path.clone(), stamp);
    }
    book.mark_unsaved();
    this.update_in(cx, |this, window, cx| {
        this.install(book, link, cx);
        // Our own copy first, then the old one goes: a crash in between
        // leaves two copies, never none.
        this.write_copy(cx);
        this.autosaver.send(Job::Delete(left.doc.clone()));
        this.left.retain(|l| l.doc != left.doc);
        this.refresh_lists(cx);
        this.shell
            .update(cx, |s, cx| s.show_editor(Kind::Excel, window, cx));
        this.update_title(window, cx);
    })
    .ok()
}

async fn discard(this: &WeakEntity<Files>, id: usize, cx: &mut AsyncWindowContext) -> Option<()> {
    let left = this
        .update(cx, |this, _| this.left.get(id).cloned())
        .ok()??;
    let name = left
        .path
        .as_deref()
        .map_or_else(|| "this unsaved workbook".to_owned(), file_name);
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
