//! AI chat panel, laid out like the one in Visual Studio Code.
//!
//! The panel only shows what the app gives it ([`ChatState`],
//! [`HistoryRow`]) and reports what the user does as [`ChatEvent`]s; the conversation itself lives in the app.

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, AnyView, App, ClickEvent, Context, Div, Entity, EventEmitter, FocusHandle,
    Focusable, FollowMode, FontWeight, Image, List, ListAlignment, ListState, ScrollHandle,
    SharedString, Stateful, Window, canvas, div, img, list, prelude::*, px, relative,
};

use crate::ai_web::WebState;
use crate::chat_large::Large;
pub use crate::chat_rules::RulesState;
use crate::controls::{icon_button, muted, small_button};
use crate::icons::icon;
use crate::markdown::{self, Block};
use crate::names::Named;
use crate::prompt::{Prompt, Submitted};
use crate::theme::{self, rgb};

/// One item in the conversation, oldest first.
#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    User(SharedString),
    /// An answer, in Markdown.
    Assistant(SharedString),
    /// What the model thought before it went on, folded away.
    Thinking {
        text: SharedString,
        secs: u64,
        /// It still thinks.
        now: bool,
    },
    /// A quiet line: cost, a shortened document, "Stopped."
    Note(SharedString),
    /// The web was searched: the words, and title and address of each page
    /// used.
    Searched {
        words: Vec<SharedString>,
        pages: Vec<(SharedString, SharedString)>,
    },
    Error(SharedString),
    /// The model refused a request that offered it tools: it cannot edit
    /// files. Offers to choose another model.
    Refused(SharedString),
    /// The model runs only with services that may keep what is sent, which
    /// is off. Offers to allow it.
    NeedsSharing(SharedString),
    /// The answer reached its length limit. Offers to go on.
    CutOff(SharedString),
    Card(Card),
    /// What the slides look like while the model works on them.
    Drawing(Drawing),
    /// The model offers to keep a rule for this document; `kept` is what
    /// the user said.
    Remember {
        id: u64,
        rule: SharedString,
        kept: Option<bool>,
    },
}

/// A picture of slides, with its width and height.
#[derive(Clone)]
pub struct Drawing {
    pub image: Arc<Image>,
    pub size: (u32, u32),
}

impl PartialEq for Drawing {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.image, &other.image)
    }
}

impl std::fmt::Debug for Drawing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Drawing({} x {})", self.size.0, self.size.1)
    }
}

/// Width of a picture in the chat.
const DRAWN: f32 = 272.;

fn drawing(d: &Drawing) -> Div {
    let (w, h) = (d.size.0.max(1) as f32, d.size.1.max(1) as f32);
    // Smaller in a narrow panel.
    div()
        .w_full()
        .max_w(px(DRAWN))
        .aspect_ratio(w / h)
        .rounded_md()
        .border_1()
        .border_color(rgb(theme::BORDER))
        .overflow_hidden()
        .child(img(d.image.clone()).size_full())
}

/// A suggested change to review.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub id: u64,
    /// What it does, such as "Set Sales!A1:B4".
    pub title: SharedString,
    /// Where it is, such as "slide 4"; empty where nothing tells.
    pub place: SharedString,
    pub rows: Vec<CardRow>,
    /// Changed places not listed in `rows`.
    pub more: usize,
    /// How it would look.
    pub picture: Option<Drawing>,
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
    /// The card whose change the user looks at in the document.
    pub looked_at: Option<u64>,
    /// The service and model in use, such as "OpenRouter · GPT-4o", shown
    /// under the prompt.
    pub model: SharedString,
    /// Services to switch to from that label, with the model each would use.
    pub switch: Vec<SwitchRow>,
    /// An earlier chat about the open file, offered while this chat is
    /// empty.
    pub offer: Option<ChatOffer>,
    /// The user's instructions for this document.
    pub rules: RulesState,
    /// Whether the web is searched here.
    pub web: WebState,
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

/// A saved chat in the history list.
#[derive(Clone, Debug, PartialEq)]
pub struct HistoryRow {
    pub id: i64,
    pub title: SharedString,
    pub when: SharedString,
    /// The chat shown now.
    pub current: bool,
}

