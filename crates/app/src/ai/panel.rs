//! Connects the chat panel to the sheet, the Word page, settings and the
//! store. The logic lives in the window-free modules next to this one.

use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Duration;

use ed_ai_client::{ApiKey, Config, Error, ModelInfo};
use ed_ai_tools::Selection;
use ed_grid::{SheetEvent, SheetView};
use ed_store::Store;
use ed_ui::chat::{Chat, ChatEvent, ChatOffer, KeyState, Models, SettingsState};
use ed_ui::{Kind, Shell, ShellEvent};
use gpui::{Context, Entity, Subscription, Task, Window};

use super::convo::Conversation;
use super::keys::KeyStore;
use super::runner::{self, RunEvent, RunHandle};
use super::saved;
use super::settings;
use crate::view::DocumentView;

/// How often a running request's events are read.
const POLL: Duration = Duration::from_millis(30);

/// Where the AI connects and keeps its things.
pub struct Setup {
    pub endpoint: String,
    pub keys: Box<dyn KeyStore>,
    pub store: Store,
    /// Why settings cannot be kept, if they cannot.
    pub store_problem: Option<String>,
}

struct Slot {
    convo: Conversation,
    run: Option<RunHandle>,
}

impl Slot {
    fn new(kind: Kind) -> Self {
        Self {
            convo: Conversation::new(kind),
            run: None,
        }
    }
}

enum ModelList {
    NotLoaded,
    Loading(Receiver<Result<Vec<ModelInfo>, Error>>),
    Failed(String),
    Loaded(Vec<ModelInfo>),
}

