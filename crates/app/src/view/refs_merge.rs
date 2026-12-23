//! What the Mailings tab does: the list of people, whom the page shows, and
//! the finished letters.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use ed_model::doc::{
    GREETINGS, MailMerge, MergeKind, MergeSource, Recipients, RuleKind, merge_field_code,
};
use ed_ui::actions::{MAIL_KINDS, MailColumns, MailCommand, MailState};
use ed_ui::dialog::{Dialog, Row};
use ed_ui::pane;
use gpui::{Context, PathPromptOptions, SharedString, WeakEntity, Window};

use super::DocumentView;
use super::refs_merge_list::{self as list, List, NoList};
use super::refs_merge_pane::{self as people_pane, PeoplePane};

/// In the order of [`MAIL_KINDS`].
const KINDS: [MergeKind; MAIL_KINDS.len()] = [
    MergeKind::Letters,
    MergeKind::Email,
    MergeKind::Envelopes,
    MergeKind::Labels,
    MergeKind::Directory,
];

type Chosen = (Arc<MailMerge>, Arc<Recipients>, Rc<Vec<usize>>);

/// The list of people that the document goes with.
pub(super) struct Mail {
    /// Read from here; the document can name another one since.
    read: Option<(MergeSource, PathBuf, Arc<Recipients>)>,
    /// It was typed here.
    typed: bool,
    columns: MailColumns,
    chosen: RefCell<Option<Chosen>>,
    loading: bool,
    /// The folder of the document.
    folder: Option<PathBuf>,
    pub(super) pane: WeakEntity<PeoplePane>,
    /// What was looked for last.
    pub(super) looked_for: String,
    /// Who sends the envelopes.
    pub(super) sender: String,
}

impl Default for Mail {
    fn default() -> Self {
        Mail {
            read: None,
            typed: false,
            columns: MailColumns::default(),
            chosen: RefCell::default(),
            loading: false,
            folder: None,
            pane: WeakEntity::new_invalid(),
            looked_for: String::new(),
            sender: String::new(),
        }
    }
}

impl Mail {
    /// Another document was opened. Who sends letters stays the same.
    pub(super) fn forget(&mut self) {
        *self = Mail {
            pane: self.pane.clone(),
            sender: std::mem::take(&mut self.sender),
            ..Mail::default()
        };
    }
}

/// What is done once the people are there.
type Then = Box<dyn FnOnce(&mut DocumentView, &mut Window, &mut Context<DocumentView>)>;

/// A dialog that only says something.
pub(super) fn say(
    title: &'static str,
    text: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut gpui::App,
) {
    Dialog::new(title)
        .rows([Row::note(text)])
        .only_close()
        .open(window, cx);
}

impl DocumentView {
    /// The people of the list the document names, if they were read.
    pub(super) fn people(&self) -> Option<&Arc<Recipients>> {
        let m = self.word()?.mail_merge()?;
        let (source, _, data) = self.mail.read.as_ref()?;
        (m.source.as_ref() == Some(source)).then_some(data)
    }

    pub(super) fn people_file(&self) -> Option<&Path> {
        self.people()?;
        self.mail.read.as_ref().map(|r| r.1.as_path())
    }

    pub(super) fn people_typed(&self) -> bool {
        self.mail.typed && self.people().is_some()
    }

    /// The rows of those who get something. Worked out again only when the
    /// list or the choice is another one.
    pub(super) fn chosen_people(&self) -> Rc<Vec<usize>> {
        let m = self.word().and_then(|e| e.mail_merge());
        let Some((m, data)) = m.zip(self.people()) else {
            return Rc::default();
        };
        let mut kept = self.mail.chosen.borrow_mut();
        if let Some((for_m, for_data, rows)) = &*kept
            && Arc::ptr_eq(for_m, m)
            && Arc::ptr_eq(for_data, data)
        {
            return rows.clone();
        }
        let rows = Rc::new(m.chosen(data));
        *kept = Some((m.clone(), data.clone(), rows.clone()));
        rows
    }

