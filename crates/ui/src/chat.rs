//! AI chat panel, laid out like the one in Visual Studio Code.
//!
//! The panel only shows what the app gives it ([`ChatState`],
//! [`SettingsState`], [`HistoryRow`]) and reports what the user does as
//! [`ChatEvent`]s; the conversation itself lives in the app.

use gpui::{
    App, ClickEvent, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    MouseButton, ScrollHandle, SharedString, Stateful, Window, div, prelude::*, px, rgb,
};

use crate::icons::icon;
use crate::prompt::{Prompt, Submitted};
use crate::theme;

const ACCEPTED: u32 = 0x107c41;
const ERROR: u32 = 0xc42b1c;
/// The colour of proposed values, as in the grid.
const PROPOSED: u32 = 0x6929c4;
const NOTICE: u32 = 0xfff4ce;
/// Most models listed at once; the search box narrows the rest.
const MAX_MODEL_ROWS: usize = 150;

/// One item in the conversation, oldest first.
#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    User(SharedString),
    Assistant(SharedString),
    /// A quiet line: cost, a shortened document, "Stopped."
    Note(SharedString),
    Error(SharedString),
    /// The model refused a request that offered it tools: it cannot edit
    /// files. Offers to choose another model.
    Refused(SharedString),
    Card(Card),
}

/// A suggested change to review.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub id: u64,
    /// What it does, such as "Set Sales!A1:B4".
    pub title: SharedString,
    pub rows: Vec<CardRow>,
    /// Changed places not listed in `rows`.
    pub more: usize,
    pub state: CardState,
    /// Why it cannot be accepted, or what happened when it was tried.
    pub message: Option<SharedString>,
}

/// One changed place, with its content before and after.
#[derive(Clone, Debug, PartialEq)]
pub struct CardRow {
    pub place: SharedString,
    pub old: SharedString,
    pub new: SharedString,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardState {
    /// The answer is still coming; it can be reviewed when it ends.
    Waiting,
    Pending,
    Accepted,
    Rejected,
    /// The sheet changed underneath it; it can only be dismissed.
    Outdated,
}

/// What the conversation view shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChatState {
    pub entries: Vec<Entry>,
    /// A request is running: Stop replaces Send.
    pub running: bool,
    /// What the running request does now, such as "Reading A1:D20".
    pub activity: Option<SharedString>,
    /// The last request failed and can be sent again.
    pub can_retry: bool,
    /// Cards that can be accepted now.
    pub pending: usize,
    /// The service and model in use, such as "OpenRouter · GPT-4o", shown
    /// under the prompt.
    pub model: SharedString,
    /// Services to switch to from that label, with the model each would use.
    pub switch: Vec<SwitchRow>,
    /// An earlier chat about the open file, offered while this chat is
    /// empty.
    pub offer: Option<ChatOffer>,
}

/// A saved chat about the open file.
#[derive(Clone, Debug, PartialEq)]
pub struct ChatOffer {
    pub id: i64,
    pub title: SharedString,
    pub when: SharedString,
}

/// A service offered in the model label's menu.
#[derive(Clone, Debug, PartialEq)]
pub struct SwitchRow {
    pub service: SharedString,
    /// Such as "Anthropic · Claude Sonnet".
    pub label: SharedString,
    pub current: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum KeyState {
    #[default]
    Missing,
    Saved,
    /// The service takes no key.
    NotUsed,
    /// The credential store failed; the message says how.
    Failed(SharedString),
}

/// How a service stands, as the settings list shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum ServiceState {
    #[default]
    Unchecked,
    Checking,
    Ready,
    NeedsKey,
    /// A service on this PC that does not answer.
    NotRunning,
    Problem(SharedString),
}

/// One service in the settings list.
#[derive(Clone, Debug, PartialEq)]
pub struct ServiceRow {
    pub id: SharedString,
    pub name: SharedString,
    pub state: ServiceState,
    /// Chat requests go here.
    pub in_use: bool,
}

/// The result of "Test connection".
#[derive(Clone, Debug, Default, PartialEq)]
pub enum TestState {
    #[default]
    Idle,
    Testing,
    Passed(SharedString),
    Failed(SharedString),
}

