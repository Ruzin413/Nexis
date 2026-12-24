//! Connects the chat panel to the sheet, the Word page, settings and the
//! store. The logic lives in the window-free modules next to this one.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Duration;

use ed_ai_client::{ApiKey, Error, KeyNeed, ModelInfo, Provider, Wish, web_offer};
use ed_ai_tools::{PdfRequest, Selection, WordSelection};
use ed_grid::{SheetEvent, SheetView, timed};
use ed_store::Store;
use ed_ui::ai_limits::LimitsState;
use ed_ui::ai_more::AiPage;
use ed_ui::ai_runners::RunnerChange;
use ed_ui::ai_settings::{
    AiSettings, KeyState, Models, ServiceDetail, ServiceEvent, ServiceRow, ServiceState,
    SettingsState, SignInState, TestState,
};
use ed_ui::ai_web::WebChange;
use ed_ui::chat::{Chat, ChatEvent, ChatOffer, Entry, RulesState, SwitchRow};
use ed_ui::settings::Section;
use ed_ui::{Kind, Shell, ShellEvent};
use gpui::{App, Context, Entity, Subscription, Task, WeakEntity, Window};

use super::convo::{CONTINUE, Conversation};
use super::designing::{self, Making};
use super::keys::KeyStore;
use super::limits;
use super::pdf::PdfPages;
use super::rules::{self, Origin, Rules};
use super::runner::{self, Job, RunEvent, RunHandle, Suggested};
use super::runners;
use super::saved;
use super::settings;
use super::sign_in::{self, SigningIn};
use super::web;
use crate::deck::SlidesView;
use crate::files::window::Files;
use crate::pdf_view::PdfView;
use crate::proposed::ProposalAsk;
use crate::view::DocumentView;
use crate::wanted::WantPicture;
use ed_model::suggest::Suggestions;
use ed_slides::template::Recipe;

mod painting;

/// How often a running request's events are read.
const POLL: Duration = Duration::from_millis(30);

/// Where the AI connects and keeps its things.
pub struct Setup {
    pub keys: Box<dyn KeyStore>,
    pub store: Store,
    /// Why settings cannot be kept, if they cannot.
    pub store_problem: Option<String>,
    /// For the practice mode only: presets whose address is replaced by a
    /// local fake server's, as `(id, base_url)`.
    pub addresses: Vec<(String, String)>,
}

struct Slot {
    convo: Conversation,
    run: Option<RunHandle>,
    /// Where the running request went, with its model.
    target: Option<(Provider, String)>,
    /// Whether this chat searches the web, when the user said so here.
    web: Option<bool>,
}

impl Slot {
    fn new(kind: Kind) -> Self {
        Self {
            convo: Conversation::new(kind),
            run: None,
            target: None,
            web: None,
        }
    }
}

/// The instructions for one open document.
#[derive(Default)]
struct DocumentRules {
    /// Those in the document itself.
    own: String,
    path: Option<PathBuf>,
    rules: Rules,
}

fn place(kind: Kind) -> usize {
    match kind {
        Kind::Word => 0,
        Kind::Excel => 1,
        Kind::Presentation => 2,
        Kind::Pdf => 3,
    }
}

enum ModelList {
    Loading(Receiver<Result<Vec<ModelInfo>, Error>>),
    Failed(Error),
    Loaded(Vec<ModelInfo>),
}

pub struct Assistant {
    shell: WeakEntity<Shell>,
    chat: Entity<Chat>,
    ai: Entity<AiSettings>,
    sheet: Entity<SheetView>,
    document: Entity<DocumentView>,
    deck: Entity<SlidesView>,
    file: Entity<PdfView>,
    /// The open files, once they are there: a new design adds to them.
    files: Option<WeakEntity<Files>>,
    /// What the open files say about how the AI works on them.
    documents: [DocumentRules; 4],
    kind: Kind,
    setup: Setup,
    /// Every service, presets first.
    services: Vec<Provider>,
    /// The service in use, and its model.
    provider: Provider,
    model: Option<String>,
    /// Each service's model list, once asked for.
    lists: HashMap<String, ModelList>,
    /// Who runs the models, once asked for.
    companies: runners::Lists,
    keys: HashMap<String, KeyState>,
    /// The service opened in settings.
    open: Option<String>,
    /// Why settings were opened instead of sending, or what a change in
    /// settings means.
    notice: Option<String>,
    /// A change in settings that failed, in plain words.
    settings_error: Option<String>,
    /// What was wrong with the limits that were typed.
    limits_problem: Option<String>,
    /// A login in the browser, under way or failed.
    sign_in: Option<SigningIn>,
    excel: Slot,
    word: Slot,
    slides: Slot,
    pdf: Slot,
    /// The state of the document and the slides that their suggestions were
    /// last compared with.
    word_seen: u64,
    /// The cards the page was asked to show, and the changes the document
    /// had then.
    word_shown: (Vec<u64>, u64),
    sheet_shown: (Vec<u64>, u64),
    slides_shown: (Vec<u64>, u64),
    slides_seen: u64,
    /// The spreadsheet's file, so its chats are linked to it.
    sheet_path: Option<String>,
    /// The last chat about that file, offered while the chat is empty.
    offer: Option<ChatOffer>,
    /// The seconds each running request shows.
    clocks: [Option<u64>; 4],
    /// Pictures that are wanted, and who paints.
    painting: painting::Painting,
    polling: bool,
    /// A model list started loading where no context was at hand.
    polling_needed: bool,
    _poll: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

/// The views the chat reads and edits.
pub struct Views {
    pub sheet: Entity<SheetView>,
    pub document: Entity<DocumentView>,
    pub deck: Entity<SlidesView>,
    pub file: Entity<PdfView>,
}

impl Assistant {
    pub fn new(
        shell: &Entity<Shell>,
        views: Views,
        setup: Setup,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let Views {
            sheet,
            document,
            deck,
            file,
        } = views;
        let chat = shell.read(cx).chat();
        let ai = shell.read(cx).settings().read(cx).ai();
        let kind = shell.read(cx).kind();
        let subscriptions = vec![
            cx.subscribe_in(&ai, window, |this, _, event, window, cx| {
                this.on_service(event, window, cx)
            }),
            cx.subscribe_in(&chat, window, |this, _, event, window, cx| {
                this.on_chat(event, window, cx)
            }),
            cx.subscribe(&sheet, |this, _, event: &SheetEvent, cx| {
                if *event == SheetEvent::Changed {
                    this.sheet_changed(cx);
                }
            }),
            cx.subscribe_in(&deck, window, |this, _, ask: &ProposalAsk, window, cx| {
                this.on_page_ask(*ask, window, cx)
            }),
            cx.subscribe_in(&sheet, window, |this, _, event: &SheetEvent, window, cx| {
                if let SheetEvent::Proposal(ask) = event {
                    this.on_page_ask(*ask, window, cx);
                }
            }),
            cx.subscribe_in(&sheet, window, |this, _, _: &WantPicture, window, cx| {
                this.ask_picture(Kind::Excel, window, cx)
            }),
            cx.subscribe_in(&document, window, |this, _, _: &WantPicture, window, cx| {
                this.ask_picture(Kind::Word, window, cx)
            }),
            cx.subscribe_in(&deck, window, |this, _, _: &WantPicture, window, cx| {
                this.ask_picture(Kind::Presentation, window, cx)
            }),
            cx.observe(&document, |this, _, cx| this.word_changed(cx)),
            cx.subscribe_in(
                &document,
                window,
                |this, _, ask: &ProposalAsk, window, cx| this.on_page_ask(*ask, window, cx),
            ),
            cx.observe(&deck, |this, _, cx| this.slides_changed(cx)),
            cx.subscribe(shell, |this, _, event: &ShellEvent, cx| {
                if let ShellEvent::KindChanged(kind) = *event {
                    this.kind = kind;
                    this.refresh(cx);
                }
            }),
        ];
        let mut this = Self {
            shell: shell.downgrade(),
            chat,
            ai,
            sheet,
            document,
            deck,
            file,
            files: None,
            documents: Default::default(),
            kind,
            setup,
            services: Vec::new(),
            provider: Provider::openrouter(),
            model: None,
            lists: HashMap::new(),
            companies: runners::Lists::default(),
            keys: HashMap::new(),
            open: None,
            notice: None,
            settings_error: None,
            limits_problem: None,
            sign_in: None,
            excel: Slot::new(Kind::Excel),
            word: Slot::new(Kind::Word),
            slides: Slot::new(Kind::Presentation),
            pdf: Slot::new(Kind::Pdf),
            word_seen: 0,
            word_shown: Default::default(),
            sheet_shown: Default::default(),
            slides_shown: Default::default(),
            slides_seen: 0,
            sheet_path: None,
            offer: None,
            clocks: [None; 4],
            painting: Default::default(),
            polling: false,
            polling_needed: false,
            _poll: None,
            _subscriptions: subscriptions,
        };
        this.reload_services();
        for kind in Kind::ALL.into_iter().chain([Kind::Pdf]) {
            this.gather_rules(kind);
        }
        this.refresh(cx);
        this
    }