/// What the user did in the panel.
pub enum ChatEvent {
    Send(String),
    Stop,
    Retry,
    /// Go on with an answer that was cut off.
    Continue,
    /// Allow services that may keep or learn from what is sent, and send
    /// the failed request again.
    AllowSharing,
    NewChat,
    Close,
    /// Show the AI part of the settings.
    OpenSettings,
    /// Use this service, with the model chosen for it.
    Switch(String),
    OpenHistory,
    OpenChat(i64),
    DeleteChat(i64),
    Accept(u64),
    Reject(u64),
    AcceptAll,
    RejectAll,
    /// The title of the card was clicked: show its place.
    ShowCard(u64),
    /// These are the instructions of the document now.
    SaveRules(String),
    /// Use the instructions that came with the file or its folder.
    AgreeRules,
    /// Keep the rule the model offered, or not.
    Remember(u64, bool),
    /// Search the web in this chat, or not.
    Web(bool),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Chat,
    History,
    /// The instructions for this document.
    Rules,
}

pub struct Chat {
    /// The height of the whole chat, as it was drawn last.
    high: f32,
    /// The height the box for the question may have in it.
    question_most: f32,
    pub(crate) prompt: Entity<Prompt>,
    /// The page with the instructions, once it was opened.
    pub(crate) rules: Entity<Prompt>,
    /// The model label's menu is open.
    switching: bool,
    mode: Mode,
    pub(crate) state: ChatState,
    history: Vec<HistoryRow>,
    /// Shown as the attached context, such as `Document1`.
    document: SharedString,
    /// The AI can suggest changes to this document.
    can_edit: bool,
    suggestions: [&'static str; 3],
    /// The conversation as a list that lays out only what is on screen. Its
    /// last item says what the running request does.
    list: ListState,
    /// The answers' blocks, by their place in the conversation.
    read: Vec<Option<Rc<Vec<Block>>>>,
    /// The thinking that is unfolded.
    unfolded: HashSet<usize>,
    /// A card above the prompt, such as the question where pictures come
    /// from, with what takes the keyboard in it.
    below: Option<(AnyView, FocusHandle)>,
    /// It has just come.
    below_is_new: bool,
    below_scroll: ScrollHandle,
    /// The picture shown over the window.
    pub(crate) large: Option<Large>,
}

impl EventEmitter<ChatEvent> for Chat {}

impl Focusable for Chat {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.prompt.focus_handle(cx)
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
        let rules = cx.new(|cx| Prompt::new(crate::chat_rules::HINT, cx).keeps_enter());
        cx.observe(&rules, |_, _, cx| cx.notify()).detach();
        Self {
            high: 600.,
            question_most: 0.,
            prompt,
            rules,
            switching: false,
            mode: Mode::Chat,
            state: ChatState::default(),
            history: Vec::new(),
            document: "".into(),
            can_edit: false,
            suggestions: [""; 3],
            list: {
                let list = ListState::new(1, ListAlignment::Top, px(300.));
                list.set_follow_mode(FollowMode::Tail);
                list
            },
            read: Vec::new(),
            unfolded: HashSet::new(),
            below: None,
            below_is_new: false,
            below_scroll: ScrollHandle::new(),
            large: None,
        }
    }

    /// Send a request as if the user had typed it here.
    pub fn send(&mut self, text: &str, cx: &mut Context<Self>) {
        self.prompt.update(cx, |p, cx| {
            p.set_text(text, cx);
            p.submit(cx);
        });
    }

    /// Shows a card above the prompt, or none.
    pub fn set_below(&mut self, view: Option<(AnyView, FocusHandle)>, cx: &mut Context<Self>) {
        let id = |v: &Option<(AnyView, FocusHandle)>| v.as_ref().map(|v| v.0.entity_id());
        if id(&view) != id(&self.below) {
            self.below_is_new = view.is_some();
            self.below = view;
            cx.notify();
        }
    }