/// The service opened in the settings list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ServiceDetail {
    pub id: SharedString,
    pub name: SharedString,
    pub address: SharedString,
    /// Added by the user: name and address can be edited, and it removed.
    pub custom: bool,
    pub key: KeyState,
    /// The service works without a key; one is sent if saved.
    pub key_optional: bool,
    /// Such as ("Get a key", url) or ("Download Ollama", url).
    pub link: Option<(SharedString, SharedString)>,
    pub test: TestState,
    pub models: Models,
    pub selected: Option<SharedString>,
    /// Where document text goes with this service, in one sentence.
    pub privacy: SharedString,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Models {
    #[default]
    NotLoaded,
    Loading,
    Failed(SharedString),
    Loaded(Vec<ModelRow>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct ModelRow {
    pub id: SharedString,
    pub name: SharedString,
    /// Such as "$2.50 in, $10 out per million tokens"; empty when unknown.
    pub price: SharedString,
    pub free: bool,
    /// Whether the model can use tools, when the service says.
    pub tools: Option<bool>,
}

/// What the settings view shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SettingsState {
    /// Why the view was opened, such as a message that needs a key.
    pub notice: Option<SharedString>,
    pub services: Vec<ServiceRow>,
    /// The service whose details are shown.
    pub open: Option<ServiceDetail>,
    /// Settings could not be saved or read.
    pub problem: Option<SharedString>,
}

/// A saved chat in the history list.
#[derive(Clone, Debug, PartialEq)]
pub struct HistoryRow {
    pub id: i64,
    pub title: SharedString,
    pub when: SharedString,
    /// The chat shown now.
    pub current: bool,
}

/// What the user did in the panel. Not `Debug`: keys are secret.
pub enum ChatEvent {
    Send(String),
    Stop,
    Retry,
    NewChat,
    Close,
    OpenSettings,
    /// Show this service's details in settings.
    OpenService(String),
    SaveKey {
        service: String,
        key: String,
    },
    RemoveKey(String),
    ChooseModel {
        service: String,
        model: String,
    },
    /// List the service's models, saying what is wrong if that fails.
    TestService(String),
    AddService {
        name: String,
        address: String,
        key: Option<String>,
    },
    EditService {
        id: String,
        name: String,
        address: String,
    },
    RemoveService(String),
    /// Use this service, with the model chosen for it.
    Switch(String),
    OpenHistory,
    OpenChat(i64),
    DeleteChat(i64),
    Accept(u64),
    Reject(u64),
    AcceptAll,
    RejectAll,
    /// The card was clicked: show its cells.
    ShowCard(u64),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Chat,
    Settings,
    History,
}

pub struct Chat {
    prompt: Entity<Prompt>,
    key: Entity<Prompt>,
    search: Entity<Prompt>,
    /// A custom service's name and address, being added or edited.
    name: Entity<Prompt>,
    address: Entity<Prompt>,
    /// The key of a service being added.
    new_key: Entity<Prompt>,
    /// The form to add a service is open.
    adding: bool,
    /// Name and address of a service whose key is being read from
    /// `new_key`.
    pending_add: Option<(String, String)>,
    /// The service whose name and address the edit fields hold.
    editing: Option<SharedString>,
    /// The model label's menu is open.
    switching: bool,
    mode: Mode,
    state: ChatState,
    settings: SettingsState,
    history: Vec<HistoryRow>,
    /// The key field is open although a key is saved.
    replacing: bool,
    /// Shown as the attached context, such as `Document1`.
    document: SharedString,
    /// The AI can suggest changes to this document.
    can_edit: bool,
    suggestions: [&'static str; 3],
    scroll: ScrollHandle,
}

impl EventEmitter<ChatEvent> for Chat {}

impl Focusable for Chat {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self.mode {
            Mode::Settings if self.key_field_open() => self.key.focus_handle(cx),
            _ => self.prompt.focus_handle(cx),
        }
    }
}

impl Chat {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let prompt = cx.new(|cx| Prompt::new("Ask AI about this file...", cx));
        cx.subscribe(&prompt, |_, _, Submitted(text), cx| {
            cx.emit(ChatEvent::Send(text.clone()));
        })
        .detach();
        cx.observe(&prompt, |_, _, cx| cx.notify()).detach();
        let key = cx.new(|cx| Prompt::masked("Paste the API key", cx));
        cx.subscribe(&key, |this, _, Submitted(text), cx| {
            this.replacing = false;
            if let Some(open) = &this.settings.open {
                cx.emit(ChatEvent::SaveKey {
                    service: open.id.to_string(),
                    key: text.clone(),
                });
            }
        })
        .detach();
        cx.observe(&key, |_, _, cx| cx.notify()).detach();
        let search = cx.new(|cx| Prompt::search("Search models", cx));
        cx.observe(&search, |_, _, cx| cx.notify()).detach();
        let name = cx.new(|cx| Prompt::search("Name, such as Office server", cx));
        cx.observe(&name, |_, _, cx| cx.notify()).detach();
        let address = cx.new(|cx| Prompt::search("https://ai.example.com/v1", cx));
        cx.observe(&address, |_, _, cx| cx.notify()).detach();
        let new_key = cx.new(|cx| Prompt::masked("API key, if it needs one", cx));
        cx.subscribe(&new_key, |this, _, Submitted(text), cx| {
            if let Some((name, address)) = this.pending_add.take() {
                this.finish_add(name, address, Some(text.clone()), cx);
            }
        })
        .detach();
        cx.observe(&new_key, |_, _, cx| cx.notify()).detach();
        Self {
            prompt,
            key,
            search,
            name,
            address,
            new_key,
            adding: false,
            pending_add: None,
            editing: None,
            switching: false,
            mode: Mode::Chat,
            state: ChatState::default(),
            settings: SettingsState::default(),
            history: Vec::new(),
            replacing: false,
            document: "".into(),
            can_edit: false,
            suggestions: [""; 3],
            scroll: ScrollHandle::new(),
        }
    }

    /// Send a request as if the user had typed it here.
    pub fn send(&mut self, text: &str, cx: &mut Context<Self>) {
        self.prompt.update(cx, |p, cx| {
            p.set_text(text, cx);
            p.submit(cx);
        });
    }

    /// Starts a new chat, as the + button does.
    pub fn new_chat(&mut self, cx: &mut Context<Self>) {
        self.mode = Mode::Chat;
        cx.emit(ChatEvent::NewChat);
        cx.notify();
    }

    /// Puts text back in the prompt, such as a message that could not be
    /// sent yet.
    pub fn set_prompt_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.prompt.update(cx, |p, cx| p.set_text(text, cx));
    }

    /// Follows new content when the conversation is scrolled to its end.
    pub fn set_state(&mut self, state: ChatState, cx: &mut Context<Self>) {
        if self.state != state {
            let (offset, max) = (self.scroll.offset().y, self.scroll.max_offset().y);
            let at_end = -offset >= max - px(48.);
            let sent = state.entries.len() > self.state.entries.len()
                && matches!(state.entries.last(), Some(Entry::User(_)));
            if at_end || sent {
                self.scroll.scroll_to_bottom();
            }
            self.state = state;
            cx.notify();
        }
    }

    pub fn set_settings(&mut self, settings: SettingsState, cx: &mut Context<Self>) {
        if self.settings != settings {
            let key = |s: &SettingsState| s.open.as_ref().map(|o| (o.id.clone(), o.key.clone()));
            if key(&settings) != key(&self.settings) {
                self.replacing = false;
            }
            let open = settings.open.as_ref().filter(|o| o.custom);
            let editing = open.map(|o| o.id.clone());
            if editing != self.editing {
                if let Some(open) = open {
                    let (name, address) = (open.name.clone(), open.address.clone());
                    self.name.update(cx, |p, cx| p.set_text(&name, cx));
                    self.address.update(cx, |p, cx| p.set_text(&address, cx));
                }
                self.editing = editing;
            }
            self.settings = settings;
            cx.notify();
        }
    }

    pub fn set_history(&mut self, rows: Vec<HistoryRow>, cx: &mut Context<Self>) {
        self.history = rows;
        cx.notify();
    }

    pub fn show_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.mode = Mode::Settings;
        if self.key_field_open() {
            window.focus(&self.key.focus_handle(cx), cx);
        }
        cx.notify();
    }

    pub fn in_settings(&self) -> bool {
        self.mode == Mode::Settings
    }

    /// Back to the conversation, leaving the keyboard where it is.
    pub fn leave_settings(&mut self, cx: &mut Context<Self>) {
        if self.in_settings() {
            self.mode = Mode::Chat;
            cx.notify();
        }
    }

    pub fn show_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.mode = Mode::Chat;
        window.focus(&self.prompt.focus_handle(cx), cx);
        cx.notify();
    }

    pub fn set_document(
        &mut self,
        name: impl Into<SharedString>,
        suggestions: [&'static str; 3],
        can_edit: bool,
        cx: &mut Context<Self>,
    ) {
        self.document = name.into();
        self.suggestions = suggestions;
        self.can_edit = can_edit;
        cx.notify();
    }

    fn key_field_open(&self) -> bool {
        match &self.settings.open {
            Some(open) => match open.key {
                KeyState::Saved => self.replacing,
                KeyState::NotUsed => false,
                _ => true,
            },
            None => false,
        }
    }

    /// The add form's Add button.
    fn add_service(&mut self, cx: &mut Context<Self>) {
        let name = self.name.read(cx).text().trim().to_owned();
        let address = self.address.read(cx).text().trim().to_owned();
        if self.new_key.read(cx).is_empty() {
            self.finish_add(name, address, None, cx);
        } else {
            // A masked box gives its text only by submitting it.
            self.pending_add = Some((name, address));
            self.new_key.update(cx, |p, cx| p.submit(cx));
        }
    }

    fn finish_add(
        &mut self,
        name: String,
        address: String,
        key: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.adding = false;
        self.editing = None;
        cx.emit(ChatEvent::AddService { name, address, key });
        cx.notify();
    }

    fn open_add_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.adding = true;
        self.editing = None;
        self.name.update(cx, |p, cx| p.set_text("", cx));
        self.address.update(cx, |p, cx| p.set_text("", cx));
        self.new_key.update(cx, |p, cx| p.set_text("", cx));
        window.focus(&self.name.focus_handle(cx), cx);
        cx.notify();
    }

    fn welcome(&self, cx: &mut Context<Self>) -> Div {
        let (title, detail) = if self.can_edit {
            (
                "Ask about this file",
                "AI suggests changes. You accept or reject each one.",
            )
        } else {
            (
                "Ask about this document",
                "AI answers questions about the text. It cannot change the document yet.",
            )
        };
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap_2()
            .pt(px(72.))
            .child(icon("sparkles", 30., theme::FOCUS))
            .child(div().text_size(px(17.)).child(title))
            .child(
                div()
                    .text_color(rgb(theme::MUTED))
                    .text_center()
                    .child(detail),
            )
            .child(div().h_2())
            .children(self.suggestions.iter().enumerate().map(|(i, text)| {
                let text = *text;
                div()
                    .id(("suggestion", i))
                    .px_3()
                    .py_1()
                    .border_1()
                    .border_color(rgb(theme::BORDER))
                    .rounded_md()
                    .bg(rgb(theme::SURFACE))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(theme::HOVER)))
                    .child(text)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.prompt.update(cx, |p, cx| p.set_text(text, cx));
                        window.focus(&this.prompt.focus_handle(cx), cx);
                    }))
            }))
    }

    fn entry(&self, index: usize, entry: &Entry, cx: &mut Context<Self>) -> Div {
        match entry {
            Entry::User(text) => author("You", "message-square").child(
                div()
                    .p_2()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(theme::BORDER))
                    .bg(rgb(theme::SURFACE))
                    .child(text.clone()),
            ),
            Entry::Assistant(text) => author("Nexis AI", "sparkles").child(text.clone()),
            Entry::Note(text) => div()
                .text_size(px(12.))
                .text_color(rgb(theme::MUTED))
                .child(text.clone()),
            Entry::Error(text) => {
                let last = index + 1 == self.state.entries.len();
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .p_2()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(ERROR))
                    .text_color(rgb(ERROR))
                    .child(text.clone())
                    .when(last && self.state.can_retry && !self.state.running, |d| {
                        d.child(
                            div().flex().child(
                                small_button("retry", "Try again", true)
                                    .child(icon("rotate-ccw", 12., theme::TEXT))
                                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::Retry))),
                            ),
                        )
                    })
            }
            Entry::Refused(text) => div()
                .flex()
                .flex_col()
                .gap_1()
                .p_2()
                .rounded_md()
                .border_1()
                .border_color(rgb(ERROR))
                .text_color(rgb(ERROR))
                .child(text.clone())
                .child(div().flex().child(
                    small_button(("pick-model", index), "Choose another model", true).on_click(
                        cx.listener(|this, _, window, cx| this.open_settings(window, cx)),
                    ),
                )),
            Entry::Card(card) => self.card(card, cx),
        }
    }

    fn card(&self, card: &Card, cx: &mut Context<Self>) -> Div {
        let id = card.id;
        let rows = card.rows.iter().map(|row| {
            div()
                .flex()
                .gap_2()
                .text_size(px(12.))
                .child(
                    div()
                        .w(px(64.))
                        .flex_none()
                        .truncate()
                        .text_color(rgb(theme::MUTED))
                        .child(row.place.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(rgb(theme::MUTED))
                        .child(row.old.clone()),
                )
                .child("\u{2192}")
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(rgb(PROPOSED))
                        .child(row.new.clone()),
                )
        });
        let footer = match card.state {
            CardState::Waiting => div()
                .text_size(px(12.))
                .text_color(rgb(theme::MUTED))
                .child("Ready to review when the answer is finished."),
            CardState::Pending => div()
                .flex()
                .gap_2()
                .child(
                    small_button(("accept", id), "Accept", true).on_click(cx.listener(
                        move |_, _, _, cx| {
                            cx.stop_propagation();
                            cx.emit(ChatEvent::Accept(id));
                        },
                    )),
                )
                .child(
                    small_button(("reject", id), "Reject", false).on_click(cx.listener(
                        move |_, _, _, cx| {
                            cx.stop_propagation();
                            cx.emit(ChatEvent::Reject(id));
                        },
                    )),
                ),
            CardState::Accepted => div()
                .flex()
                .items_center()
                .gap_1()
                .text_size(px(12.))
                .text_color(rgb(ACCEPTED))
                .child(icon("check", 12., ACCEPTED))
                .child("Accepted"),
            CardState::Rejected => div()
                .text_size(px(12.))
                .text_color(rgb(theme::MUTED))
                .child("Rejected"),
            CardState::Outdated => div().flex().items_center().gap_2().child(
                small_button(("dismiss", id), "Dismiss", false).on_click(cx.listener(
                    move |_, _, _, cx| {
                        cx.stop_propagation();
                        cx.emit(ChatEvent::Reject(id));
                    },
                )),
            ),
        };
        let open = matches!(card.state, CardState::Pending | CardState::Waiting);
        div().child(
            div()
                .id(("card", id))
                .flex()
                .flex_col()
                .gap_1()
                .p_2()
                .rounded_md()
                .border_1()
                .border_color(rgb(if open { PROPOSED } else { theme::BORDER }))
                .bg(rgb(theme::SURFACE))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(0xfbf8ff)))
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(ChatEvent::ShowCard(id))))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(icon("table", 14., PROPOSED))
                        .child(card.title.clone()),
                )
                .children(rows)
                .when(card.more > 0, |d| {
                    d.child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(theme::MUTED))
                            .child(format!("and {} more", card.more)),
                    )
                })
                .when_some(card.message.clone(), |d, message| {
                    d.child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(if card.state == CardState::Outdated {
                                theme::MUTED
                            } else {
                                ERROR
                            }))
                            .child(message),
                    )
                })
                .child(footer),
        )
    }

    fn conversation(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let state = &self.state;
        div()
            .id("messages")
            .track_scroll(&self.scroll)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_4()
            .py_3()
            .flex()
            .flex_col()
            .gap_4()
            .when(state.entries.is_empty(), |d| {
                d.children(state.offer.clone().map(|offer| {
                    let id = offer.id;
                    div()
                        .id("chat-offer")
                        .flex()
                        .flex_col()
                        .gap_1()
                        .p_3()
                        .rounded_lg()
                        .border_1()
                        .border_color(rgb(theme::BORDER))
                        .bg(rgb(theme::SURFACE))
                        .cursor_pointer()
                        .hover(|s| s.border_color(rgb(theme::FOCUS)))
                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(ChatEvent::OpenChat(id))))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(icon("history", 14., theme::FOCUS))
                                .child("Continue your last chat about this file"),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(rgb(theme::MUTED))
                                .child(format!("{}  ·  {}", offer.title, offer.when)),
                        )
                }))
                .child(self.welcome(cx))
            })
            .children(
                state
                    .entries
                    .iter()
                    .enumerate()
                    .map(|(i, e)| self.entry(i, e, cx))
                    .collect::<Vec<_>>(),
            )
            .when(state.running, |d| {
                let activity = state.activity.clone().unwrap_or("Thinking".into());
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_size(px(12.))
                        .text_color(rgb(theme::MUTED))
                        .child(icon("sparkles", 12., theme::FOCUS))
                        .child(format!("{activity}\u{2026}")),
                )
            })
    }

    fn review_bar(&self, cx: &mut Context<Self>) -> Option<Div> {
        let n = self.state.pending;
        if n == 0 || self.state.running {
            return None;
        }
        let label = if n == 1 {
            "1 suggestion to review".to_owned()
        } else {
            format!("{n} suggestions to review")
        };
        Some(
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_between()
                .mx_3()
                .mt_2()
                .text_size(px(12.))
                .child(label)
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            small_button("accept-all", "Accept all", true)
                                .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::AcceptAll))),
                        )
                        .child(
                            small_button("reject-all", "Reject all", false)
                                .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::RejectAll))),
                        ),
                ),
        )
    }

    fn composer(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let focused = self.prompt.focus_handle(cx).is_focused(window);
        let running = self.state.running;
        let can_send = !running && !self.prompt.read(cx).is_empty();
        let attached = div()
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .border_1()
            .border_color(rgb(theme::BORDER))
            .rounded_md()
            .text_size(px(12.))
            .child(icon("paperclip", 12., theme::MUTED))
            .child(self.document.clone());
        let send = if running {
            div()
                .id("stop")
                .flex()
                .items_center()
                .gap_1()
                .px_2()
                .py_0p5()
                .rounded_md()
                .border_1()
                .border_color(rgb(theme::BORDER))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(theme::HOVER)))
                .text_color(rgb(theme::TEXT))
                .child(icon("square", 12., theme::TEXT))
                .child("Stop")
                .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::Stop)))
        } else {
            div()
                .id("send")
                .p_1()
                .rounded_md()
                .when(can_send, |d| {
                    d.bg(rgb(theme::FOCUS)).cursor_pointer().on_click(
                        cx.listener(|this, _, _, cx| this.prompt.update(cx, |p, cx| p.submit(cx))),
                    )
                })
                .child(icon(
                    "send-horizontal",
                    16.,
                    if can_send {
                        theme::SURFACE
                    } else {
                        theme::MUTED
                    },
                ))
        };
        let model = div()
            .id("model")
            .flex()
            .items_center()
            .gap_1()
            .min_w_0()
            .cursor_pointer()
            .hover(|s| s.text_color(rgb(theme::TEXT)))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .child(if self.state.model.is_empty() {
                        SharedString::from("Choose a model")
                    } else {
                        self.state.model.clone()
                    }),
            )
            .child(icon("chevron-down", 12., theme::MUTED))
            .on_click(cx.listener(|this, _, window, cx| {
                if this.state.switch.is_empty() {
                    this.open_settings(window, cx);
                } else {
                    this.switching = !this.switching;
                    cx.notify();
                }
            }));
        div()
            .m_3()
            .p_2()
            .flex()
            .flex_none()
            .flex_col()
            .gap_2()
            .rounded_lg()
            .border_1()
            .border_color(rgb(if focused { theme::FOCUS } else { theme::BORDER }))
            .bg(rgb(theme::SURFACE))
            .when(self.switching, |d| d.child(self.switch_menu(cx)))
            .child(div().flex().child(attached))
            .child(self.prompt.clone())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .text_size(px(12.))
                    .text_color(rgb(theme::MUTED))
                    .child(model)
                    .child(send),
            )
    }

    /// The model label's menu: each service that can be used, and a way to
    /// settings.
    fn switch_menu(&self, cx: &mut Context<Self>) -> Div {
        let row = |id: gpui::ElementId, label: SharedString, current: bool| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .rounded_md()
                .cursor_pointer()
                .hover(|s| s.bg(rgb(theme::HOVER)))
                .child(div().flex_1().min_w_0().truncate().child(label))
                .when(current, |d| d.child(icon("check", 12., theme::FOCUS)))
        };
        div()
            .flex()
            .flex_col()
            .pb_1()
            .border_b_1()
            .border_color(rgb(theme::BORDER))
            .text_size(px(12.))
            .children(self.state.switch.iter().enumerate().map(|(i, s)| {
                let service = s.service.to_string();
                row(("switch", i).into(), s.label.clone(), s.current).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.switching = false;
                        cx.emit(ChatEvent::Switch(service.clone()));
                        cx.notify();
                    },
                ))
            }))
            .child(
                row(
                    "switch-settings".into(),
                    "Services and models\u{2026}".into(),
                    false,
                )
                .text_color(rgb(theme::MUTED))
                .on_click(cx.listener(|this, _, window, cx| this.open_settings(window, cx))),
            )
    }

    /// Opens settings as the gear button does.
    pub fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.switching = false;
        self.show_settings(window, cx);
        cx.emit(ChatEvent::OpenSettings);
    }

    fn settings_view(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let s = &self.settings;
        div()
            .id("settings")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_4()
            .py_3()
            .flex()
            .flex_col()
            .gap_3()
            .when_some(s.notice.clone(), |d, notice| {
                d.child(
                    div()
                        .p_2()
                        .rounded_md()
                        .bg(rgb(NOTICE))
                        .border_1()
                        .border_color(rgb(theme::WARN_BORDER))
                        .child(notice),
                )
            })
            .when_some(s.problem.clone(), |d, problem| {
                d.child(div().text_color(rgb(ERROR)).child(problem))
            })
            .child(heading("AI service"))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .children(s.services.iter().enumerate().map(|(i, row)| {
                        let open = s.open.as_ref().is_some_and(|o| o.id == row.id);
                        self.service_row(i, row, open, cx)
                    })),
            )
            .when_some(s.open.as_ref().filter(|_| !self.adding), |d, open| {
                d.child(self.service_detail(open, cx))
            })
            .child(if self.adding {
                self.add_form(cx)
            } else {
                div().flex().child(
                    small_button("add-service", "Add a service", false)
                        .child(icon("plus", 12., theme::TEXT))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.open_add_form(window, cx)),
                        ),
                )
            })
    }

    fn service_row(
        &self,
        i: usize,
        row: &ServiceRow,
        open: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (state, color) = match &row.state {
            ServiceState::Unchecked => (SharedString::from(""), theme::MUTED),
            ServiceState::Checking => ("Checking\u{2026}".into(), theme::MUTED),
            ServiceState::Ready => ("Ready".into(), ACCEPTED),
            ServiceState::NeedsKey => ("Needs a key".into(), theme::MUTED),
            ServiceState::NotRunning => ("Not running".into(), ERROR),
            ServiceState::Problem(_) => ("Problem".into(), ERROR),
        };
        let id = row.id.to_string();
        div()
            .id(("service", i))
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .rounded_md()
            .cursor_pointer()
            .when(open, |d| d.bg(rgb(0xe5f1fb)))
            .hover(|s| s.bg(rgb(theme::HOVER)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.adding = false;
                this.replacing = false;
                cx.emit(ChatEvent::OpenService(id.clone()));
            }))
            .child(div().flex_1().min_w_0().truncate().child(row.name.clone()))
            .when(row.in_use, |d| {
                d.child(
                    div()
                        .flex_none()
                        .px_1()
                        .rounded_sm()
                        .bg(rgb(0xe5f1fb))
                        .text_size(px(11.))
                        .text_color(rgb(theme::FOCUS))
                        .child("In use"),
                )
            })
            .child(
                div()
                    .flex_none()
                    .text_size(px(11.))
                    .text_color(rgb(color))
                    .child(state),
            )
    }

    fn key_section(&self, open: &ServiceDetail, cx: &mut Context<Self>) -> Div {
        let key_field =
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(field(self.key.clone()))
                .child(small_button("save-key", "Save", true).on_click(
                    cx.listener(|this, _, _, cx| this.key.update(cx, |k, cx| k.submit(cx))),
                ))
                .when(self.replacing, |d| {
                    d.child(
                        small_button("cancel-key", "Cancel", false).on_click(cx.listener(
                            |this, _, window, cx| {
                                this.replacing = false;
                                this.key.update(cx, |k, cx| k.set_text("", cx));
                                window.focus(&this.prompt.focus_handle(cx), cx);
                                cx.notify();
                            },
                        )),
                    )
                });
        let service = open.id.to_string();
        let state = match &open.key {
            KeyState::Saved if !self.replacing => div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .items_center()
                        .gap_1()
                        .text_color(rgb(ACCEPTED))
                        .child(icon("check", 14., ACCEPTED))
                        .child("Saved"),
                )
                .child(
                    small_button("replace-key", "Replace", false).on_click(cx.listener(
                        |this, _, window, cx| {
                            this.replacing = true;
                            window.focus(&this.key.focus_handle(cx), cx);
                            cx.notify();
                        },
                    )),
                )
                .child(small_button("remove-key", "Remove", false).on_click(
                    cx.listener(move |_, _, _, cx| cx.emit(ChatEvent::RemoveKey(service.clone()))),
                )),
            KeyState::Failed(message) => div()
                .flex()
                .flex_col()
                .gap_1()
                .child(key_field)
                .child(div().text_color(rgb(ERROR)).child(message.clone())),
            _ => key_field,
        };
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(label(if open.key_optional {
                "API key (optional)"
            } else {
                "API key"
            }))
            .child(state)
            .child(muted(
                "Kept in the Windows Credential Manager, sent only to this service's address, and never shown again.",
            ))
    }

    fn service_detail(&self, open: &ServiceDetail, cx: &mut Context<Self>) -> Div {
        let query = self.search.read(cx).text().trim().to_lowercase();
        let service = open.id.to_string();
        let models = match &open.models {
            Models::NotLoaded => muted("Test the connection to list the models."),
            Models::Loading => muted("Loading models\u{2026}"),
            Models::Failed(_) => div(),
            Models::Loaded(rows) => {
                let matching: Vec<&ModelRow> = rows
                    .iter()
                    .filter(|m| {
                        query.is_empty()
                            || m.name.to_lowercase().contains(&query)
                            || m.id.to_lowercase().contains(&query)
                    })
                    .collect();
                let shown = matching.len().min(MAX_MODEL_ROWS);
                let unknown_tools = rows.iter().any(|m| m.tools.is_none());
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .when(unknown_tools, |d| {
                        d.child(muted(
                            "This service does not say which models can use tools. You can pick any model; one that cannot use tools can answer questions but not edit files.",
                        ))
                    })
                    .when(rows.is_empty(), |d| {
                        d.child(muted("The service lists no models."))
                    })
                    .when(matching.is_empty() && !rows.is_empty(), |d| {
                        d.child(muted("No model matches."))
                    })
                    .children(
                        matching[..shown]
                            .iter()
                            .enumerate()
                            .map(|(i, m)| self.model_row(i, &service, m, cx))
                            .collect::<Vec<_>>(),
                    )
                    .when(matching.len() > shown, |d| {
                        d.child(muted(format!(
                            "{} more. Type to narrow the list.",
                            matching.len() - shown
                        )))
                    })
            }
        };
        let test_service = open.id.to_string();
        let test = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().flex().child(
                small_button("test-service", "Test connection", false).on_click(cx.listener(
                    move |_, _, _, cx| cx.emit(ChatEvent::TestService(test_service.clone())),
                )),
            ))
            .child(match &open.test {
                TestState::Idle => div(),
                TestState::Testing => muted("Connecting\u{2026}"),
                TestState::Passed(text) => div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_size(px(12.))
                    .text_color(rgb(ACCEPTED))
                    .child(icon("check", 12., ACCEPTED))
                    .child(text.clone()),
                TestState::Failed(text) => div()
                    .text_size(px(12.))
                    .text_color(rgb(ERROR))
                    .child(text.clone()),
            });
        div()
            .flex()
            .flex_col()
            .gap_3()
            .pt_3()
            .border_t_1()
            .border_color(rgb(theme::BORDER))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(heading_text(open.name.clone()))
                    .when(!open.custom, |d| d.child(muted(open.address.clone()))),
            )
            .when(open.custom, |d| d.child(self.edit_form(open, cx)))
            .when(open.key != KeyState::NotUsed, |d| {
                d.child(self.key_section(open, cx))
            })
            .when_some(open.link.clone(), |d, (text, url)| {
                d.child(
                    div().flex().child(
                        div()
                            .id("service-link")
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_size(px(12.))
                            .text_color(rgb(theme::FOCUS))
                            .cursor_pointer()
                            .hover(|s| s.underline())
                            .child(text)
                            .child(icon("external-link", 12., theme::FOCUS))
                            .on_click(move |_, _, cx| cx.open_url(&url)),
                    ),
                )
            })
            .child(test)
            .child(label("Model"))
            .child(
                div()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(theme::BORDER))
                    .bg(rgb(theme::SURFACE))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(icon("search", 14., theme::MUTED))
                    .child(div().flex_1().min_w_0().child(self.search.clone())),
            )
            .child(models)
            .child(muted(open.privacy.clone()))
    }

    /// Name and address of a custom service, and removing it.
    fn edit_form(&self, open: &ServiceDetail, cx: &mut Context<Self>) -> Div {
        let id = open.id.to_string();
        let remove_id = id.clone();
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(label("Name"))
            .child(field(self.name.clone()))
            .child(label("Address"))
            .child(field(self.address.clone()))
            .child(muted(
                "The address of a server that speaks the OpenAI chat completions format, such as https://ai.example.com/v1. Plain http:// only for this PC.",
            ))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .pt_1()
                    .child(small_button("save-service", "Save changes", true).on_click(
                        cx.listener(move |this, _, _, cx| {
                            cx.emit(ChatEvent::EditService {
                                id: id.clone(),
                                name: this.name.read(cx).text().trim().to_owned(),
                                address: this.address.read(cx).text().trim().to_owned(),
                            })
                        }),
                    ))
                    .child(
                        small_button("remove-service", "Remove service", false).on_click(
                            cx.listener(move |_, _, _, cx| {
                                cx.emit(ChatEvent::RemoveService(remove_id.clone()))
                            }),
                        ),
                    ),
            )
    }

    fn add_form(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .rounded_md()
            .border_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::SURFACE))
            .child(heading("Add a service"))
            .child(muted(
                "Any server that speaks the OpenAI chat completions format.",
            ))
            .child(label("Name"))
            .child(field(self.name.clone()))
            .child(label("Address"))
            .child(field(self.address.clone()))
            .child(label("API key (optional)"))
            .child(field(self.new_key.clone()))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .pt_1()
                    .child(
                        small_button("add-confirm", "Add", true)
                            .on_click(cx.listener(|this, _, _, cx| this.add_service(cx))),
                    )
                    .child(
                        small_button("add-cancel", "Cancel", false).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.adding = false;
                                this.editing = None;
                                this.new_key.update(cx, |p, cx| p.set_text("", cx));
                                cx.notify();
                            },
                        )),
                    ),
            )
    }

    fn model_row(
        &self,
        i: usize,
        service: &str,
        m: &ModelRow,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let chosen = self
            .settings
            .open
            .as_ref()
            .is_some_and(|o| o.selected.as_ref() == Some(&m.id));
        let id = m.id.to_string();
        let service = service.to_owned();
        div()
            .id(("model-row", i))
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .rounded_md()
            .cursor_pointer()
            .when(chosen, |d| {
                d.bg(rgb(0xe5f1fb))
                    .border_1()
                    .border_color(rgb(theme::FOCUS))
            })
            .hover(|s| s.bg(rgb(theme::HOVER)))
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(ChatEvent::ChooseModel {
                    service: service.clone(),
                    model: id.clone(),
                })
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().child(m.name.clone()))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(11.))
                            .text_color(rgb(theme::MUTED))
                            .child(if m.price.is_empty() {
                                m.id.clone()
                            } else {
                                format!("{} \u{b7} {}", m.id, m.price).into()
                            }),
                    ),
            )
            .when(m.free, |d| {
                d.child(
                    div()
                        .flex_none()
                        .px_1()
                        .rounded_sm()
                        .bg(rgb(0xdff6dd))
                        .text_size(px(11.))
                        .text_color(rgb(ACCEPTED))
                        .child("Free"),
                )
            })
            .when(chosen, |d| d.child(icon("check", 14., theme::FOCUS)))
    }

    fn history_view(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        div()
            .id("history")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_2()
            .py_2()
            .flex()
            .flex_col()
            .gap_0p5()
            .when(self.history.is_empty(), |d| {
                d.child(div().p_2().child(muted("No saved chats yet.")))
            })
            .children(self.history.iter().map(|row| {
                let id = row.id;
                div()
                    .id(("chat", row.id as u64))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .cursor_pointer()
                    .when(row.current, |d| d.bg(rgb(0xe5f1fb)))
                    .hover(|s| s.bg(rgb(theme::HOVER)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.show_chat(window, cx);
                        cx.emit(ChatEvent::OpenChat(id));
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().child(row.title.clone()))
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(theme::MUTED))
                                    .child(row.when.clone()),
                            ),
                    )
                    .child(
                        header_button(("delete-chat", row.id as u64), "trash-2").on_click(
                            cx.listener(move |_, _, _, cx| {
                                cx.stop_propagation();
                                cx.emit(ChatEvent::DeleteChat(id));
                            }),
                        ),
                    )
            }))
    }
}