pub struct Assistant {
    chat: Entity<Chat>,
    sheet: Entity<SheetView>,
    document: Entity<DocumentView>,
    kind: Kind,
    setup: Setup,
    model: Option<String>,
    models: ModelList,
    key: KeyState,
    /// Why settings were opened instead of sending.
    notice: Option<String>,
    excel: Slot,
    word: Slot,
    /// The spreadsheet's file, so its chats are linked to it.
    sheet_path: Option<String>,
    /// The last chat about that file, offered while the chat is empty.
    offer: Option<ChatOffer>,
    polling: bool,
    /// The model list started loading where no context was at hand.
    polling_needed: bool,
    _poll: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl Assistant {
    pub fn new(
        shell: &Entity<Shell>,
        sheet: Entity<SheetView>,
        document: Entity<DocumentView>,
        setup: Setup,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let chat = shell.read(cx).chat();
        let kind = shell.read(cx).kind();
        let subscriptions = vec![
            cx.subscribe_in(&chat, window, |this, _, event, window, cx| {
                this.on_chat(event, window, cx)
            }),
            cx.subscribe(&sheet, |this, _, event: &SheetEvent, cx| {
                if *event == SheetEvent::Changed {
                    this.sheet_changed(cx);
                }
            }),
            cx.subscribe(shell, |this, _, event: &ShellEvent, cx| {
                if let ShellEvent::KindChanged(kind) = *event {
                    this.kind = kind;
                    this.refresh(cx);
                }
            }),
        ];
        let key = match setup.keys.load() {
            Ok(Some(_)) => KeyState::Saved,
            Ok(None) => KeyState::Missing,
            Err(e) => KeyState::Failed(e.into()),
        };
        let model = settings::model(&setup.store);
        let mut this = Self {
            chat,
            sheet,
            document,
            kind,
            setup,
            model,
            models: ModelList::NotLoaded,
            key,
            notice: None,
            excel: Slot::new(Kind::Excel),
            word: Slot::new(Kind::Word),
            sheet_path: None,
            offer: None,
            polling: false,
            polling_needed: false,
            _poll: None,
            _subscriptions: subscriptions,
        };
        this.refresh(cx);
        this
    }

    /// The spreadsheet now holds another workbook, from `path` or new.
    /// Suggestions about the old one are dropped, and the last chat about
    /// the new file is offered.
    pub fn sheet_replaced(&mut self, path: Option<String>, cx: &mut Context<Self>) {
        if let Some(run) = &self.excel.run {
            run.cancel();
        }
        self.excel = Slot::new(Kind::Excel);
        self.offer = path
            .as_deref()
            .and_then(|p| saved::last_chat_for(&self.setup.store, p, saved::now_ms()));
        self.sheet_path = path;
        self.refresh(cx);
    }

    /// The workbook was saved under a new name: chats started from now on
    /// belong to it.
    pub fn sheet_saved_as(&mut self, path: String) {
        self.sheet_path = Some(path);
    }

    /// The Word page was emptied for a new document.
    pub fn word_replaced(&mut self, cx: &mut Context<Self>) {
        if let Some(run) = &self.word.run {
            run.cancel();
        }
        self.word = Slot::new(Kind::Word);
        self.refresh(cx);
    }

    fn slot(&mut self) -> &mut Slot {
        match self.kind {
            Kind::Excel => &mut self.excel,
            Kind::Word => &mut self.word,
        }
    }

    fn on_chat(&mut self, event: &ChatEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            ChatEvent::Send(text) => self.send(text, false, window, cx),
            ChatEvent::Retry => {
                if let Some(text) = self.slot().convo.retry_text() {
                    self.send(&text, true, window, cx);
                }
            }
            ChatEvent::Stop => {
                let slot = self.slot();
                if let Some(run) = &slot.run {
                    run.cancel();
                    slot.convo.stopping();
                }
            }
            ChatEvent::NewChat => {
                *self.slot() = Slot::new(self.kind);
            }
            ChatEvent::Close => {}
            ChatEvent::OpenSettings => {
                self.notice = None;
                self.load_models(false);
            }
            ChatEvent::SaveKey(text) => {
                let key = ApiKey::new(text.as_str());
                if !key.is_empty() {
                    self.key = match self.setup.keys.save(&key) {
                        Ok(()) => KeyState::Saved,
                        Err(e) => KeyState::Failed(e.into()),
                    };
                    self.back_to_chat_if_ready(window, cx);
                }
            }
            ChatEvent::RemoveKey => {
                self.key = match self.setup.keys.remove() {
                    Ok(()) => KeyState::Missing,
                    Err(e) => KeyState::Failed(e.into()),
                };
            }
            ChatEvent::ChooseModel(id) => {
                self.model = Some(id.clone());
                if let Err(e) = settings::set_model(&mut self.setup.store, id) {
                    self.setup.store_problem = Some(e);
                }
                self.back_to_chat_if_ready(window, cx);
            }
            ChatEvent::ReloadModels => self.load_models(true),
            ChatEvent::OpenHistory => self.show_history(cx),
            ChatEvent::OpenChat(id) => match saved::reopen(&self.setup.store, *id) {
                Ok(convo) => {
                    let slot = match convo.kind {
                        Kind::Excel => &mut self.excel,
                        Kind::Word => &mut self.word,
                    };
                    *slot = Slot { convo, run: None };
                }
                Err(e) => self
                    .slot()
                    .convo
                    .note_error(format!("The chat could not be opened: {e}")),
            },
            ChatEvent::DeleteChat(id) => {
                if self.setup.store.delete_chat(*id).is_ok() {
                    for slot in [&mut self.excel, &mut self.word] {
                        if slot.convo.chat_id == Some(*id) {
                            *slot = Slot::new(slot.convo.kind);
                        }
                    }
                }
                self.show_history(cx);
            }
            ChatEvent::Accept(card) => {
                // A refusal is shown on the card itself.
                let review = &mut self.excel.convo.review;
                let _ = self.sheet.update(cx, |view, cx| {
                    view.update_book(cx, |book| review.accept(*card, book))
                });
            }
            ChatEvent::AcceptAll => {
                let review = &mut self.excel.convo.review;
                let result = self.sheet.update(cx, |view, cx| {
                    view.update_book(cx, |book| review.accept_all(book))
                });
                if let Err(e) = result {
                    self.excel.convo.note_error(e);
                }
            }
            ChatEvent::Reject(card) => {
                let book = self.sheet.read(cx).book();
                self.excel.convo.review.reject(*card, book);
            }
            ChatEvent::RejectAll => self.excel.convo.review.reject_all(),
            ChatEvent::ShowCard(card) => {
                if let Some((sheet, rect)) = self.excel.convo.review.area(*card) {
                    self.sheet.update(cx, |view, cx| {
                        if sheet < view.book().sheet_count() {
                            view.set_sheet(sheet, cx);
                            view.select(rect, cx);
                        }
                    });
                }
            }
        }
        self.refresh(cx);
    }