    /// The document of this kind, where it is and the instructions in it.
    /// Called for every change of the open files, so it does nothing when
    /// all is as before.
    pub fn document_rules(
        &mut self,
        kind: Kind,
        own: &str,
        path: Option<&Path>,
        cx: &mut Context<Self>,
    ) {
        let own = match (kind, path) {
            (Kind::Pdf, Some(path)) => rules::beside_pdf(&self.setup.store, path),
            _ => own.to_owned(),
        };
        let now = &mut self.documents[place(kind)];
        if now.own == own && now.path.as_deref() == path {
            return;
        }
        let had_name = now.path.is_some();
        let same = now.path.as_deref() == path;
        (now.own, now.path) = (own, path.map(Path::to_path_buf));
        if !same {
            self.count_costs(kind, had_name);
        }
        self.gather_rules(kind);
        self.refresh(cx);
    }

    fn gather_rules(&mut self, kind: Kind) {
        let now = &mut self.documents[place(kind)];
        now.rules = Rules::of(&self.setup.store, &now.own, now.path.as_deref());
    }

    /// The user wrote these instructions for the document that is shown.
    fn save_rules(&mut self, text: &str, cx: &mut Context<Self>) {
        let kind = self.kind;
        let path = self.documents[place(kind)].path.clone();
        let kept = match (kind, &path) {
            (Kind::Pdf, Some(path)) => rules::set_beside_pdf(&mut self.setup.store, path, text),
            _ => {
                if let Some(files) = self.files.as_ref().and_then(WeakEntity::upgrade) {
                    files.update(cx, |f, cx| f.set_instructions(kind, text, cx));
                }
                Ok(())
            }
        };
        if let Err(e) = kept.and_then(|()| rules::agree(&mut self.setup.store, text)) {
            self.slot().convo.note_error(e);
        }
        self.documents[place(kind)].own = text.to_owned();
        self.gather_rules(kind);
    }

    fn rules_state(&self) -> RulesState {
        let now = &self.documents[place(self.kind)];
        let sent = now.rules.to_send();
        let whole: usize = now.rules.0.iter().map(|r| r.text.chars().count()).sum();
        RulesState {
            own: now.own.clone().into(),
            used: sent.iter().map(|r| r.from.clone().into()).collect(),
            tokens: now.rules.tokens(),
            cut: whole > rules::MOST,
            unknown: now.rules.unknown().map(|r| {
                let from = match &r.origin {
                    Origin::Folder(path) => path.to_string_lossy().into_owned(),
                    _ => "This file".to_owned(),
                };
                (from.into(), r.text.clone().into())
            }),
            in_file: self.kind != Kind::Pdf,
        }
    }

    pub fn know_files(&mut self, files: WeakEntity<Files>) {
        self.files = Some(files);
    }

    /// The spreadsheet now holds another workbook, from `path` or new.
    /// Suggestions about the old one are dropped, and the last chat about
    /// the new file is offered.
    pub fn sheet_replaced(&mut self, path: Option<String>, cx: &mut Context<Self>) {
        if let Some(run) = &self.excel.run {
            run.cancel();
        }
        self.excel = Slot::new(Kind::Excel);
        self.forget_pictures(Kind::Excel);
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
        self.forget_pictures(Kind::Word);
        self.refresh(cx);
    }

    /// The presentation was replaced by another or a new one.
    pub fn slides_replaced(&mut self, cx: &mut Context<Self>) {
        if let Some(run) = &self.slides.run {
            run.cancel();
        }
        self.slides = Slot::new(Kind::Presentation);
        self.forget_pictures(Kind::Presentation);
        self.refresh(cx);
    }

    /// Another PDF file is shown, or none.
    pub fn pdf_replaced(&mut self, cx: &mut Context<Self>) {
        if let Some(run) = &self.pdf.run {
            run.cancel();
        }
        self.pdf = Slot::new(Kind::Pdf);
        self.refresh(cx);
    }

    fn slot(&mut self) -> &mut Slot {
        self.slot_of(self.kind)
    }

    /// The service with its address as the practice mode replaces it.
    fn placed(&self, provider: Provider) -> Provider {
        match self
            .setup
            .addresses
            .iter()
            .find(|(id, _)| *id == provider.id)
        {
            Some((_, base)) => Provider {
                base_url: base.clone(),
                ..provider
            },
            None => provider,
        }
    }

    /// Reads the services, the one in use and the key states again.
    fn reload_services(&mut self) {
        let store = &self.setup.store;
        let services: Vec<Provider> = settings::services(store)
            .into_iter()
            .map(|p| self.placed(p))
            .collect();
        let current = self.placed(settings::current(store));
        self.model = settings::model_for(store, &current.id);
        self.provider = current;
        self.keys = services
            .iter()
            .map(|p| (p.id.clone(), self.key_state(p)))
            .collect();
        self.services = services;
    }

    fn key_state(&self, provider: &Provider) -> KeyState {
        if provider.key_need == KeyNeed::None {
            return KeyState::NotUsed;
        }
        match self.setup.keys.load(provider) {
            Ok(Some(_)) => KeyState::Saved,
            Ok(None) => KeyState::Missing,
            Err(e) => KeyState::Failed(e.into()),
        }
    }