fn author(name: &'static str, image: &str) -> Div {
    div().flex().flex_col().gap_1().child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .font_weight(FontWeight::SEMIBOLD)
            .child(icon(image, 14., theme::FOCUS))
            .child(name),
    )
}

fn heading(text: &'static str) -> Div {
    heading_text(text.into())
}

fn heading_text(text: SharedString) -> Div {
    div().font_weight(FontWeight::SEMIBOLD).child(text)
}

/// A small label above a field.
fn label(text: &'static str) -> Div {
    div()
        .text_size(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text)
}

/// A one-line text box.
fn field(prompt: Entity<Prompt>) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .px_2()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(rgb(theme::BORDER))
        .bg(rgb(theme::SURFACE))
        .child(prompt)
}

fn muted(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.))
        .text_color(rgb(theme::MUTED))
        .child(text.into())
}

fn small_button(
    id: impl Into<gpui::ElementId>,
    label: &'static str,
    primary: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap_1()
        .px_2()
        .py_0p5()
        .rounded_md()
        .border_1()
        .text_size(px(12.))
        .cursor_pointer()
        .map(|d| {
            if primary {
                d.bg(rgb(theme::FOCUS))
                    .border_color(rgb(theme::FOCUS))
                    .text_color(rgb(theme::SURFACE))
                    .hover(|s| s.opacity(0.9))
            } else {
                d.bg(rgb(theme::SURFACE))
                    .border_color(rgb(theme::BORDER))
                    .text_color(rgb(theme::TEXT))
                    .hover(|s| s.bg(rgb(theme::HOVER)))
            }
        })
        // Buttons leave the keyboard focus where it was.
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .child(label)
}