    /// The configuration and key for a request, or why there are none.
    fn ready(&self) -> Result<(Config, ApiKey), String> {
        let key = match self.setup.keys.load() {
            Ok(key) => key,
            Err(e) => return Err(format!("The API key could not be read: {e}")),
        };
        match (key, &self.model) {
            (Some(key), Some(model)) => Ok((
                Config {
                    endpoint: self.setup.endpoint.clone(),
                    ..Config::new(model.clone())
                },
                key,
            )),
            (None, None) => Err(
                "To send messages, save your OpenRouter API key and choose a model below.".into(),
            ),
            (None, Some(_)) => Err("To send messages, save your OpenRouter API key below.".into()),
            (Some(_), None) => Err("To send messages, choose a model below.".into()),
        }
    }

    fn send(&mut self, text: &str, retry: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.slot().convo.is_running() {
            self.chat
                .update(cx, |chat, cx| chat.set_prompt_text(text, cx));
            return;
        }
        let (config, key) = match self.ready() {
            Ok(ready) => ready,
            Err(notice) => {
                if !retry {
                    self.chat
                        .update(cx, |chat, cx| chat.set_prompt_text(text, cx));
                }
                self.notice = Some(notice);
                self.load_models(false);
                self.refresh(cx);
                self.chat
                    .update(cx, |chat, cx| chat.show_settings(window, cx));
                return;
            }
        };
        let job = match self.kind {
            Kind::Excel => {
                let view = self.sheet.read(cx);
                let info = view.selection_info();
                let selection = Selection {
                    sheet: info.sheet,
                    first: info.rect.top_left(),
                    last: ed_model::sheet::CellRef {
                        row: info.rect.bottom,
                        col: info.rect.right,
                    },
                };
                let author = format!("AI ({})", config.model);
                self.excel
                    .convo
                    .begin_sheet(text, retry, view.book(), Some(selection), &author)
            }
            Kind::Word => {
                let document = self.document.read(cx).text();
                self.word.convo.begin_word(text, retry, &document)
            }
        };
        match job {
            Ok(job) => {
                self.slot().run = Some(runner::start(job, config, key));
                self.start_polling(cx);
            }
            Err(e) => self.slot().convo.note_error(e),
        }
        self.refresh(cx);
    }

    fn back_to_chat_if_ready(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.notice.is_some() && self.ready().is_ok() {
            self.notice = None;
            self.chat.update(cx, |chat, cx| chat.show_chat(window, cx));
        }
    }

    fn load_models(&mut self, again: bool) {
        let load = match self.models {
            ModelList::NotLoaded | ModelList::Failed(_) => true,
            ModelList::Loaded(_) => again,
            ModelList::Loading(_) => false,
        };
        if load {
            let config = Config {
                endpoint: self.setup.endpoint.clone(),
                ..Config::default()
            };
            self.models = ModelList::Loading(runner::fetch_models(config));
            self.polling_needed = true;
        }
    }

    fn show_history(&mut self, cx: &mut Context<Self>) {
        let current = self.slot().convo.chat_id;
        let rows = saved::history(&self.setup.store, self.kind, current, saved::now_ms());
        self.chat.update(cx, |chat, cx| chat.set_history(rows, cx));
    }

    fn sheet_changed(&mut self, cx: &mut Context<Self>) {
        let book = self.sheet.read(cx).book();
        self.excel.convo.review.check(book);
        self.refresh(cx);
    }