    pub(super) fn mail_state(&self) -> MailState {
        let Some(e) = self.word() else {
            return MailState::default();
        };
        let shade = e.shades_merge();
        let pane = self.mail.pane.upgrade().is_some();
        let Some(m) = e.mail_merge() else {
            return MailState {
                shade,
                pane,
                ..MailState::default()
            };
        };
        let count = self.chosen_people().len();
        MailState {
            kind: KINDS.iter().position(|k| *k == m.kind),
            list: m.source.is_some(),
            at: (m.at + 1).min(count),
            count,
            preview: m.preview,
            shade,
            pane,
            labels: m.kind == MergeKind::Labels && e.has_labels(),
        }
    }

    /// The names for Insert Merge Field.
    pub fn mail_columns(&self) -> MailColumns {
        match self.people() {
            Some(_) => self.mail.columns.clone(),
            None => MailColumns::default(),
        }
    }

    /// Where the document is saved: its list may be beside it.
    pub fn set_folder(&mut self, folder: Option<&Path>) {
        if self.mail.folder.as_deref() != folder {
            self.mail.folder = folder.map(Path::to_path_buf);
        }
    }

    pub(super) fn mail_folder(&self) -> Option<PathBuf> {
        self.mail.folder.clone()
    }

    /// Changes the settings as one step; the page follows.
    pub(super) fn set_mail(
        &mut self,
        label: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut MailMerge),
    ) -> bool {
        let data = self.people().cloned().unwrap_or_default();
        let old = self.word().and_then(|e| e.mail_merge());
        let mut m = old.map_or_else(MailMerge::default, |m| (**m).clone());
        change(&mut m);
        let last = match m.at {
            0 => 0,
            _ => m.chosen(&data).len().saturating_sub(1),
        };
        m.at = m.at.min(last);
        let mut done = false;
        self.word_edit(window, cx, |e| done = e.set_merge(label, Some(m), &data));
        if !done {
            say(
                "Mailings",
                "This document is protected: it cannot be changed. Stop the protection \
                 on the Review tab first.",
                window,
                cx,
            );
        }
        done
    }

    pub(super) fn mail_command(
        &mut self,
        command: MailCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use MailCommand as M;
        match command {
            M::Envelope => return self.ask_envelope(false, window, cx),
            M::Labels => return self.ask_labels(false, window, cx),
            M::Kind(kind) => return self.start_mail(kind, window, cx),
            M::OpenList => return self.choose_list(window, cx),
            M::TypeList => return self.type_list(window, cx),
            M::Show => return self.show_mail(window, cx),
            M::Reload => return self.reload_people(window, cx),
            M::Shade => {
                if let Some(e) = self.word_mut() {
                    e.shade_merge(!e.shades_merge());
                }
                return cx.notify();
            }
            M::People if self.mail.pane.upgrade().is_some() => {
                pane::hide(people_pane::ID, window, cx);
                return cx.notify();
            }
            M::Check if self.word().is_some_and(|e| e.mail_merge().is_none()) => {
                return say(
                    "Check for Errors",
                    "This is no mail merge yet. Press Select Recipients and choose the \
                     people who get this text.",
                    window,
                    cx,
                );
            }
            _ => {}
        }
        self.with_people(
            Box::new(move |v, window, cx| v.mail_with_people(command, window, cx)),
            window,
            cx,
        );
    }

    fn mail_with_people(
        &mut self,
        command: MailCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use MailCommand as M;
        let count = self.chosen_people().len();
        let at = self.word().and_then(|e| e.mail_merge()).map_or(0, |m| m.at);
        let last = count.saturating_sub(1);
        match command {
            M::People => people_pane::show(self, window, cx),
            M::Address => self.ask_address(window, cx),
            M::Greeting => self.ask_greeting(window, cx),
            M::Field(i) => {
                let name = self.people().and_then(|d| d.columns().get(i).cloned());
                if let Some(name) = name {
                    self.put_merge_field("Merge field", &merge_field_code(&name), window, cx);
                }
            }
            M::If => self.ask_rule(RuleKind::If, window, cx),
            M::NextIf => self.ask_rule(RuleKind::NextIf, window, cx),
            M::SkipIf => self.ask_rule(RuleKind::SkipIf, window, cx),
            M::NextPerson => self.put_merge_field("Next record", "NEXT", window, cx),
            M::Number => self.put_merge_field("Record number", "MERGEREC", window, cx),
            M::Match => self.ask_match(window, cx),
            M::UpdateLabels => {
                let data = self.people().cloned().unwrap_or_default();
                let mut done = false;
                self.word_edit(window, cx, |e| done = e.update_labels(&data));
                if !done {
                    say(
                        "Update Labels",
                        "There is no sheet of labels at the start of this document. \
                         Make one with Start Mail Merge, Labels.",
                        window,
                        cx,
                    );
                }
            }
            M::Preview => {
                self.set_mail("Preview results", window, cx, |m| m.preview = !m.preview);
            }
            M::First => self.show_person(0, window, cx),
            M::Previous => self.show_person(at.saturating_sub(1), window, cx),
            M::Next => self.show_person((at + 1).min(last), window, cx),
            M::Last => self.show_person(last, window, cx),
            M::Find => self.ask_person(window, cx),
            M::Check => self.show_merge_problems(window, cx),
            M::Finish => self.ask_finish(false, window, cx),
            M::Print => self.ask_finish(true, window, cx),
            // Done before.
            _ => {}
        }
    }

    /// Shows the text for a person, by the place among those chosen.
    pub(super) fn show_person(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.set_mail("Preview results", window, cx, |m| {
            m.at = at;
            m.preview = true;
        });
        if let Some(pane) = self.mail.pane.upgrade() {
            // The list looks at this view, which is being changed here.
            window.defer(cx, move |_, cx| pane.update(cx, |p, cx| p.follow(cx)));
        }
    }

    pub(super) fn put_merge_field(
        &mut self,
        label: &str,
        code: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let data = self.people().cloned().unwrap_or_default();
        let mut done = false;
        self.word_edit(window, cx, |e| {
            done = e.insert_merge_field(label, code, &data);
        });
        if !done {
            say(
                "Insert Merge Field",
                "Nothing can be written where the caret is.",
                window,
                cx,
            );
        }
    }

    // ---- The list ----

    /// Does something with the people. They are read first if they were not
    /// yet; without a list it says where to get one.
    fn with_people(&mut self, then: Then, window: &mut Window, cx: &mut Context<Self>) {
        if self.people().is_some() {
            return then(self, window, cx);
        }
        let source = self.word().and_then(|e| e.mail_merge()?.source.clone());
        let Some(source) = source else {
            let view = cx.entity();
            let typed = view.clone();
            Dialog::new("Select Recipients")
                .rows([Row::note(
                    "Who gets this text? Choose an Excel or CSV file with the names and \
                     addresses, or type them here.",
                )])
                .button("Type a New List...", move |form, window, cx| {
                    form.close(window, cx);
                    let view = typed.clone();
                    window.defer(cx, move |window, cx| {
                        view.update(cx, |v, cx| v.type_list(window, cx));
                    });
                })
                .confirm("Choose a File...")
                .on_ok(move |_, window, cx| {
                    let view = view.clone();
                    window.defer(cx, move |window, cx| {
                        view.update(cx, |v, cx| v.choose_list(window, cx));
                    });
                    Ok(())
                })
                .open(window, cx);
            return;
        };
        if !list::is_far(&source.path) {
            return self.load_people(source, Some(then), window, cx);
        }
        let view = cx.entity();
        let then = RefCell::new(Some(then));
        Dialog::new("Select Recipients")
            .rows([Row::note(format!(
                "The list of people of this document is on another computer:\n{}\n\
                 Read it only if you know where this document is from.",
                source.path
            ))])
            .confirm("Read the List")
            .on_ok(move |_, window, cx| {
                let (view, source, then) = (view.clone(), source.clone(), then.take());
                window.defer(cx, move |window, cx| {
                    view.update(cx, |v, cx| v.load_people(source, then, window, cx));
                });
                Ok(())
            })
            .open(window, cx);
    }

    /// The tab was opened: the people are read if that asks nobody.
    fn show_mail(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let source = self.word().and_then(|e| e.mail_merge()?.source.clone());
        let source = source.filter(|s| self.people().is_none() && !list::is_far(&s.path));
        if let Some(source) = source {
            self.load_people(source, None, window, cx);
        }
    }

    pub(super) fn reload_people(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.mail.read = None;
        self.with_people(Box::new(|_, _, _| {}), window, cx);
    }

    /// Reads the list the document names, away from the window's thread.
    fn load_people(
        &mut self,
        source: MergeSource,
        then: Option<Then>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if std::mem::replace(&mut self.mail.loading, true) {
            return;
        }
        let folder = self.mail.folder.clone();
        let from = source.clone();
        let read = cx.background_executor().spawn(async move {
            let Some(path) = list::find(&from.path, folder.as_deref()) else {
                return Err(NoList::Failed("The file is not there.".into()));
            };
            list::read(&path, &from.table).map(|l| (path, l))
        });
        cx.spawn_in(window, async move |this, cx| {
            let read = read.await;
            let _ = this.update_in(cx, |v, window, cx| {
                v.mail.loading = false;
                match read {
                    Ok((path, list)) => {
                        v.keep_people(source, path, list);
                        let data = v.people().cloned().unwrap_or_default();
                        if v.word()
                            .is_some_and(|e| e.mail_merge().is_some_and(|m| m.preview))
                        {
                            v.word_edit(window, cx, |e| {
                                e.refresh_merge(&data);
                            });
                        }
                        cx.notify();
                        if let Some(then) = then {
                            then(v, window, cx);
                        }
                    }
                    Err(why) => v.people_missing(&source, why, then.is_some(), window, cx),
                }
            });
        })
        .detach();
    }

    fn keep_people(&mut self, source: MergeSource, path: PathBuf, list: List) {
        let names = list.data.columns().iter().map(|c| c.clone().into());
        self.mail.columns = MailColumns(Rc::new(names.collect()));
        self.mail.typed = list.typed;
        self.mail.read = Some((source, path, Arc::new(list.data)));
    }

    /// The list of the document could not be read. Nobody is asked anything
    /// when only the tab was opened.
    fn people_missing(
        &mut self,
        source: &MergeSource,
        why: NoList,
        asked: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.notify();
        if !asked {
            return;
        }
        let why = match why {
            NoList::Failed(why) => why,
            NoList::Which(_) => "The document does not say which sheet has the people.".into(),
        };
        let view = cx.entity();
        Dialog::new("Select Recipients")
            .rows([
                Row::note(format!(
                    "The list of people of this document cannot be read:\n{}",
                    source.path
                )),
                Row::note(why),
                Row::note("Choose the file where it is now, or another list."),
            ])
            .confirm("Choose a File...")
            .on_ok(move |_, window, cx| {
                let view = view.clone();
                window.defer(cx, move |window, cx| {
                    view.update(cx, |v, cx| v.choose_list(window, cx));
                });
                Ok(())
            })
            .open(window, cx);
    }

    /// Asks for the file with the people.
    pub(super) fn choose_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = ed_ui::outside::pick(
            PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some("Use as List".into()),
            },
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let Some(paths) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |v, window, cx| {
                v.use_list(path, String::new(), window, cx);
            });
        })
        .detach();
    }

    /// Reads a file that the user chose, and makes it the list of this
    /// document.
    pub(super) fn use_list(
        &mut self,
        path: PathBuf,
        table: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let from = path.clone();
        let read = cx
            .background_executor()
            .spawn(async move { list::read(&from, &table) });
        cx.spawn_in(window, async move |this, cx| {
            let read = read.await;
            let _ = this.update_in(cx, |v, window, cx| match read {
                Ok(list) => v.take_list(path, list, window, cx),
                Err(NoList::Failed(why)) => say("Select Recipients", why, window, cx),
                Err(NoList::Which(sheets)) => v.ask_sheet(path, sheets, window, cx),
            });
        })
        .detach();
    }

    /// Also used after a typed list was changed: then the choice of people
    /// stays.
    pub(super) fn take_list(
        &mut self,
        path: PathBuf,
        list: List,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let source = MergeSource {
            path: path.to_string_lossy().into_owned(),
            table: list.table.clone(),
        };
        let old = self.word().and_then(|e| e.mail_merge()?.source.clone());
        let same = old.as_ref() == Some(&source);
        // The old list stays there for Undo as long as this one is not used.
        let before = self.mail.read.take();
        self.keep_people(source.clone(), path, list);
        let data = self.mail.read.as_ref().map(|r| r.2.clone());
        let data = data.unwrap_or_default();
        let m = self.word().and_then(|e| e.mail_merge());
        let mut m = m.map_or_else(MailMerge::default, |m| (**m).clone());
        if same {
            m.at = m.at.min(m.chosen(&data).len().saturating_sub(1));
        } else {
            m = MailMerge {
                kind: m.kind,
                source: Some(source),
                preview: m.preview,
                ..MailMerge::default()
            };
        }
        m.columns = data.columns().to_vec();
        let mut done = false;
        self.word_edit(window, cx, |e| {
            done = e.set_merge("Select recipients", Some(m), &data) && e.refresh_merge(&data);
        });
        if !done {
            self.mail.read = before;
            return say(
                "Select Recipients",
                "This document is protected: it cannot be changed. Stop the protection \
                 on the Review tab first.",
                window,
                cx,
            );
        }
        if data.is_empty() && !self.mail.typed {
            return say(
                "Select Recipients",
                "The list has names of columns, but nobody in it.",
                window,
                cx,
            );
        }
        // Fields for another list would stay empty: say so now.
        let wrong = self.word().is_some_and(|e| {
            let all = e.merge_problems(&data);
            all.iter()
                .any(|p| matches!(p, ed_model::doc_ops::MergeProblem::NoColumn { .. }))
        });
        if wrong && !same {
            return self.show_merge_problems(window, cx);
        }
        if self.mail.pane.upgrade().is_none() {
            people_pane::show(self, window, cx);
        }
    }

    // ---- What is made ----

    fn start_mail(&mut self, kind: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(kind) = kind else {
            if self.word().is_some_and(|e| e.mail_merge().is_some()) {
                let data = self.people().cloned().unwrap_or_default();
                self.word_edit(window, cx, |e| {
                    e.set_merge("Normal document", None, &data);
                });
                pane::hide(people_pane::ID, window, cx);
            }
            return;
        };
        let Some(kind) = KINDS.get(kind).copied() else {
            return;
        };
        match kind {
            MergeKind::Envelopes => self.ask_envelope(true, window, cx),
            MergeKind::Labels => self.ask_labels(true, window, cx),
            _ => {
                self.set_mail("Start mail merge", window, cx, |m| m.kind = kind);
            }
        }
    }

    /// The greeting without a name that a new letter begins with.
    pub(super) fn usual_greeting(&self) -> usize {
        let Some(data) = self.people() else { return 0 };
        let none = MailMerge::default();
        let has = |part| none.part_column(data, part).is_some();
        // With a title "Dear Mr. Rai", else "Dear Ram Rai".
        let at = if has(1) && has(4) { 0 } else { 2 };
        at.min(GREETINGS.len() - 1)
    }
}