    /// The card above the prompt shows something else now.
    pub fn show_top_of_below(&self) {
        self.below_scroll.set_offset(gpui::Point::default());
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

    /// Shows `state`, following new content when the conversation is
    /// scrolled to its end. Only what changed is read and laid out again.
    pub fn set_state(&mut self, state: ChatState, cx: &mut Context<Self>) {
        if self.state == state {
            return;
        }
        let old = std::mem::replace(&mut self.state, state);
        let (before, now) = (old.entries.len(), self.state.entries.len());
        let last = now.saturating_sub(1);
        // A shorter one is another conversation, or a request sent again.
        self.unfolded.retain(|&i| i < now && before <= now);
        if now < before {
            self.large = None;
        }
        self.read.resize(now, None);
        for i in 0..now {
            let same = old.entries.get(i) == Some(&self.state.entries[i]);
            // An answer still arriving is read in another way.
            let ended = i + 1 == before && old.running && !(i == last && self.state.running);
            if same && !ended {
                continue;
            }
            self.read[i] = match &self.state.entries[i] {
                Entry::Assistant(text) => {
                    let arriving = self.state.running && i == last;
                    Some(Rc::new(markdown::parse(text, arriving)))
                }
                _ => None,
            };
            if i < before {
                self.list.remeasure_items(i..i + 1);
            }
        }
        match before.cmp(&now) {
            std::cmp::Ordering::Less => self.list.splice(before..before, now - before),
            std::cmp::Ordering::Greater => self.list.splice(now..before, 0),
            std::cmp::Ordering::Equal => {}
        }
        // Buttons of the last entry and the line below it come and go.
        self.list.remeasure_items(last..now + 1);
        let sent = now > before && matches!(self.state.entries.last(), Some(Entry::User(_)));
        if sent || now < before {
            self.list.set_follow_mode(FollowMode::Tail);
        } else if self.state.looked_at != old.looked_at {
            let mut entries = self.state.entries.iter();
            let is = |e: &Entry| matches!(e, Entry::Card(c) if Some(c.id) == self.state.looked_at);
            if let Some(i) = entries.position(is) {
                self.list.set_follow_mode(FollowMode::Normal);
                self.list.scroll_to_reveal_item(i);
            }
        }
        cx.notify();
    }

    pub fn set_history(&mut self, rows: Vec<HistoryRow>, cx: &mut Context<Self>) {
        self.history = rows;
        cx.notify();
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

    fn welcome(&self, high: f32, cx: &mut Context<Self>) -> Div {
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
            .pt(px(if high < LOW { 8. } else { 72. }))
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
                    .max_w_full()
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
            Entry::Assistant(text) => {
                let answer = author("Nexis AI", "sparkles");
                match self.read.get(index).and_then(Option::as_ref) {
                    Some(blocks) => answer.child(markdown::draw(blocks, index)),
                    None => answer.child(text.clone()),
                }
            }
            Entry::Thinking { text, secs, now } => self.thinking(index, text, *secs, *now, cx),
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
                    .border_color(rgb(theme::BAD))
                    .text_color(rgb(theme::BAD))
                    .child(text.clone())
                    .when(last && self.state.can_retry && !self.state.running, |d| {
                        d.child(
                            div().flex().child(
                                small_button("retry", "Try again", true)
                                    .child(icon("rotate-ccw", 12., theme::ON_FOCUS))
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
                .border_color(rgb(theme::BAD))
                .text_color(rgb(theme::BAD))
                .child(text.clone())
                .child(
                    div().flex().child(
                        small_button(("pick-model", index), "Choose another model", true)
                            .on_click(cx.listener(|this, _, _, cx| this.open_settings(cx))),
                    ),
                ),
            Entry::NeedsSharing(text) => {
                let last = index + 1 == self.state.entries.len();
                notice(text).when(last && !self.state.running, |d| {
                    d.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .child(
                                small_button("allow-sharing", "Allow and try again", true)
                                    .on_click(
                                        cx.listener(|_, _, _, cx| cx.emit(ChatEvent::AllowSharing)),
                                    ),
                            )
                            .child(
                                small_button(("pick-model", index), "Choose another model", false)
                                    .on_click(cx.listener(|this, _, _, cx| this.open_settings(cx))),
                            ),
                    )
                })
            }
            Entry::CutOff(text) => {
                let last = index + 1 == self.state.entries.len();
                notice(text).when(last && !self.state.running, |d| {
                    d.child(
                        div().flex().child(
                            small_button("continue", "Continue", true)
                                .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::Continue))),
                        ),
                    )
                })
            }
            Entry::Searched { words, pages } => self.searched(words, pages),
            Entry::Card(card) => self.card(index, card, cx),
            Entry::Drawing(d) => div().child(self.picture(index, d, cx)),
            Entry::Remember { id, rule, kept } => self.remember(*id, rule, *kept, cx),
        }
    }

    fn thinking(
        &self,
        index: usize,
        text: &SharedString,
        secs: u64,
        now: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let open = self.unfolded.contains(&index);
        let title = if now {
            format!("Thinking\u{2026} {secs} s")
        } else if secs == 0 {
            "Thought for a moment".to_owned()
        } else {
            format!("Thought for {secs} s")
        };
        div()
            .flex()
            .flex_col()
            .gap_1()
            .text_size(px(12.))
            .text_color(rgb(theme::MUTED))
            .child(
                div()
                    .id(("thinking", index))
                    .flex()
                    .items_center()
                    .gap_1()
                    .cursor_pointer()
                    .hover(|s| s.text_color(rgb(theme::TEXT)))
                    .child(icon(
                        if open {
                            "chevron-down"
                        } else {
                            "chevron-right"
                        },
                        12.,
                        theme::MUTED,
                    ))
                    .child(title)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.unfolded.remove(&index) {
                            this.unfolded.insert(index);
                        }
                        this.list.pause_following_tail();
                        this.list.remeasure_items(index..index + 1);
                        cx.notify();
                    })),
            )
            .when(open, |d| {
                d.child(
                    div()
                        .pl_2()
                        .border_l_2()
                        .border_color(rgb(theme::BORDER))
                        .child(text.clone()),
                )
            })
    }

    /// A picture; a click shows it larger, and goes nowhere.
    fn picture(&self, at: usize, d: &Drawing, cx: &mut Context<Self>) -> Stateful<Div> {
        div()
            .id(("chat-picture", at))
            .named("Show the picture larger")
            .cursor_pointer()
            .hover(|s| s.opacity(0.85))
            .child(drawing(d))
            .on_click(cx.listener(move |this, _, window, cx| this.open_large(at, window, cx)))
    }

    /// What a card does. A click on it goes to its place, as it says.
    fn card_title(&self, card: &Card, cx: &mut Context<Self>) -> Stateful<Div> {
        let id = card.id;
        let to = match card.place.is_empty() {
            true => SharedString::from("Go to its place"),
            false => format!("Go to {}", card.place).into(),
        };
        div()
            .id(("card-title", id))
            .named(to.clone())
            .flex_1()
            .min_w_0()
            .cursor_pointer()
            .hover(|s| s.underline().text_color(rgb(theme::FOCUS)))
            .tooltip(crate::shell::ribbon::tip(to, "", ""))
            // A long one goes on in the next line.
            .child(card.title.clone())
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(ChatEvent::ShowCard(id))))
    }

    fn card(&self, at: usize, card: &Card, cx: &mut Context<Self>) -> Div {
        let id = card.id;
        let rows = card.rows.iter().map(|row| {
            // A cell with a name has a line of its own for it.
            let named = row.place.chars().count() > 10;
            let place = div()
                .line_clamp(2)
                .text_ellipsis()
                .text_color(rgb(theme::MUTED))
                .child(row.place.clone());
            let change = div()
                .flex()
                .gap_2()
                .flex_1()
                .min_w_0()
                // What is all new has the whole line.
                .when(!row.old.is_empty(), |d| {
                    d.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .line_clamp(3)
                            .text_ellipsis()
                            .text_color(rgb(theme::MUTED))
                            .child(row.old.clone()),
                    )
                    .child("\u{2192}")
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .line_clamp(3)
                        .text_ellipsis()
                        .text_color(rgb(theme::PROPOSED))
                        .child(row.new.clone()),
                );
            div().flex().text_size(px(12.)).map(|d| match named {
                true => d.flex_col().child(place).child(change),
                false => d.gap_2().child(place.w(px(64.)).flex_none()).child(change),
            })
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
                .text_color(rgb(theme::GOOD))
                .child(icon("check", 12., theme::GOOD))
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
        let looked_at = open && self.state.looked_at == Some(id);
        div().child(
            div()
                .id(("card", id))
                .flex()
                .flex_col()
                .gap_1()
                .p_2()
                .rounded_md()
                .border_1()
                .border_color(rgb(if open { theme::PROPOSED } else { theme::BORDER }))
                .bg(rgb(match looked_at {
                    true => theme::PROPOSED_FILL,
                    false => theme::SURFACE,
                }))
                .when(looked_at, |d| d.border_l_4())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(div().flex_none().child(icon("table", 14., theme::PROPOSED)))
                        .child(self.card_title(card, cx)),
                )
                .children(card.picture.as_ref().map(|d| self.picture(at, d, cx)))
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
                                theme::BAD
                            }))
                            .child(message),
                    )
                })
                .child(footer),
        )
    }

    fn empty(&self, high: f32, cx: &mut Context<Self>) -> Stateful<Div> {
        let offer = self.state.offer.clone().map(|offer| {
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
        });
        div()
            .id("no-messages")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(
                column()
                    .px_4()
                    .py_3()
                    .gap_4()
                    .children(offer)
                    .child(self.welcome(high, cx)),
            )
    }

    fn conversation(&self, cx: &mut Context<Self>) -> List {
        list(
            self.list.clone(),
            cx.processor(|this, i, _, cx| this.item(i, cx)),
        )
        .flex_1()
        .min_h_0()
        .py_3()
    }

    /// An entry, or below them what the running request does.
    fn item(&mut self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let space = div().px_4().pb_4();
        if let Some(entry) = self.state.entries.get(i) {
            return space.child(self.entry(i, entry, cx)).into_any_element();
        }
        // The thinking or the answer that arrives above says it already.
        let arrives = matches!(
            self.state.entries.last(),
            Some(Entry::Thinking { now: true, .. } | Entry::Assistant(_))
        );
        if !self.state.running || (arrives && self.state.activity.is_none()) {
            return div().into_any_element();
        }
        let activity = self.state.activity.clone().unwrap_or("Thinking".into());
        // Its own width, or a long line would not wrap.
        space
            .w_full()
            .flex()
            .items_center()
            .gap_2()
            .text_size(px(12.))
            .text_color(rgb(theme::MUTED))
            .child(icon("sparkles", 12., theme::FOCUS))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(format!("{activity}\u{2026}")),
            )
            .into_any_element()
    }

    fn review_bar(&self, cx: &mut Context<Self>) -> Option<Div> {
        let n = self.state.pending;
        if n == 0 || self.state.running {
            return None;
        }
        let label = format!("{n} to review");
        Some(
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_between()
                .mx_3()
                .mt_2()
                .gap_2()
                .text_size(px(12.))
                .child(div().flex_1().min_w_0().truncate().child(label))
                .child(
                    div()
                        .flex()
                        .flex_none()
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

    /// Little room: the box for the question is low, and a card has the rest
    /// for itself.
    fn is_tight(&self) -> bool {
        self.high < TIGHT || (self.below.is_some() && self.high < ROOMY)
    }

    /// Questions to the user above the box: they scroll when there is not
    /// room for all of them, and the box below stays in reach.
    /// Where there is little room they take that of the conversation, until
    /// they are answered or closed.
    fn asked(&self, alone: bool, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let below = self.below.as_ref().map(|b| b.0.clone());
        let rules = self.rules_question(cx);
        if below.is_none() && rules.is_none() {
            return None;
        }
        Some(
            div()
                .id("asked")
                .min_h_0()
                .map(|d| match alone {
                    true => d.flex_1(),
                    false => d.max_h(relative(0.6)),
                })
                .overflow_y_scroll()
                .track_scroll(&self.below_scroll)
                .child(column().children(below).children(rules)),
        )
    }

    fn composer(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let high = self.high;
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
            .min_w_0()
            .child(icon("paperclip", 12., theme::MUTED))
            .child(div().min_w_0().truncate().child(self.document.clone()));
        // A long name gets shorter; the signs beside it keep their place.
        let attached = div()
            .flex()
            .w_full()
            .min_w_0()
            .items_center()
            .gap_1()
            .child(attached)
            .child(self.rules_button(cx))
            .child(self.web_button(cx));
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
                        theme::ON_FOCUS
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
            .on_click(cx.listener(|this, _, _, cx| {
                if this.state.switch.is_empty() {
                    this.open_settings(cx);
                } else {
                    this.switching = !this.switching;
                    cx.notify();
                }
            }));
        if self.is_tight() {
            // The question and its button in one line, the rest below.
            return div()
                .m_1()
                .p_1()
                .flex()
                .flex_none()
                .flex_col()
                .gap_1()
                .rounded_lg()
                .border_1()
                .border_color(rgb(if focused { theme::FOCUS } else { theme::BORDER }))
                .bg(rgb(theme::SURFACE))
                .when(self.switching, |d| d.child(self.switch_menu(high, cx)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(div().flex_1().min_w_0().child(self.prompt.clone()))
                        .child(send),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_size(px(12.))
                        .text_color(rgb(theme::MUTED))
                        .child(self.rules_button(cx))
                        .child(self.web_button(cx))
                        .child(model),
                );
        }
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
            .when(self.switching, |d| d.child(self.switch_menu(high, cx)))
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
    fn switch_menu(&self, high: f32, cx: &mut Context<Self>) -> Stateful<Div> {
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
        let rows = column()
            .pb_1()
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
                .on_click(cx.listener(|this, _, _, cx| this.open_settings(cx))),
            );
        div()
            .id("switch-menu")
            .max_h(px((high * 0.45).clamp(60., 300.)))
            .overflow_y_scroll()
            .border_b_1()
            .border_color(rgb(theme::BORDER))
            .text_size(px(12.))
            .child(rows)
    }

    /// Shows the page with the instructions for this document.
    pub fn show_rules(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.state.rules.own.to_string();
        let most = (self.high * 0.6).clamp(60., 340.);
        self.rules.update(cx, |p, cx| {
            p.set_most(Some(most), cx);
            p.set_text(&text, cx);
        });
        window.focus(&self.rules.focus_handle(cx), cx);
        self.mode = Mode::Rules;
        cx.notify();
    }

    /// Asks for the AI settings, as the gear button does.
    pub fn open_settings(&mut self, cx: &mut Context<Self>) {
        self.switching = false;
        cx.emit(ChatEvent::OpenSettings);
        cx.notify();
    }

    fn history_view(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        div()
            .id("history")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(self.history_rows(cx))
    }

    fn history_rows(&self, cx: &mut Context<Self>) -> Div {
        column()
            .px_2()
            .py_2()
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
                    .when(row.current, |d| d.bg(rgb(theme::SELECTED)))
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
                            .child(div().line_clamp(2).text_ellipsis().child(row.title.clone()))
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(theme::MUTED))
                                    .child(row.when.clone()),
                            ),
                    )
                    .child(
                        icon_button(("delete-chat", row.id as u64), "trash-2").on_click(
                            cx.listener(move |_, _, _, cx| {
                                cx.stop_propagation();
                                cx.emit(ChatEvent::DeleteChat(id));
                            }),
                        ),
                    )
            }))
    }
}

