//! The files the user gives for a chat, and the question that waits until
//! they have been read.

use ed_ui::Kind;
use ed_ui::chat::{FileAsk, FilesState, RecentRow};
use gpui::{Context, PathPromptOptions, Window};

use super::{Assistant, place};
use crate::ai::given::{Named, fits, named_in};

/// Recent files offered by the paper clip.
const RECENT: usize = 8;

impl Assistant {
    /// Whether files can be given here: where their look can be taken over.
    fn takes_files(&self) -> bool {
        self.kind == Kind::Word
    }

    pub(super) fn files_state(&mut self) -> FilesState {
        let can = self.takes_files();
        let files = &self.slot().given;
        let (given, holds) = (files.rows(), files.held.is_some());
        let recent = self.recent.iter().map(|p| RecentRow {
            name: p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
                .into(),
            folder: p
                .parent()
                .map(|f| f.to_string_lossy().into_owned())
                .unwrap_or_default()
                .into(),
        });
        FilesState {
            can,
            recent: recent.collect(),
            given,
            holds,
        }
    }

    pub(super) fn on_file(&mut self, ask: &FileAsk, window: &mut Window, cx: &mut Context<Self>) {
        match ask {
            FileAsk::Dropped(paths) => {
                for path in paths {
                    self.give(path.clone());
                }
            }
            FileAsk::Recent(i) => {
                if let Some(path) = self.recent.get(*i).cloned() {
                    self.give(path);
                }
            }
            FileAsk::List => self.list_recent(),
            FileAsk::Browse => self.browse(window, cx),
            FileAsk::Answer(id, how) => {
                let slot = self.slot();
                if let Some(name) = slot.given.name(*id).filter(|_| how.is_none()) {
                    let told =
                        format!("\u{201c}{name}\u{201d} is not used, and nothing of it was read.");
                    slot.convo.note(told);
                }
                slot.given.answer(*id, *how);
                self.start_polling(cx);
                self.send_held(cx);
            }
            FileAsk::TakeOut(id) => {
                self.slot().given.take_out(*id);
                self.send_held(cx);
            }
        }
    }

    fn give(&mut self, path: std::path::PathBuf) {
        let slot = self.slot();
        if let Err(why) = slot.given.give(path) {
            slot.convo.note(why);
        }
    }

    /// Those opened lately that can be given; not the one that is open.
    fn list_recent(&mut self) {
        let own = self.documents[place(self.kind)].path.clone();
        let all = self.setup.store.list_recent_files(40).unwrap_or_default();
        let paths = all.into_iter().map(|f| std::path::PathBuf::from(f.path));
        let paths = paths.filter(|p| fits(p) && Some(p) != own.as_ref());
        self.recent = paths.take(RECENT).collect();
    }

    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = ed_ui::outside::pick(
            PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some("Give to the AI".into()),
            },
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let Some(paths) = paths.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                for path in paths {
                    this.give(path);
                }
                this.refresh(cx);
            });
        })
        .detach();
    }

    /// Finds the files a question names. True when it has to wait: for the
    /// answer what they may be used for, or until they are read.
    pub(super) fn holds(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        if !self.takes_files() {
            return false;
        }
        let own = self.documents[place(self.kind)].path.clone();
        let beside = own.as_deref().and_then(|p| p.parent());
        // Asked about once in a chat, whatever the answer was.
        let named = named_in(text, beside);
        let slot = self.slot();
        for one in named {
            match one {
                Named::File(path) if Some(&path) == own.as_ref() => {}
                Named::File(path) if slot.refused.contains(&path) => {}
                Named::File(path) => {
                    if !slot.given.has(&path) {
                        slot.refused.push(path.clone());
                    }
                    if let Err(why) = slot.given.give(path) {
                        slot.convo.note(why);
                    }
                }
                Named::Not(why) => slot.convo.note(why),
            }
        }
        if !slot.given.waits() {
            return false;
        }
        slot.given.held = Some(text.to_owned());
        self.chat
            .update(cx, |chat, cx| chat.set_prompt_text(text, cx));
        self.start_polling(cx);
        self.refresh(cx);
        true
    }

    /// Sends the question that waited, once nothing keeps it.
    pub(super) fn send_held(&mut self, cx: &mut Context<Self>) {
        let given = &mut self.slot().given;
        if given.waits() {
            return;
        }
        let Some(text) = given.held.take() else {
            return;
        };
        // Changed meanwhile, it is the user's to send.
        let written = self.chat.read(cx).prompt_text(cx);
        if written.trim() != text.trim() {
            return;
        }
        if let Ok((config, key)) = self.ready() {
            self.chat
                .update(cx, |chat, cx| chat.set_prompt_text("", cx));
            self.launch(&text, false, config, key, cx);
        }
    }

    /// Whether a file was read. Returns whether the chat shows it otherwise.
    pub(super) fn poll_files(&mut self, cx: &mut Context<Self>) -> bool {
        let mut changed = false;
        for slot in [
            &mut self.excel,
            &mut self.word,
            &mut self.slides,
            &mut self.pdf,
        ] {
            changed |= slot.given.poll();
        }
        if changed {
            self.send_held(cx);
        }
        changed
    }

    pub(super) fn reads_files(&self) -> bool {
        [&self.excel, &self.word, &self.slides, &self.pdf]
            .iter()
            .any(|s| s.given.is_reading())
    }
}