    fn service(&self, id: &str) -> Option<Provider> {
        self.services.iter().find(|p| p.id == id).cloned()
    }

    fn has_key(&self, provider: &Provider) -> bool {
        provider.key_need != KeyNeed::Required
            || self.keys.get(&provider.id) == Some(&KeyState::Saved)
    }

    /// Makes `provider` the service in use, with `model`, and notes the
    /// switch in each conversation that has begun.
    fn use_service(&mut self, provider: Provider, model: Option<String>) {
        if let Err(e) = settings::set_current(&mut self.setup.store, &provider.id) {
            self.setup.store_problem = Some(e);
        }
        self.provider = provider;
        self.model = model;
        if let Some(model) = self.model.clone() {
            let label = self.label(&self.provider, &model);
            for slot in [
                &mut self.excel,
                &mut self.word,
                &mut self.slides,
                &mut self.pdf,
            ] {
                if slot.run.is_none() {
                    slot.convo.use_service(&self.provider.id, &model, &label);
                }
            }
        }
    }

    /// "OpenRouter · GPT-4o"
    fn label(&self, provider: &Provider, model: &str) -> String {
        let name = match self.lists.get(&provider.id) {
            Some(ModelList::Loaded(list)) => list
                .iter()
                .find(|m| m.id == model)
                .map_or(model, |m| m.name.as_str()),
            _ => model,
        };
        format!("{} \u{b7} {name}", provider.name)
    }

    fn on_chat(&mut self, event: &ChatEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            ChatEvent::Send(text) => self.send(text, false, window, cx),
            ChatEvent::Retry => {
                if let Some(text) = self.slot().convo.retry_text() {
                    self.send(&text, true, window, cx);
                }
            }
            ChatEvent::Continue => self.send(CONTINUE, false, window, cx),
            ChatEvent::AllowSharing => {
                self.allow_sharing(true);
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
                self.forget_pictures(self.kind);
            }
            ChatEvent::Close => {}
            ChatEvent::OpenSettings => self.settings_shown(),
            ChatEvent::Switch(id) => {
                if let Some(provider) = self.service(id) {
                    let model = settings::model_for(&self.setup.store, id);
                    let waits = model
                        .as_deref()
                        .is_some_and(|m| self.needs_sharing(&provider, m));
                    self.use_service(provider, model);
                    if waits || self.ready().is_err() {
                        self.open_settings_for_send(window, cx);
                    }
                }
            }
            ChatEvent::OpenHistory => self.show_history(cx),
            ChatEvent::OpenChat(id) => match saved::reopen(&self.setup.store, *id) {
                Ok(convo) => {
                    let kind = convo.kind;
                    *self.slot_of(kind) = Slot {
                        convo,
                        run: None,
                        target: None,
                        web: None,
                    };
                    self.resume_service(kind);
                }
                Err(e) => self
                    .slot()
                    .convo
                    .note_error(format!("The chat could not be opened: {e}")),
            },
            ChatEvent::DeleteChat(id) => {
                if self.setup.store.delete_chat(*id).is_ok() {
                    for slot in [
                        &mut self.excel,
                        &mut self.word,
                        &mut self.slides,
                        &mut self.pdf,
                    ] {
                        if slot.convo.chat_id == Some(*id) {
                            *slot = Slot::new(slot.convo.kind);
                        }
                    }
                }
                self.show_history(cx);
            }
            ChatEvent::SaveRules(text) => self.save_rules(text, cx),
            ChatEvent::AgreeRules => {
                let now = &self.documents[place(self.kind)];
                if let Some(rule) = now.rules.unknown().cloned() {
                    if let Err(e) = rules::agree(&mut self.setup.store, &rule.text) {
                        self.slot().convo.note_error(e);
                    }
                    self.gather_rules(self.kind);
                }
            }
            ChatEvent::Remember(id, yes) => {
                if let Some(rule) = self.slot().convo.remember(*id, *yes) {
                    let own = self.documents[place(self.kind)].own.trim_end().to_owned();
                    let line = if own.is_empty() { "" } else { "\n" };
                    self.save_rules(&format!("{own}{line}- {rule}"), cx);
                }
            }
            ChatEvent::Web(on) => {
                if web_offer(&self.provider).is_ok() {
                    self.slot().web = Some(*on);
                } else {
                    let _ = self.shell.update(cx, |shell, cx| {
                        shell.open_settings(Section::Ai, window, cx);
                        let ai = shell.settings().read(cx).ai();
                        ai.update(cx, |ai, cx| ai.go_to(AiPage::Web, cx));
                    });
                }
            }
            // A refusal is shown on the card itself.
            ChatEvent::Accept(card) => {
                let _ = self.accept(*card, window, cx);
            }
            ChatEvent::AcceptAll => {
                if let Err(e) = self.accept_all(window, cx) {
                    self.slot().convo.note_error(e);
                }
            }
            ChatEvent::Reject(card) => {
                match self.kind {
                    Kind::Excel => {
                        let book = self.sheet.read(cx).book();
                        self.excel.convo.review.reject(*card, book);
                    }
                    Kind::Word => self.word.convo.word_review.reject(*card),
                    Kind::Presentation => self.slides.convo.slides_review.reject(*card),
                    Kind::Pdf => {}
                }
                self.check_pages(cx);
            }
            ChatEvent::RejectAll => match self.kind {
                Kind::Excel => self.excel.convo.review.reject_all(),
                Kind::Word => self.word.convo.word_review.reject_all(),
                Kind::Presentation => self.slides.convo.slides_review.reject_all(),
                Kind::Pdf => {}
            },
            ChatEvent::ShowCard(card) => self.show_card(*card, window, cx),
        }
        self.refresh(cx);
    }

    /// The user came to the AI settings.
    fn settings_shown(&mut self) {
        self.notice = None;
        self.settings_error = None;
        self.open = Some(self.provider.id.clone());
        self.load_models(&self.provider.id.clone(), false);
        self.read_companies();
        // Whether the services on this PC are running.
        let local: Vec<String> = self
            .services
            .iter()
            .filter(|p| p.is_local() && !p.custom)
            .map(|p| p.id.clone())
            .collect();
        for id in local {
            self.load_models(&id, false);
        }
    }