    fn start_polling(&mut self, cx: &mut Context<Self>) {
        if self.polling {
            return;
        }
        self.polling = true;
        self._poll = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(POLL).await;
                let more = this.update(cx, |this, cx| this.poll(cx)).unwrap_or(false);
                if !more {
                    break;
                }
            }
        }));
    }

    /// Reads what arrived from requests and the model list. Returns whether
    /// to keep reading.
    fn poll(&mut self, cx: &mut Context<Self>) -> bool {
        let mut changed = false;
        for kind in [Kind::Excel, Kind::Word] {
            loop {
                let slot = match kind {
                    Kind::Excel => &mut self.excel,
                    Kind::Word => &mut self.word,
                };
                let Some(run) = &slot.run else { break };
                let event = match run.events.try_recv() {
                    Ok(event) => event,
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        slot.run = None;
                        slot.convo
                            .abandon("The request stopped unexpectedly. Try again.");
                        changed = true;
                        break;
                    }
                };
                changed = true;
                match event {
                    RunEvent::Done(done) => {
                        slot.run = None;
                        let book = self.sheet.read(cx).book();
                        if let Some(result) = slot.convo.finish(*done, book) {
                            let model = self.model.clone().unwrap_or_default();
                            let path = match kind {
                                Kind::Excel => self.sheet_path.as_deref(),
                                Kind::Word => None,
                            };
                            if let Err(e) = saved::save(
                                &mut self.setup.store,
                                &mut slot.convo,
                                result,
                                &model,
                                path,
                                saved::now_ms(),
                            ) {
                                self.setup.store_problem =
                                    Some(format!("The chat could not be saved: {e}"));
                            }
                        }
                    }
                    other => slot.convo.on_event(other),
                }
            }
        }
        if let ModelList::Loading(rx) = &self.models {
            match rx.try_recv() {
                Ok(Ok(list)) => self.models = ModelList::Loaded(list),
                Ok(Err(e)) => self.models = ModelList::Failed(e.to_string()),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.models = ModelList::Failed("The model list could not be loaded.".into())
                }
            }
            changed |= !matches!(self.models, ModelList::Loading(_));
        }
        if changed {
            self.refresh(cx);
        }
        let more = self.excel.run.is_some()
            || self.word.run.is_some()
            || matches!(self.models, ModelList::Loading(_));
        if !more {
            self.polling = false;
        }
        more
    }

    fn model_name(&self) -> String {
        let Some(id) = &self.model else {
            return String::new();
        };
        match &self.models {
            ModelList::Loaded(list) => list
                .iter()
                .find(|m| &m.id == id)
                .map_or_else(|| id.clone(), |m| m.name.clone()),
            _ => id.clone(),
        }
    }

    /// Shows the current state in the chat panel and the grid.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.polling_needed {
            self.polling_needed = false;
            self.start_polling(cx);
        }
        let model = self.model_name();
        let offer = match self.kind {
            Kind::Excel => self
                .offer
                .clone()
                .filter(|o| self.excel.convo.chat_id != Some(o.id)),
            Kind::Word => None,
        };
        let mut state = self.slot().convo.view(&model);
        state.offer = offer;
        let settings = SettingsState {
            notice: self.notice.clone().map(Into::into),
            key: self.key.clone(),
            models: match &self.models {
                ModelList::NotLoaded => Models::NotLoaded,
                ModelList::Loading(_) => Models::Loading,
                ModelList::Failed(e) => Models::Failed(e.clone().into()),
                ModelList::Loaded(list) => Models::Loaded(settings::model_rows(list)),
            },
            selected: self.model.clone().map(Into::into),
            problem: self.setup.store_problem.clone().map(Into::into),
        };
        self.chat.update(cx, |chat, cx| {
            chat.set_state(state, cx);
            chat.set_settings(settings, cx);
        });
        let cells = self
            .excel
            .convo
            .review
            .pending_cells(self.sheet.read(cx).book());
        self.sheet
            .update(cx, |view, cx| view.set_pending(cells, cx));
    }
}