fn header_button(id: impl Into<gpui::ElementId>, name: &str) -> Stateful<Div> {
    div()
        .id(id)
        .p_1()
        .rounded_md()
        .cursor_pointer()
        .hover(|s| s.bg(rgb(theme::HOVER)))
        .child(icon(name, 16., theme::TEXT))
}

impl Render for Chat {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = match self.mode {
            Mode::Chat => "CHAT",
            Mode::Settings => "SETTINGS",
            Mode::History => "HISTORY",
        };
        let back = header_button("back", "arrow-left")
            .on_click(cx.listener(|this, _, window, cx| this.show_chat(window, cx)));
        let history = header_button("history", "history").on_click(cx.listener(
            |this, _: &ClickEvent, _, cx| {
                this.mode = Mode::History;
                cx.emit(ChatEvent::OpenHistory);
                cx.notify();
            },
        ));
        let new_chat =
            header_button("new-chat", "plus").on_click(cx.listener(|this, _, window, cx| {
                this.new_chat(cx);
                window.focus(&this.prompt.focus_handle(cx), cx);
            }));
        let settings = header_button("settings", "settings")
            .on_click(cx.listener(|this, _, window, cx| this.open_settings(window, cx)));
        let close = header_button("close-chat", "x")
            .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::Close)));
        let buttons = div()
            .flex()
            .gap_1()
            .when(self.mode != Mode::Chat, |d| d.child(back))
            .when(self.mode == Mode::Chat, |d| {
                d.child(history).child(new_chat).child(settings)
            })
            .child(close);
        let panel = div()
            .flex()
            .flex_col()
            .w(px(360.))
            .h_full()
            .flex_none()
            .border_l_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::PANEL))
            .text_size(px(13.))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_between()
                    .h(px(36.))
                    .px_3()
                    .border_b_1()
                    .border_color(rgb(theme::BORDER))
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(theme::MUTED))
                            .child(title),
                    )
                    .child(buttons),
            );
        match self.mode {
            Mode::Chat => panel
                .child(self.conversation(cx))
                .children(self.review_bar(cx))
                .child(self.composer(window, cx)),
            Mode::Settings => panel.child(self.settings_view(cx)),
            Mode::History => panel.child(self.history_view(cx)),
        }
    }
}