    fn on_service(&mut self, event: &ServiceEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            ServiceEvent::Shown => self.settings_shown(),
            ServiceEvent::Open(id) => {
                self.settings_error = None;
                if self.open.as_deref() == Some(id) {
                    self.open = None;
                } else {
                    self.open = Some(id.clone());
                    self.load_models(id, false);
                    self.read_companies();
                }
            }
            ServiceEvent::SaveKey { service, key } => {
                self.save_key(service, &ApiKey::new(key.as_str()));
                self.back_to_chat_if_ready(window, cx);
            }
            ServiceEvent::RemoveKey(id) => {
                if let Some(provider) = self.service(id) {
                    let state = match self.setup.keys.remove(&provider) {
                        Ok(()) => KeyState::Missing,
                        Err(e) => KeyState::Failed(e.into()),
                    };
                    self.keys.insert(provider.id.clone(), state);
                    if provider.key_need == KeyNeed::Required {
                        self.lists.remove(&provider.id);
                    }
                }
            }
            ServiceEvent::Test(id) => self.load_models(id, true),
            ServiceEvent::ChooseModel { service, model } => {
                if let Some(provider) = self.service(service) {
                    if let Some(ModelList::Loaded(list)) = self.lists.get(service)
                        && let Some(info) = list.iter().find(|m| &m.id == model)
                    {
                        limits::note_price(&mut self.setup.store, service, info);
                    }
                    let max_output = match self.lists.get(service) {
                        Some(ModelList::Loaded(list)) => list
                            .iter()
                            .find(|m| &m.id == model)
                            .and_then(|m| m.max_output),
                        _ => None,
                    };
                    if let Err(e) =
                        settings::set_model_for(&mut self.setup.store, service, model, max_output)
                    {
                        self.setup.store_problem = Some(e);
                    }
                    self.use_service(provider, Some(model.clone()));
                    self.read_companies();
                    self.back_to_chat_if_ready(window, cx);
                }
            }
            ServiceEvent::ChangeRunners {
                service,
                model,
                change,
            } => self.change_runners(service, model, change),
            ServiceEvent::Add { name, address, key } => {
                self.settings_error = None;
                match settings::add_custom(&mut self.setup.store, name, address, saved::now_ms()) {
                    Ok(provider) => {
                        if let Some(key) = key.as_deref().map(ApiKey::new)
                            && !key.is_empty()
                            && let Err(e) = self.setup.keys.save(&provider, &key)
                        {
                            self.settings_error = Some(e);
                        }
                        self.reload_services();
                        self.open = Some(provider.id.clone());
                        self.load_models(&provider.id, true);
                    }
                    Err(e) => self.settings_error = Some(e),
                }
            }
            ServiceEvent::Edit { id, name, address } => {
                self.settings_error = None;
                match settings::edit_custom(
                    &mut self.setup.store,
                    self.setup.keys.as_ref(),
                    id,
                    name,
                    address,
                ) {
                    Ok(edited) => {
                        if edited.key_removed {
                            self.notice = Some(format!(
                                "{} now has an address on another host, so its saved key was removed. Enter the key for the new address.",
                                edited.provider.name
                            ));
                        }
                        self.reload_services();
                        self.lists.remove(id);
                        self.load_models(id, true);
                    }
                    Err(e) => self.settings_error = Some(e),
                }
            }
            ServiceEvent::Remove(id) => {
                if let Err(e) =
                    settings::remove_custom(&mut self.setup.store, self.setup.keys.as_ref(), id)
                {
                    self.settings_error = Some(e);
                }
                self.lists.remove(id);
                self.open = None;
                self.reload_services();
            }
            ServiceEvent::SignIn(id) => {
                if let Some(provider) = self.service(id) {
                    let practice = !self.setup.addresses.is_empty();
                    self.sign_in = Some(sign_in::start(provider, |url| {
                        if practice {
                            super::fake::browse(url);
                        } else {
                            ed_ui::outside::open_url(url, cx);
                        }
                    }));
                    self.start_polling(cx);
                }
            }
            ServiceEvent::CancelSignIn => self.sign_in = None,
            ServiceEvent::SaveRules(text) => {
                if let Err(e) = rules::set_everywhere(&mut self.setup.store, text) {
                    self.settings_error = Some(e);
                }
                for kind in Kind::ALL.into_iter().chain([Kind::Pdf]) {
                    self.gather_rules(kind);
                }
            }
            ServiceEvent::Paint(change) => self.change_painting(change),
            ServiceEvent::Limits { money, answer } => {
                self.limits_problem = limits::choose(&mut self.setup.store, money, answer).err();
            }
            ServiceEvent::Web(change) => {
                let mut chosen = web::chosen(&self.setup.store);
                match *change {
                    WebChange::On(on) => chosen.on = on,
                    WebChange::Thorough(thorough) => chosen.thorough = thorough,
                    WebChange::Most(most) => chosen.most = most,
                }
                if let Err(e) = web::choose(&mut self.setup.store, chosen) {
                    self.settings_error = Some(e);
                }
            }
            ServiceEvent::AllowSharing(on) => {
                self.allow_sharing(*on);
                self.back_to_chat_if_ready(window, cx);
            }
        }
        self.refresh(cx);
    }

    fn change_runners(&mut self, service: &str, model: &str, change: &RunnerChange) {
        let Some(routing) = self.service(service).and_then(|p| p.routing) else {
            return;
        };
        let store = &mut self.setup.store;
        let before = runners::chosen(store, service, model);
        let offers = self.companies.offers(service, model);
        let after = runners::change(before.clone(), change, &routing, offers);
        if after != before
            && let Err(e) = runners::choose(store, service, model, &after)
        {
            self.setup.store_problem = Some(e);
        }
        if matches!(change, RunnerChange::Wish(_) | RunnerChange::ReadAgain) {
            self.read_companies();
        }
    }

    /// Asks who runs the model of the service open in settings, while the
    /// user chooses among them.
    fn read_companies(&mut self) {
        let open = self.open.as_deref().and_then(|id| self.service(id));
        let Some(provider) = open.filter(|p| p.routing.is_some()) else {
            return;
        };
        let store = &self.setup.store;
        let Some(model) = settings::model_for(store, &provider.id) else {
            return;
        };
        if runners::chosen(store, &provider.id, &model).wish != Wish::Own {
            return;
        }
        let key = self.setup.keys.load(&provider).ok().flatten();
        let key = key.unwrap_or_else(|| ApiKey::new(""));
        let config = ed_ai_client::Config::for_provider(provider, model);
        self.companies.read(config, key);
        self.polling_needed = true;
    }

    fn allow_sharing(&mut self, on: bool) {
        if let Err(e) = settings::allow_sharing(&mut self.setup.store, on) {
            self.setup.store_problem = Some(e);
        }
    }

    /// Whether the model most likely answers only once services that keep
    /// what is sent are allowed.
    fn needs_sharing(&self, provider: &Provider, model: &str) -> bool {
        let info = match self.lists.get(&provider.id) {
            Some(ModelList::Loaded(list)) => list.iter().find(|m| m.id == model),
            _ => None,
        };
        settings::needs_sharing(&self.setup.store, provider, model, info)
    }

    fn save_key(&mut self, id: &str, key: &ApiKey) {
        let Some(provider) = self.service(id).filter(|_| !key.is_empty()) else {
            return;
        };
        let state = match self.setup.keys.save(&provider, key) {
            Ok(()) => KeyState::Saved,
            Err(e) => KeyState::Failed(e.into()),
        };
        self.keys.insert(provider.id.clone(), state);
        self.lists.remove(&provider.id);
        self.load_models(&provider.id, true);
    }

    fn accept(
        &mut self,
        card: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        match self.kind {
            Kind::Excel => {
                let review = &mut self.excel.convo.review;
                return self.sheet.update(cx, |view, cx| {
                    view.update_book(cx, |book| review.accept(card, book))
                });
            }
            Kind::Word => {
                let review = &mut self.word.convo.word_review;
                self.document.update(cx, |view, cx| {
                    let right = view.contents_are_right();
                    review.accept(card, |label, ops| {
                        view.accept_proposed(label, ops, window, cx)
                    })?;
                    if right {
                        view.renew_contents(&review.needed(), window, cx);
                    }
                    Ok::<_, String>(())
                })?;
            }
            Kind::Presentation => {
                let review = &mut self.slides.convo.slides_review;
                self.deck.update(cx, |view, cx| {
                    review.accept(card, |label, ops| {
                        view.accept_proposed(label, ops, window, cx)
                    })
                })?;
            }
            Kind::Pdf => {}
        }
        self.check_pages(cx);
        Ok(())
    }

    fn accept_all(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        match self.kind {
            Kind::Excel => {
                let review = &mut self.excel.convo.review;
                self.sheet.update(cx, |view, cx| {
                    view.update_book(cx, |book| review.accept_all(book))
                })?;
            }
            Kind::Word => {
                let review = &mut self.word.convo.word_review;
                self.document.update(cx, |view, cx| {
                    let Some(doc) = view.word().map(|e| e.doc().clone()) else {
                        return Ok(0);
                    };
                    let right = view.contents_are_right();
                    let done = review.accept_all(&doc, |label, ops| {
                        view.accept_proposed(label, ops, window, cx)
                    })?;
                    if right && done > 0 {
                        view.renew_contents(&review.needed(), window, cx);
                    }
                    Ok::<_, String>(done)
                })?;
            }
            Kind::Presentation => {
                let review = &mut self.slides.convo.slides_review;
                self.deck.update(cx, |view, cx| {
                    let pres = view.editor().presentation().clone();
                    review.accept_all(&pres, |label, ops| {
                        view.accept_proposed(label, ops, window, cx)
                    })
                })?;
            }
            Kind::Pdf => {}
        }
        self.check_pages(cx);
        Ok(())
    }

    /// Where a card's change is, in words for "Go to ...".
    fn card_place(&self, card: u64, cx: &App) -> String {
        match self.kind {
            Kind::Excel => {
                let Some((sheet, r)) = self.excel.convo.review.area(card) else {
                    return String::new();
                };
                let cell = ed_grid::nav::cell_name(ed_model::sheet::CellRef {
                    row: r.top,
                    col: r.left,
                });
                let book = self.sheet.read(cx).book();
                match book.workbook().sheets.get(sheet) {
                    Some(s) if book.sheet_count() > 1 => format!("{cell} in {}", s.name),
                    _ => cell,
                }
            }
            Kind::Presentation => {
                let deck = self.deck.read(cx);
                let there = || {
                    let pres = deck.editor().presentation();
                    let places = self.slides.convo.slides_review.places(card);
                    places.into_iter().find_map(|s| pres.slide_index(s))
                };
                let number = deck.proposal_slide(card).or_else(there);
                number.map_or(String::new(), |n| format!("slide {}", n + 1))
            }
            Kind::Word | Kind::Pdf => String::new(),
        }
    }

    /// Goes to what a card changes.
    fn show_card(&mut self, card: u64, window: &mut Window, cx: &mut Context<Self>) {
        match self.kind {
            Kind::Excel => {
                let shown = self
                    .sheet
                    .update(cx, |view, cx| view.go_to_proposal(card, cx));
                if let Some((sheet, rect)) = self.excel.convo.review.area(card).filter(|_| !shown) {
                    self.sheet.update(cx, |view, cx| {
                        if sheet < view.book().sheet_count() {
                            view.set_sheet(sheet, cx);
                            view.select(rect, cx);
                        }
                    });
                }
            }
            Kind::Word => {
                let places = self.word.convo.word_review.places(card);
                self.document.update(cx, |view, cx| {
                    if view.show_proposal(card, cx) {
                        return true;
                    }
                    places.into_iter().any(|b| view.show_block(b, window, cx))
                });
            }
            Kind::Presentation => {
                let places = self.slides.convo.slides_review.places(card);
                self.deck.update(cx, |view, cx| {
                    if view.show_proposal(card, cx) {
                        return true;
                    }
                    places.into_iter().any(|s| view.show_slide(s, window, cx))
                });
            }
            Kind::Pdf => {}
        }
    }

    /// Compares the suggestions on the document and the slides with what
    /// they are now. Returns whether a card changed.
    fn check_pages(&mut self, cx: &Context<Self>) -> bool {
        let mut changed = false;
        if let Some(e) = self.document.read(cx).word() {
            self.word_seen = e.changes();
            changed |= self.word.convo.word_review.check(e.doc());
        }
        let deck = self.deck.read(cx).editor();
        self.slides_seen = deck.changes();
        changed |= self.slides.convo.slides_review.check(deck.presentation());
        changed
    }

    fn word_changed(&mut self, cx: &mut Context<Self>) {
        let now = self.document.read(cx).word().map(|e| e.changes());
        if now.is_some_and(|n| n != self.word_seen) && self.check_pages(cx) {
            self.refresh(cx);
        }
        self.show_on_page(cx);
    }

    /// What the user did with a proposal on the page, not in the chat.
    fn on_page_ask(&mut self, ask: ProposalAsk, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.kind, Kind::Word | Kind::Excel | Kind::Presentation) {
            return;
        }
        match ask {
            ProposalAsk::Look(card) => {
                self.slot().convo.looked_at = Some(card);
                self.refresh(cx);
            }
            ProposalAsk::Accept(card) => self.on_chat(&ChatEvent::Accept(card), window, cx),
            ProposalAsk::Reject(card) => self.on_chat(&ChatEvent::Reject(card), window, cx),
            ProposalAsk::AcceptAll => self.on_chat(&ChatEvent::AcceptAll, window, cx),
            ProposalAsk::RejectAll => self.on_chat(&ChatEvent::RejectAll, window, cx),
        }
    }

    /// The page shows the cards that wait, as they fit the document now.
    fn show_on_page(&mut self, cx: &mut Context<Self>) {
        let open = self.word.convo.word_review.open_cards();
        let view = self.document.read(cx);
        // What the mouse only tries out is over in a moment.
        if view.is_trial() {
            return;
        }
        if open.is_empty() && !view.has_proposals() {
            self.word_shown = Default::default();
            return;
        }
        let Some(changes) = view.word().map(|e| e.changes()) else {
            return;
        };
        let shown = view.has_proposals();
        let stale = self.document.update(cx, |v, _| v.proposals_are_stale());
        let now = (open, changes);
        let same = now.0 == self.word_shown.0 && (shown || now.1 == self.word_shown.1);
        if same && !stale {
            return;
        }
        self.word_shown = now;
        let waiting = match self.document.read(cx).word() {
            Some(e) => timed("word copy", || self.word.convo.word_review.waiting(e.doc())),
            None => None,
        };
        self.document
            .update(cx, |v, cx| v.set_proposals(waiting, cx));
    }

    /// The same for the sheet.
    fn show_on_sheet(&mut self, cx: &mut Context<Self>) {
        let open = self.excel.convo.review.open_cards();
        let view = self.sheet.read(cx);
        let shown = view.has_proposals();
        if open.is_empty() && !shown {
            self.sheet_shown = Default::default();
            return;
        }
        let now = (open, view.book().version());
        let stale = self.sheet.update(cx, |v, _| v.proposals_are_stale());
        let same = now.0 == self.sheet_shown.0 && (shown || now.1 == self.sheet_shown.1);
        if same && !stale {
            return;
        }
        self.sheet_shown = now;
        let book = self.sheet.read(cx).book();
        let waiting = timed("second book", || self.excel.convo.review.waiting(book));
        self.sheet.update(cx, |v, cx| v.set_proposals(waiting, cx));
    }

    fn slides_changed(&mut self, cx: &mut Context<Self>) {
        let now = self.deck.read(cx).editor().changes();
        if now != self.slides_seen && self.check_pages(cx) {
            self.refresh(cx);
        }
        self.show_on_slides(cx);
    }

    /// The same for the slides.
    fn show_on_slides(&mut self, cx: &mut Context<Self>) {
        let open = self.slides.convo.slides_review.open_cards();
        let view = self.deck.read(cx);
        let shown = view.has_proposals();
        // What the mouse only tries out is over in a moment.
        if view.editor().is_trial() {
            return;
        }
        if open.is_empty() && !shown {
            self.slides_shown = Default::default();
            return;
        }
        let now = (open, view.editor().changes());
        let stale = self.deck.update(cx, |v, _| v.proposals_are_stale());
        let same = now.0 == self.slides_shown.0 && (shown || now.1 == self.slides_shown.1);
        if same && !stale {
            return;
        }
        self.slides_shown = now;
        let pres = self.deck.read(cx).editor().presentation();
        let review = &self.slides.convo.slides_review;
        let waiting = timed("second slides", || review.waiting(pres));
        self.deck.update(cx, |v, cx| v.set_proposals(waiting, cx));
    }

    fn slot_of(&mut self, kind: Kind) -> &mut Slot {
        match kind {
            Kind::Excel => &mut self.excel,
            Kind::Word => &mut self.word,
            Kind::Presentation => &mut self.slides,
            Kind::Pdf => &mut self.pdf,
        }
    }

    /// A reopened chat goes on with the service and model it used, if that
    /// service is still set up; otherwise it says so and uses the current
    /// one.
    fn resume_service(&mut self, kind: Kind) {
        let Some((id, model)) = self.slot_of(kind).convo.used.clone() else {
            return;
        };
        let current = self.model.clone().map(|m| (self.provider.id.clone(), m));
        if current.as_ref() == Some(&(id.clone(), model.clone())) {
            return;
        }
        match self.service(&id) {
            Some(provider) => {
                let label = self.label(&provider, &model);
                if let Err(e) = settings::set_current(&mut self.setup.store, &id) {
                    self.setup.store_problem = Some(e);
                }
                self.provider = provider;
                self.model = Some(model);
                self.slot_of(kind)
                    .convo
                    .note(format!("This chat used {label}, and goes on there."));
            }
            None => {
                let now = match &self.model {
                    Some(m) => self.label(&self.provider, m),
                    None => self.provider.name.clone(),
                };
                let slot = self.slot_of(kind);
                slot.convo.note(format!(
                    "This chat used a service that is no longer set up ({id}). New messages go to {now}."
                ));
                slot.convo.used = current;
            }
        }
    }

    /// The configuration and key for a request, or why there are none.
    fn ready(&self) -> Result<(ed_ai_client::Config, ApiKey), String> {
        let provider = &self.provider;
        let key = match self.setup.keys.load(provider) {
            Ok(key) => key.unwrap_or_else(|| ApiKey::new("")),
            Err(e) => return Err(format!("The API key could not be read: {e}")),
        };
        let needs_key = provider.key_need == KeyNeed::Required && key.is_empty();
        let name = &provider.name;
        match (needs_key, &self.model) {
            (false, Some(model)) => Ok((
                settings::config(&self.setup.store, provider.clone(), model),
                key,
            )),
            (true, None) => Err(format!(
                "To send messages, save your {name} API key and choose a model."
            )),
            (true, Some(_)) => Err(format!("To send messages, save your {name} API key.")),
            (false, None) => Err(format!("To send messages, choose a {name} model.")),
        }
    }

    fn open_settings_for_send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(notice) = self.ready() {
            self.notice = Some(notice);
        }
        self.open = Some(self.provider.id.clone());
        self.load_models(&self.provider.id.clone(), false);
        self.refresh(cx);
        let _ = self
            .shell
            .update(cx, |shell, cx| shell.open_settings(Section::Ai, window, cx));
    }

    fn send(&mut self, text: &str, retry: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.slot().convo.is_running() {
            self.chat
                .update(cx, |chat, cx| chat.set_prompt_text(text, cx));
            return;
        }
        let (config, key) = match self.ready() {
            Ok(ready) => ready,
            Err(_) => {
                if !retry {
                    self.chat
                        .update(cx, |chat, cx| chat.set_prompt_text(text, cx));
                }
                self.open_settings_for_send(window, cx);
                return;
            }
        };
        // The price may have changed since the model was chosen.
        if let Some(ModelList::Loaded(list)) = self.lists.get(&self.provider.id)
            && let Some(model) = list.iter().find(|m| m.id == config.model)
        {
            limits::note_price(&mut self.setup.store, &self.provider.id, model);
        }
        let mut config = config;
        config.money = Some(limits::money(
            &self.setup.store,
            &self.provider.id,
            &config.model,
        ));
        if self.kind == Kind::Presentation {
            config.pictures |= self.note_seeing(&config.model);
        }
        let here = self.slot().web;
        config.web = web::for_request(&self.setup.store, &self.provider, here);
        let label = self.label(&self.provider, &config.model);
        let provider = self.provider.clone();
        self.slot()
            .convo
            .use_service(&provider.id, &config.model, &label);
        let author = format!("AI ({})", config.model);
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
                self.excel
                    .convo
                    .begin_sheet(text, retry, view.book(), Some(selection), &author)
            }
            Kind::Word => match self.document.read(cx).word() {
                Some(e) => {
                    let (from, to) = e.selection_range();
                    let selection = Some(WordSelection { from, to });
                    self.word
                        .convo
                        .begin_word(text, retry, e.doc(), selection, &author)
                }
                None => Err("There is no document to work on.".to_owned()),
            },
            Kind::Presentation => {
                let e = self.deck.read(cx).editor();
                self.slides.convo.begin_slides(
                    text,
                    retry,
                    e.presentation(),
                    e.current_slide(),
                    e.view().shapes.clone(),
                    &author,
                )
            }
            Kind::Pdf => {
                let view = self.file.read(cx);
                match view.file() {
                    Some(file) => self.pdf.convo.begin_pdf(
                        retry,
                        PdfPages(file),
                        PdfRequest {
                            text: text.to_owned(),
                            page: view.current_page(),
                            selection: view.selected_text(),
                        },
                    ),
                    None => Err("There is no PDF file to read.".to_owned()),
                }
            }
        };
        match job {
            Ok(mut job) => {
                // The file in the folder may be another one by now.
                self.gather_rules(self.kind);
                let rules = self.documents[place(self.kind)].rules.to_send();
                job.session().set_rules(rules);
                let files = self.files.as_ref().and_then(WeakEntity::upgrade);
                if let (Job::Slides { templates, .. }, Some(files)) = (&mut job, files) {
                    *templates = files.read(cx).template_place();
                }
                let model = config.model.clone();
                let unpriced = !provider.is_local()
                    && !limits::is_known(&self.setup.store, &provider.id, &model);
                let slot = self.slot();
                slot.target = Some((provider, model));
                slot.run = Some(match unpriced {
                    true => runner::start_unpriced(job, config, key),
                    false => runner::start(job, config, key),
                });
                self.start_polling(cx);
            }
            Err(e) => self.slot().convo.note_error(e),
        }
        self.refresh(cx);
    }

    /// Lets the chosen model make a template, or change `present`.
    pub fn make_template(
        &mut self,
        request: &str,
        present: Option<Recipe>,
    ) -> Result<Making, String> {
        let ready = self.ready();
        let (mut config, key) = ready.map_err(|why| {
            let why = why.replace("To send messages", "For this");
            format!("{why} The settings of the AI are in the chat.")
        })?;
        let store = &self.setup.store;
        let id = self.provider.id.clone();
        config.money = Some(limits::money(store, &id, &config.model));
        let known = self.provider.is_local() || limits::is_known(store, &id, &config.model);
        config.pictures |= self.note_seeing(&config.model);
        let job = designing::job(request, present);
        let run = match known {
            true => runner::start(job, config, key),
            false => runner::start_unpriced(job, config, key),
        };
        Ok(Making::new(run, self.provider.clone()))
    }

    /// Whether the list of the service in use says that a model sees
    /// pictures; that is kept, as the list is not always there.
    fn note_seeing(&mut self, model: &str) -> bool {
        let id = self.provider.id.clone();
        let Some(ModelList::Loaded(list)) = self.lists.get(&id) else {
            // For the next request.
            self.load_models(&id, false);
            return false;
        };
        let sees = list.iter().find(|m| m.id == model).and_then(|m| m.pictures);
        let sees = sees == Some(true);
        if let Err(e) = settings::set_sees(&mut self.setup.store, &id, model, sees) {
            self.setup.store_problem = Some(e);
        }
        sees
    }

    fn back_to_chat_if_ready(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A model that needs another switch says so first.
        let waits = self
            .model
            .as_deref()
            .is_some_and(|m| self.needs_sharing(&self.provider, m));
        if self.notice.is_some() && self.ready().is_ok() && !waits {
            self.notice = None;
            let _ = self
                .shell
                .update(cx, |shell, cx| shell.close_settings(window, cx));
            self.chat.update(cx, |chat, cx| chat.show_chat(window, cx));
        }
    }

    /// Starts reading a service's model list, unless it is loading, or
    /// loaded and `again` is false. A service that needs a key it does not
    /// have is not asked.
    fn load_models(&mut self, id: &str, again: bool) {
        let Some(provider) = self.service(id) else {
            return;
        };
        let load = match self.lists.get(id) {
            None | Some(ModelList::Failed(_)) => true,
            Some(ModelList::Loaded(_)) => again,
            Some(ModelList::Loading(_)) => false,
        };
        if !load || !self.has_key(&provider) {
            return;
        }
        let key = self
            .setup
            .keys
            .load(&provider)
            .ok()
            .flatten()
            .unwrap_or_else(|| ApiKey::new(""));
        let config = ed_ai_client::Config::for_provider(provider, "");
        self.lists.insert(
            id.to_owned(),
            ModelList::Loading(runner::fetch_models(config, key)),
        );
        self.polling_needed = true;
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

    /// Reads what arrived from requests and model lists. Returns whether to
    /// keep reading.
    fn poll(&mut self, cx: &mut Context<Self>) -> bool {
        let mut changed = false;
        let mut finished = false;
        let files = self.files.as_ref().and_then(WeakEntity::upgrade);
        let deck = self.deck.clone();
        let mut wanted = Vec::new();
        for kind in Kind::ALL.into_iter().chain([Kind::Pdf]) {
            loop {
                let slot = match kind {
                    Kind::Excel => &mut self.excel,
                    Kind::Word => &mut self.word,
                    Kind::Presentation => &mut self.slides,
                    Kind::Pdf => &mut self.pdf,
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
                    RunEvent::Done(mut done) => {
                        // The design a suggestion needs, before it is shown.
                        let mut lost = false;
                        if let Some(b) = done.brought.take() {
                            let taken = files.as_ref().is_some_and(|f| {
                                f.update(cx, |f, _| f.take_design(&b.from, b.file))
                            });
                            if taken {
                                deck.update(cx, |d, _| d.bring_media(b.media));
                            } else {
                                done.suggestions = Suggested::Slides(Suggestions::new());
                                lost = true;
                            }
                        }
                        finished = true;
                        slot.run = None;
                        let (provider, model) = slot
                            .target
                            .take()
                            .unwrap_or_else(|| (self.provider.clone(), String::new()));
                        let book = self.sheet.read(cx).book();
                        if let Some(result) = slot.convo.finish(*done, book, &provider) {
                            let used = settings::encode_used(&provider.id, &model);
                            let path = match kind {
                                Kind::Excel => self.sheet_path.as_deref(),
                                Kind::Word | Kind::Presentation | Kind::Pdf => None,
                            };
                            if let Err(e) = saved::save(
                                &mut self.setup.store,
                                &mut slot.convo,
                                result,
                                &used,
                                path,
                                saved::now_ms(),
                            ) {
                                self.setup.store_problem =
                                    Some(format!("The chat could not be saved: {e}"));
                            }
                        }
                        if lost {
                            slot.convo.note_error("The presentation changed meanwhile, so the new design does not fit it any more. Ask again.");
                        }
                    }
                    RunEvent::Pictures(wishes) => wanted.push((kind, wishes)),
                    RunEvent::Priced(model) => {
                        if let Some((provider, _)) = &slot.target {
                            limits::note_price(&mut self.setup.store, &provider.id, &model);
                        }
                    }
                    other => slot.convo.on_event(other),
                }
            }
        }
        for (kind, wishes) in wanted {
            self.want_pictures(kind, wishes, cx);
        }
        if finished {
            self.check_pages(cx);
        }
        // Seconds that are shown.
        let clocks = [&self.excel, &self.word, &self.slides, &self.pdf].map(|s| s.convo.clock());
        changed |= clocks != self.clocks;
        self.clocks = clocks;
        for list in self.lists.values_mut() {
            if let ModelList::Loading(rx) = list {
                match rx.try_recv() {
                    Ok(Ok(models)) => *list = ModelList::Loaded(models),
                    Ok(Err(e)) => *list = ModelList::Failed(e),
                    Err(TryRecvError::Empty) => {}
                    Err(TryRecvError::Disconnected) => {
                        *list = ModelList::Failed(Error::ConnectionLost)
                    }
                }
                changed |= !matches!(list, ModelList::Loading(_));
            }
        }
        changed |= self.companies.poll();
        changed |= self.poll_painting();
        if let Some(login) = &mut self.sign_in
            && login.is_waiting()
        {
            if let Some((service, key)) = login.poll() {
                self.sign_in = None;
                self.save_key(&service, &key);
                changed = true;
            } else {
                changed |= !login.is_waiting();
            }
        }
        if changed {
            self.refresh(cx);
        }
        let more = self.excel.run.is_some()
            || self.word.run.is_some()
            || self.slides.run.is_some()
            || self.pdf.run.is_some()
            || self
                .lists
                .values()
                .any(|l| matches!(l, ModelList::Loading(_)))
            || self.companies.is_reading()
            || self.painting.is_reading()
            || self.sign_in.as_ref().is_some_and(SigningIn::is_waiting);
        if !more {
            self.polling = false;
        }
        more
    }

    fn service_state(&self, provider: &Provider) -> ServiceState {
        if !self.has_key(provider) {
            return ServiceState::NeedsKey;
        }
        match self.lists.get(&provider.id) {
            Some(ModelList::Loading(_)) => ServiceState::Checking,
            Some(ModelList::Loaded(_)) => ServiceState::Ready,
            Some(ModelList::Failed(Error::NoConnection)) if provider.is_local() => {
                ServiceState::NotRunning
            }
            Some(ModelList::Failed(e)) => {
                ServiceState::Problem(settings::explain(e, provider).into())
            }
            // On this PC and not tried yet: whether it runs is not known.
            None if provider.is_local() => ServiceState::Unchecked,
            // A key is saved, or none is needed.
            None => ServiceState::Ready,
        }
    }

    fn detail(&self, provider: &Provider) -> ServiceDetail {
        let (test, models) = match self.lists.get(&provider.id) {
            None => (TestState::Idle, Models::NotLoaded),
            Some(ModelList::Loading(_)) => (TestState::Testing, Models::Loading),
            Some(ModelList::Failed(e)) => {
                let text = settings::explain(e, provider);
                (
                    TestState::Failed(text.clone().into()),
                    Models::Failed(text.into()),
                )
            }
            Some(ModelList::Loaded(list)) => (
                TestState::Passed(settings::connected(list, provider).into()),
                Models::Loaded(settings::model_rows(list)),
            ),
        };
        let test = if self.has_key(provider) {
            test
        } else {
            TestState::Failed(format!("Save the {} API key first.", provider.name).into())
        };
        // A preset's own address, not the practice mode's.
        let preset = Provider::by_id(&provider.id)
            .filter(|_| !provider.custom)
            .unwrap_or_else(|| provider.clone());
        let link = provider.key_page.clone().map(|url| {
            let text = if preset.is_local() {
                format!("Download {}", provider.name.trim_end_matches(" on this PC"))
            } else {
                "Get a key".to_owned()
            };
            (text.into(), url.into())
        });
        let sharing = settings::sharing_allowed(&self.setup.store);
        let selected = settings::model_for(&self.setup.store, &provider.id);
        ServiceDetail {
            id: provider.id.clone().into(),
            name: provider.name.clone().into(),
            address: provider.base_url.clone().into(),
            custom: provider.custom,
            key: self.keys.get(&provider.id).cloned().unwrap_or_default(),
            sign_in: match &self.sign_in {
                _ if !sign_in::offered(provider) => SignInState::NotOffered,
                Some(login) => login.state(&provider.id),
                None => SignInState::Offered,
            },
            key_optional: provider.key_need == KeyNeed::Optional,
            link,
            test,
            models,
            sharing: preset.privacy_routing.then_some(sharing),
            needs_sharing: selected
                .as_deref()
                .is_some_and(|m| self.needs_sharing(provider, m)),
            runners: selected.as_deref().and_then(|m| {
                let choice = runners::chosen(&self.setup.store, &provider.id, m);
                self.companies.view(provider, m, &choice)
            }),
            selected: selected.map(Into::into),
            privacy: preset.privacy_sentence_for(!sharing).into(),
        }
    }

    /// Shows the current state in the chat panel and the grid.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.show_on_page(cx);
        self.show_on_sheet(cx);
        self.show_on_slides(cx);
        if self.polling_needed {
            self.polling_needed = false;
            self.start_polling(cx);
        }
        let model = match &self.model {
            Some(m) => self.label(&self.provider, m),
            None => String::new(),
        };
        let switch: Vec<SwitchRow> = self
            .services
            .iter()
            .filter(|p| self.has_key(p))
            .filter_map(|p| {
                let model = settings::model_for(&self.setup.store, &p.id)?;
                Some(SwitchRow {
                    service: p.id.clone().into(),
                    label: self.label(p, &model).into(),
                    current: p.id == self.provider.id,
                })
            })
            .collect();
        let offer = match self.kind {
            Kind::Excel => self
                .offer
                .clone()
                .filter(|o| self.excel.convo.chat_id != Some(o.id)),
            Kind::Word | Kind::Presentation | Kind::Pdf => None,
        };
        let mut state = self.slot().convo.view(&model);
        for entry in &mut state.entries {
            if let Entry::Card(card) = entry {
                card.place = self.card_place(card.id, cx).into();
            }
        }
        state.offer = offer;
        state.rules = self.rules_state();
        let here = self.slot().web;
        state.web = web::state(&self.setup.store, &self.provider, here);
        let web = state.web.clone();
        state.switch = if switch.len() > 1 { switch } else { Vec::new() };
        let limit = limits::chosen(&self.setup.store);
        let settings = SettingsState {
            notice: self.notice.clone().map(Into::into),
            services: self
                .services
                .iter()
                .map(|p| ServiceRow {
                    id: p.id.clone().into(),
                    name: p.name.clone().into(),
                    state: self.service_state(p),
                    in_use: p.id == self.provider.id,
                })
                .collect(),
            open: self
                .open
                .as_deref()
                .and_then(|id| self.service(id))
                .map(|p| self.detail(&p)),
            problem: self
                .settings_error
                .clone()
                .or_else(|| self.setup.store_problem.clone())
                .map(Into::into),
            rules: rules::everywhere(&self.setup.store).into(),
            paint: self.paint_state(),
            web,
            limits: LimitsState {
                money: format!("{}", limit.money).into(),
                answer: limit.answer.to_string().into(),
                problem: self.limits_problem.clone().map(Into::into),
            },
        };
        self.show_pictures(cx);
        self.chat.update(cx, |chat, cx| {
            chat.set_state(state, cx);
        });
        self.ai.update(cx, |ai, cx| ai.set_state(settings, cx));
        // Without a second book the grid shows at least the new contents.
        let view = self.sheet.read(cx);
        let cells = match view.has_proposals() {
            true => Vec::new(),
            false => self.excel.convo.review.pending_cells(view.book()),
        };
        self.sheet
            .update(cx, |view, cx| view.set_pending(cells, cx));
    }
}