/// Below this the chat is low: an ordinary laptop with large letters.
const LOW: f32 = 440.;
/// Below this everything around the question gives way to the conversation.
const TIGHT: f32 = 360.;
/// From here on a card above the question leaves room for the conversation.
const ROOMY: f32 = 640.;

/// How high the box for the question gets before it scrolls, in a chat so
/// high.
fn question_height(chat: f32, tight: bool) -> f32 {
    match tight {
        true => ((chat - 110.) * 0.35).clamp(22., 60.),
        false => ((chat - 130.) * 0.5).clamp(44., 180.),
    }
}

/// Contents of something that scrolls: they keep their height, as they are
/// not squeezed into it.
fn column() -> Div {
    div().flex().flex_col()
}

/// A framed line about an answer, with room for buttons.
fn notice(text: &SharedString) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_2()
        .rounded_md()
        .border_1()
        .border_color(rgb(theme::BORDER))
        .bg(rgb(theme::SURFACE))
        .child(text.clone())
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

impl Render for Chat {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Who has just asked can answer with the keys at once; who writes
        // something else is not disturbed.
        if std::mem::take(&mut self.below_is_new)
            && let Some((_, focus)) = &self.below
            && self.prompt.read(cx).is_empty()
            && self.prompt.focus_handle(cx).is_focused(window)
        {
            window.focus(&focus.clone(), cx);
        }
        // In a low chat the question box takes less, so that something of
        // the conversation stays in sight.
        let high = self.high;
        let most = question_height(high, self.is_tight());
        if self.question_most != most {
            self.question_most = most;
            self.prompt.update(cx, |p, cx| p.set_most(Some(most), cx));
        }
        let title = match self.mode {
            Mode::Chat => "CHAT",
            Mode::History => "HISTORY",
            Mode::Rules => "INSTRUCTIONS",
        };
        let back =
            icon_button("back", "arrow-left").on_click(cx.listener(|this, _, window, cx| {
                if this.mode == Mode::Rules {
                    this.save_rules(cx);
                }
                this.show_chat(window, cx)
            }));
        let history = icon_button("history", "history").on_click(cx.listener(
            |this, _: &ClickEvent, _, cx| {
                this.mode = Mode::History;
                cx.emit(ChatEvent::OpenHistory);
                cx.notify();
            },
        ));
        let new_chat =
            icon_button("new-chat", "plus").on_click(cx.listener(|this, _, window, cx| {
                this.new_chat(cx);
                window.focus(&this.prompt.focus_handle(cx), cx);
            }));
        let settings = icon_button("settings", "settings")
            .on_click(cx.listener(|this, _, _, cx| this.open_settings(cx)));
        let close = icon_button("close-chat", "x")
            .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::Close)));
        let buttons = div()
            .flex()
            .gap_1()
            .when(self.mode != Mode::Chat, |d| d.child(back))
            .when(self.mode == Mode::Chat, |d| {
                d.child(history).child(new_chat).child(settings)
            })
            .child(close);
        let own = cx.entity().downgrade();
        let measure = canvas(
            move |bounds, window, cx| {
                let now = f32::from(bounds.size.height);
                let same = |c: &Self| (c.high - now).abs() < 1.;
                if own.read_with(cx, |c, _| same(c)).unwrap_or(true) {
                    return;
                }
                // Not while it is being drawn.
                window.defer(cx, move |_, cx| {
                    let _ = own.update(cx, |c, cx| {
                        c.high = now;
                        cx.notify();
                    });
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        let panel = div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .overflow_hidden()
            .bg(rgb(theme::PANEL))
            .text_size(px(13.))
            .child(measure)
            .children(self.large_view(window, cx))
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
        let alone = self.is_tight();
        let asked = match self.mode {
            Mode::Chat => self.asked(alone, cx),
            _ => None,
        };
        match self.mode {
            Mode::Chat if alone && asked.is_some() => {
                panel.children(asked).child(self.composer(window, cx))
            }
            Mode::Chat => panel
                .map(|d| {
                    if self.state.entries.is_empty() && !self.state.running {
                        d.child(self.empty(high, cx))
                    } else {
                        d.child(self.conversation(cx))
                    }
                })
                .children(self.review_bar(cx))
                .children(asked)
                .child(self.composer(window, cx)),
            Mode::History => panel.child(self.history_view(cx)),
            Mode::Rules => panel.child(self.rules_view(cx)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_question_leaves_room_for_the_conversation() {
        // As always in a window of ordinary size, one line at the least.
        assert_eq!(question_height(800., false), 180.);
        assert_eq!(question_height(300., true), 60.);
        assert_eq!(question_height(150., true), 22.);
        // The title and what is around the question: something is left at
        // every height a window can have.
        for high in [170., 200., 300., 359., 360., 560.] {
            let around = if high < TIGHT { 36. + 44. } else { 36. + 110. };
            assert!(
                high - around - question_height(high, high < TIGHT) >= 60.,
                "{high}"
            );
        }
    }
}
