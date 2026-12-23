//! The AI part of the settings: the services, their keys and their models.
//!
//! It only shows what the app gives it ([`SettingsState`]) and reports what
//! the user does as [`ServiceEvent`]s.

use std::ops::Range;

use gpui::{
    App, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, SharedString, Stateful,
    UniformListScrollHandle, Window, div, prelude::*, px, uniform_list,
};

use crate::ai_limits::LimitsState;
use crate::ai_more::AiPage;
use crate::ai_pictures::{PaintChange, PaintState};
use crate::ai_runners::{CONTEXT, ControlBefore, NextControl, Reach, RunnerChange, Runners};
use crate::ai_web::{WebChange, WebState};
use crate::controls::{check, field, heading, label, muted, search_field, small_button, tag};
use crate::icons::icon;
use crate::prompt::{Pressed, Prompt, Submitted};
use crate::theme::{self, rgb};

const MODEL_ROW_H: f32 = 42.;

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

/// How a service stands, as the list shows it.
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

/// One service in the list.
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

/// Signing in with the browser in place of pasting a key.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum SignInState {
    /// The service has no such login.
    #[default]
    NotOffered,
    Offered,
    /// The browser is open and the user has not agreed yet.
    Waiting,
    Failed(SharedString),
}

/// The service opened in the list.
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
    pub sign_in: SignInState,
    /// Such as ("Get a key", url) or ("Download Ollama", url).
    pub link: Option<(SharedString, SharedString)>,
    pub test: TestState,
    pub models: Models,
    pub selected: Option<SharedString>,
    /// Where document text goes with this service, in one sentence.
    pub privacy: SharedString,
    /// Whether services that may keep or learn from what is sent are
    /// allowed; `None` where there is no such choice.
    pub sharing: Option<bool>,
    /// The chosen model most likely needs that, and it is off.
    pub needs_sharing: bool,
    /// Who runs the chosen model, where one can choose that.
    pub runners: Option<Runners>,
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
    /// How much it reads at once, such as "128K context"; empty when
    /// unknown.
    pub context: SharedString,
    pub free: bool,
    /// Whether the model can use tools, when the service says.
    pub tools: Option<bool>,
}

/// What the view shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SettingsState {
    /// Why the view was opened, such as a message that needs a key.
    pub notice: Option<SharedString>,
    pub services: Vec<ServiceRow>,
    /// The service whose details are shown.
    pub open: Option<ServiceDetail>,
    /// Settings could not be saved or read.
    pub problem: Option<SharedString>,
    /// The user's instructions for all documents.
    pub rules: SharedString,
    /// Who paints pictures.
    pub paint: PaintState,
    /// Whether the AI searches the web.
    pub web: WebState,
    pub limits: LimitsState,
}

/// What the user did. Not `Debug`: keys are secret.
pub enum ServiceEvent {
    /// The user came to this part of the settings.
    Shown,
    /// Show this service's details.
    Open(String),
    SaveKey {
        service: String,
        key: String,
    },
    RemoveKey(String),
    /// Get a key by signing in with the browser.
    SignIn(String),
    CancelSignIn,
    /// Allow OpenRouter to use services that may keep or learn from what is
    /// sent, or stop allowing it.
    AllowSharing(bool),
    ChooseModel {
        service: String,
        model: String,
    },
    /// Change who runs this model.
    ChangeRunners {
        service: String,
        model: String,
        change: RunnerChange,
    },
    /// List the service's models, saying what is wrong if that fails.
    Test(String),
    Add {
        name: String,
        address: String,
        key: Option<String>,
    },
    Edit {
        id: String,
        name: String,
        address: String,
    },
    Remove(String),
    /// These are the instructions for all documents now.
    SaveRules(String),
    /// Something about pictures by AI.
    Paint(PaintChange),
    /// Something about searching the web.
    Web(WebChange),
    /// Dollars for one question and tokens of an answer, as typed.
    Limits {
        money: String,
        answer: String,
    },
}

/// Which models are listed.
#[derive(Clone, Copy, Default, PartialEq)]
struct Filter {
    free: bool,
    tools: bool,
}

pub struct AiSettings {
    key: Entity<Prompt>,
    /// Narrows the services.
    find: Entity<Prompt>,
    /// Narrows the models.
    search: Entity<Prompt>,
    filter: Filter,
    /// The models that match, by their place in the list.
    matching: Vec<usize>,
    model_scroll: UniformListScrollHandle,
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
    /// The key field is open although a key is saved.
    replacing: bool,
    /// What Tab goes to.
    pub(crate) reach: Reach,
    pub(crate) page: AiPage,
    /// The instructions for all documents, as they are being written.
    pub(crate) rules: Entity<Prompt>,
    /// The key for pictures only, and the most a file may cost.
    pub(crate) paint_key: Entity<Prompt>,
    pub(crate) limit: Entity<Prompt>,
    /// Dollars for a question, and the longest answer.
    pub(crate) money: Entity<Prompt>,
    pub(crate) answer: Entity<Prompt>,
    state: SettingsState,
}

impl EventEmitter<ServiceEvent> for AiSettings {}

impl Focusable for AiSettings {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        if self.key_field_open() {
            self.key.focus_handle(cx)
        } else {
            self.find.focus_handle(cx)
        }
    }
}

impl AiSettings {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let key = cx.new(|cx| Prompt::masked("Paste the API key", cx));
        cx.subscribe(&key, |this, _, Submitted(text), cx| {
            this.replacing = false;
            if let Some(open) = &this.state.open {
                cx.emit(ServiceEvent::SaveKey {
                    service: open.id.to_string(),
                    key: text.clone(),
                });
            }
        })
        .detach();
        let find = cx.new(|cx| Prompt::search("Search services", cx));
        let search = cx.new(|cx| Prompt::search("Search models, or type a model's id", cx));
        cx.observe(&search, |this, _, cx| this.match_models(cx))
            .detach();
        let name = cx.new(|cx| Prompt::search("Name, such as Office server", cx));
        let address = cx.new(|cx| Prompt::search("https://ai.example.com/v1", cx));
        let new_key = cx.new(|cx| Prompt::masked("API key, if it needs one", cx));
        cx.subscribe(&new_key, |this, _, Submitted(text), cx| {
            if let Some((name, address)) = this.pending_add.take() {
                this.finish_add(name, address, Some(text.clone()), cx);
            }
        })
        .detach();
        let rules = cx.new(|cx| Prompt::new(crate::chat_rules::HINT, cx).keeps_enter());
        let paint_key = cx.new(|cx| Prompt::masked("Paste the key for pictures", cx));
        cx.subscribe(&paint_key, |_, _, Submitted(text), cx| {
            cx.emit(ServiceEvent::Paint(PaintChange::SaveKey(text.clone())));
        })
        .detach();
        let limit = cx.new(|cx| Prompt::search("0.50", cx));
        cx.subscribe(&limit, |_, limit, pressed: &Pressed, cx| {
            if *pressed == Pressed::Enter {
                let text = limit.read(cx).text().to_owned();
                cx.emit(ServiceEvent::Paint(PaintChange::Limit(text)));
            }
        })
        .detach();
        let money = cx.new(|cx| Prompt::search("0.05", cx));
        let answer = cx.new(|cx| Prompt::search("16000", cx));
        for prompt in [&money, &answer] {
            cx.subscribe(prompt, |this, _, pressed: &Pressed, cx| {
                if *pressed == Pressed::Enter {
                    this.save_limits(cx);
                }
            })
            .detach();
            cx.observe(prompt, |_, _, cx| cx.notify()).detach();
        }
        for prompt in [
            &key, &find, &name, &address, &new_key, &rules, &paint_key, &limit,
        ] {
            cx.observe(prompt, |_, _, cx| cx.notify()).detach();
        }
        Self {
            key,
            find,
            search,
            filter: Filter::default(),
            matching: Vec::new(),
            model_scroll: UniformListScrollHandle::new(),
            name,
            address,
            new_key,
            adding: false,
            pending_add: None,
            editing: None,
            replacing: false,
            reach: Reach::default(),
            page: AiPage::default(),
            rules,
            paint_key,
            limit,
            money,
            answer,
            state: SettingsState::default(),
        }
    }

    pub(crate) fn limits(&self) -> &LimitsState {
        &self.state.limits
    }

    pub(crate) fn web(&self) -> &WebState {
        &self.state.web
    }

    pub(crate) fn paints(&self) -> &PaintState {
        &self.state.paint
    }

    pub(crate) fn rules_kept(&self) -> &str {
        &self.state.rules
    }

    pub fn set_state(&mut self, state: SettingsState, cx: &mut Context<Self>) {
        if self.state == state {
            return;
        }
        let key = |s: &SettingsState| s.open.as_ref().map(|o| (o.id.clone(), o.key.clone()));
        if key(&state) != key(&self.state) {
            self.replacing = false;
        }
        let id = |s: &SettingsState| s.open.as_ref().map(|o| o.id.clone());
        if id(&state) != id(&self.state) {
            self.filter = Filter::default();
            self.search.update(cx, |p, cx| p.set_text("", cx));
        }
        let model = |s: &SettingsState| s.open.as_ref().and_then(|o| o.selected.clone());
        if id(&state) != id(&self.state) || model(&state) != model(&self.state) {
            self.reach.forget();
        }
        let open = state.open.as_ref().filter(|o| o.custom);
        let editing = open.map(|o| o.id.clone());
        if editing != self.editing {
            if let Some(open) = open {
                let (name, address) = (open.name.clone(), open.address.clone());
                self.name.update(cx, |p, cx| p.set_text(&name, cx));
                self.address.update(cx, |p, cx| p.set_text(&address, cx));
            }
            self.editing = editing;
        }
        if state.paint.limit != self.state.paint.limit {
            let limit = state.paint.limit.clone();
            self.limit.update(cx, |p, cx| p.set_text(&limit, cx));
        }
        for (prompt, new, old) in [
            (&self.money, &state.limits.money, &self.state.limits.money),
            (
                &self.answer,
                &state.limits.answer,
                &self.state.limits.answer,
            ),
        ] {
            if new != old {
                prompt.update(cx, |p, cx| p.set_text(new, cx));
            }
        }
        self.state = state;
        self.match_models(cx);
    }

    fn models(&self) -> &[ModelRow] {
        match self.state.open.as_ref().map(|o| &o.models) {
            Some(Models::Loaded(rows)) => rows,
            _ => &[],
        }
    }

    fn match_models(&mut self, cx: &mut Context<Self>) {
        let query = self.search.read(cx).text().to_owned();
        let matching = matching(self.models(), &query, self.filter);
        if matching != self.matching {
            self.model_scroll
                .scroll_to_item(0, gpui::ScrollStrategy::Top);
            self.matching = matching;
        }
        cx.notify();
    }

    fn key_field_open(&self) -> bool {
        match &self.state.open {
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
        cx.emit(ServiceEvent::Add { name, address, key });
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

    fn service_list(&self, cx: &mut Context<Self>) -> Div {
        let query = self.find.read(cx).text().trim().to_lowercase();
        let rows: Vec<_> = self
            .state
            .services
            .iter()
            .enumerate()
            .filter(|(_, row)| row.name.to_lowercase().contains(&query))
            .map(|(i, row)| {
                let open = !self.adding && self.state.open.as_ref().is_some_and(|o| o.id == row.id);
                self.service_row(i, row, open, cx)
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(270.))
            .h_full()
            .gap_2()
            .child(search_field(self.find.clone()))
            .child(
                div()
                    .id("services")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .when(rows.is_empty(), |d| {
                        d.child(muted(
                            "No service has this name. You can add it with its address.",
                        ))
                    })
                    .children(rows),
            )
            .child(
                div().flex().flex_none().child(
                    small_button("add-service", "Add a service", false)
                        .child(icon("plus", 12., theme::TEXT))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.open_add_form(window, cx)),
                        ),
                ),
            )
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
            ServiceState::Ready => ("Ready".into(), theme::GOOD),
            ServiceState::NeedsKey => ("Needs a key".into(), theme::MUTED),
            ServiceState::NotRunning => ("Not running".into(), theme::BAD),
            ServiceState::Problem(_) => ("Problem".into(), theme::BAD),
        };
        let id = row.id.to_string();
        div()
            .id(("service", i))
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .rounded_md()
            .cursor_pointer()
            .when(open, |d| d.bg(rgb(theme::SELECTED)))
            .hover(|s| s.bg(rgb(theme::HOVER)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.adding = false;
                this.replacing = false;
                cx.emit(ServiceEvent::Open(id.clone()));
                cx.notify();
            }))
            .child(div().flex_1().min_w_0().truncate().child(row.name.clone()))
            .when(row.in_use, |d| {
                d.child(tag("In use", theme::FOCUS, theme::SELECTED))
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
                                window.focus(&this.find.focus_handle(cx), cx);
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
                        .items_center()
                        .gap_1()
                        .pr_2()
                        .text_color(rgb(theme::GOOD))
                        .child(icon("check", 14., theme::GOOD))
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
                .child(
                    small_button("remove-key", "Remove", false).on_click(cx.listener(
                        move |_, _, _, cx| cx.emit(ServiceEvent::RemoveKey(service.clone())),
                    )),
                ),
            KeyState::Failed(message) => div()
                .flex()
                .flex_col()
                .gap_1()
                .child(key_field)
                .child(div().text_color(rgb(theme::BAD)).child(message.clone())),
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
            .child(muted(if cfg!(windows) {
                "Kept in the Windows Credential Manager, sent only to this service's address, and never shown again."
            } else {
                "Kept in the keyring of your desktop, sent only to this service's address, and never shown again."
            }))
    }

    /// "Sign in with OpenRouter", which saves a key without pasting one.
    fn sign_in(&self, open: &ServiceDetail, cx: &mut Context<Self>) -> Option<Div> {
        let service = open.id.to_string();
        let button = |primary| {
            small_button("sign-in", format!("Sign in with {}", open.name), primary)
                .child(icon(
                    "external-link",
                    12.,
                    if primary {
                        theme::ON_FOCUS
                    } else {
                        theme::TEXT
                    },
                ))
                .on_click(
                    cx.listener(move |_, _, _, cx| cx.emit(ServiceEvent::SignIn(service.clone()))),
                )
        };
        let row = div().flex().items_center().gap_2();
        Some(match &open.sign_in {
            SignInState::NotOffered => return None,
            SignInState::Offered => row
                .child(button(open.key != KeyState::Saved))
                .child(muted("Opens your browser and saves a key for Nexis.")),
            SignInState::Waiting => row
                .child(muted("Agree in your browser to go on\u{2026}"))
                .child(
                    small_button("cancel-sign-in", "Cancel", false)
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(ServiceEvent::CancelSignIn))),
                ),
            SignInState::Failed(why) => row.child(button(open.key != KeyState::Saved)).child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(theme::BAD))
                    .child(why.clone()),
            ),
        })
    }

    /// The filters, for what the service says about its models.
    fn filters(&self, cx: &mut Context<Self>) -> Option<Div> {
        let models = self.models();
        let free = models.iter().any(|m| m.free);
        let tools = models.iter().any(|m| m.tools.is_some());
        let set = |this: &mut Self, filter: Filter, cx: &mut Context<Self>| {
            this.filter = filter;
            this.match_models(cx);
        };
        let now = self.filter;
        (free || tools).then(|| {
            div()
                .flex()
                .flex_none()
                .gap_4()
                .when(free, |d| {
                    d.child(check("filter-free", "Free", now.free).on_click(cx.listener(
                        move |this, _, _, cx| {
                            set(
                                this,
                                Filter {
                                    free: !now.free,
                                    ..now
                                },
                                cx,
                            )
                        },
                    )))
                })
                .when(tools, |d| {
                    d.child(
                        check(
                            "filter-tools",
                            "Can use tools, so can edit files",
                            now.tools,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            set(
                                this,
                                Filter {
                                    tools: !now.tools,
                                    ..now
                                },
                                cx,
                            )
                        })),
                    )
                })
        })
    }

    /// The switch for services that may keep what is sent, and why the
    /// chosen model needs it.
    fn sharing(&self, open: &ServiceDetail, cx: &mut Context<Self>) -> Option<Div> {
        let on = open.sharing?;
        let switch = check(
            "allow-sharing",
            "Allow services that may keep or learn from what you send (most free models need this)",
            on,
        )
        .on_click(cx.listener(move |_, _, _, cx| cx.emit(ServiceEvent::AllowSharing(!on))));
        let needed = open.needs_sharing.then(|| {
            let name = open.selected.clone().unwrap_or_default();
            let row = self.models().iter().find(|m| m.id == name);
            let name = row.map_or(name, |m| m.name.clone());
            div()
                .flex()
                .items_center()
                .gap_2()
                .p_2()
                .rounded_md()
                .bg(rgb(theme::WARN))
                .child(div().flex_1().min_w_0().child(format!(
                    "{name} is free, and most free models answer only when their service may keep or learn from what you send. That is off."
                )))
                .child(
                    small_button("allow-sharing-now", "Allow it", true)
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(ServiceEvent::AllowSharing(true)))),
                )
        });
        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(div().flex().child(switch))
                .children(needed),
        )
    }

    fn model_list(&self, open: &ServiceDetail, cx: &mut Context<Self>) -> Div {
        let column = div().flex().flex_col().gap_2().flex_1().min_h(px(260.));
        let typed = self.search.read(cx).text().trim().to_owned();
        let known = self.models().iter().any(|m| m.id == typed.as_str());
        // For services that do not list their models, or not all of them.
        let by_id = (!typed.is_empty() && !known && self.matching.is_empty()).then(|| {
            let service = open.id.to_string();
            let model = typed.clone();
            div().flex().child(
                small_button("use-typed", format!("Use \u{201c}{typed}\u{201d}"), false).on_click(
                    cx.listener(move |_, _, _, cx| {
                        cx.emit(ServiceEvent::ChooseModel {
                            service: service.clone(),
                            model: model.clone(),
                        })
                    }),
                ),
            )
        });
        let chosen = open
            .selected
            .clone()
            .filter(|id| !self.models().iter().any(|m| m.id == *id))
            .map(|id| muted(format!("Chosen: {id}")));
        let column = column.children(chosen).children(self.filters(cx));
        let body = match &open.models {
            Models::NotLoaded => muted("Test the connection to list the models."),
            Models::Loading => muted("Loading models\u{2026}"),
            Models::Failed(_) => muted("Type a model's id to use it without the list."),
            Models::Loaded(rows) if rows.is_empty() => muted("The service lists no models."),
            Models::Loaded(_) if self.matching.is_empty() => muted("No model matches."),
            Models::Loaded(rows) => {
                let unknown = rows.iter().any(|m| m.tools.is_none());
                let count = if self.matching.len() == rows.len() {
                    format!("{} models.", rows.len())
                } else {
                    format!("{} of {} models.", self.matching.len(), rows.len())
                };
                return column
                    .child(muted(if unknown {
                        format!("{count} For some, the service does not say whether they can use tools; without tools a model cannot edit files.")
                    } else {
                        count
                    }))
                    .child(
                        uniform_list(
                            "models",
                            self.matching.len(),
                            cx.processor(|this, range: Range<usize>, _, cx| {
                                range.filter_map(|i| this.model_row(i, cx)).collect()
                            }),
                        )
                        .track_scroll(&self.model_scroll)
                        .flex_1()
                        .min_h_0(),
                    );
            }
        };
        column.child(body).children(by_id)
    }

    /// The row at place `i` of those that match.
    fn model_row(&self, i: usize, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let open = self.state.open.as_ref()?;
        let m = self.models().get(*self.matching.get(i)?)?;
        let chosen = open.selected.as_ref() == Some(&m.id);
        let (service, id) = (open.id.to_string(), m.id.to_string());
        let detail = [&m.id, &m.context, &m.price]
            .into_iter()
            .filter(|t| !t.is_empty())
            .map(|t| t.as_ref())
            .collect::<Vec<_>>()
            .join(" \u{b7} ");
        Some(
            div()
                .id(("model-row", i))
                .h(px(MODEL_ROW_H))
                .w_full()
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .rounded_md()
                .cursor_pointer()
                .when(chosen, |d| d.bg(rgb(theme::SELECTED)))
                .hover(|s| s.bg(rgb(theme::HOVER)))
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(ServiceEvent::ChooseModel {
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
                                .child(detail),
                        ),
                )
                .when(m.free, |d| {
                    d.child(tag("Free", theme::GOOD, theme::GOOD_FILL))
                })
                .when(m.tools == Some(false), |d| {
                    d.child(tag("Cannot edit files", theme::MUTED, theme::PANEL))
                })
                .when(chosen, |d| d.child(icon("check", 14., theme::FOCUS))),
        )
    }

    fn service_detail(&self, open: &ServiceDetail, window: &Window, cx: &mut Context<Self>) -> Div {
        let runners = open.runners.as_ref().zip(open.selected.as_ref());
        let runners = runners.map(|(r, model)| self.runners(&open.id, model, r, window, cx));
        let test_service = open.id.to_string();
        let test = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                small_button("test-service", "Test connection", false).on_click(cx.listener(
                    move |_, _, _, cx| cx.emit(ServiceEvent::Test(test_service.clone())),
                )),
            )
            .child(match &open.test {
                TestState::Idle => div(),
                TestState::Testing => muted("Connecting\u{2026}"),
                TestState::Passed(text) => div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_size(px(12.))
                    .text_color(rgb(theme::GOOD))
                    .child(icon("check", 12., theme::GOOD))
                    .child(text.clone()),
                TestState::Failed(text) => div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(12.))
                    .text_color(rgb(theme::BAD))
                    .child(text.clone()),
            });
        div()
            .flex()
            .flex_col()
            .flex_1()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(heading(open.name.clone()).text_size(px(15.)))
                    .when(!open.custom, |d| d.child(muted(open.address.clone())))
                    .child(muted(open.privacy.clone())),
            )
            .when(open.custom, |d| d.child(self.edit_form(open, cx)))
            .children(self.sign_in(open, cx))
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
                            .on_click(move |_, _, cx| crate::outside::open_url(&url, cx)),
                    ),
                )
            })
            .child(test)
            .child(label("Model"))
            .child(search_field(self.search.clone()))
            .children(self.sharing(open, cx))
            .child(self.model_list(open, cx))
            .children(runners)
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
                            cx.emit(ServiceEvent::Edit {
                                id: id.clone(),
                                name: this.name.read(cx).text().trim().to_owned(),
                                address: this.address.read(cx).text().trim().to_owned(),
                            })
                        }),
                    ))
                    .child(
                        small_button("remove-service", "Remove service", false).on_click(
                            cx.listener(move |_, _, _, cx| {
                                cx.emit(ServiceEvent::Remove(remove_id.clone()))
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
            .child(heading("Add a service").text_size(px(15.)))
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
}

/// The places of the models that have every word of `query` in their name or
/// id and pass the filter.
fn matching(models: &[ModelRow], query: &str, filter: Filter) -> Vec<usize> {
    let query = query.to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    models
        .iter()
        .enumerate()
        .filter(|(_, m)| {
            (!filter.free || m.free) && (!filter.tools || m.tools == Some(true)) && {
                let (name, id) = (m.name.to_lowercase(), m.id.to_lowercase());
                words.iter().all(|w| name.contains(w) || id.contains(w))
            }
        })
        .map(|(i, _)| i)
        .collect()
}

impl Render for AiSettings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = &self.state;
        let detail = if self.adding {
            self.add_form(cx)
        } else if let Some(open) = &s.open {
            self.service_detail(open, window, cx)
        } else {
            muted("Choose a service to see its key and models.")
        };
        div()
            .key_context(CONTEXT)
            .on_action(
                cx.listener(|this, _: &NextControl, window, cx| this.reach.go(false, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ControlBefore, window, cx| this.reach.go(true, window, cx)),
            )
            .size_full()
            .flex()
            .flex_col()
            .gap_3()
            .when_some(s.notice.clone(), |d, notice| {
                d.child(
                    div()
                        .flex_none()
                        .p_2()
                        .rounded_md()
                        .bg(rgb(theme::WARN))
                        .border_1()
                        .border_color(rgb(theme::WARN_BORDER))
                        .child(notice),
                )
            })
            .when_some(s.problem.clone(), |d, problem| {
                d.child(div().flex_none().text_color(rgb(theme::BAD)).child(problem))
            })
            .child(self.pages(cx))
            .map(|d| match self.page {
                AiPage::Services => d.child(
                    div()
                        .flex()
                        .flex_1()
                        .min_h_0()
                        .gap_5()
                        .child(self.service_list(cx))
                        .child(
                            div()
                                .id("service-detail")
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .overflow_y_scroll()
                                .track_scroll(&self.reach.scroll)
                                .pl_5()
                                .border_l_1()
                                .border_color(rgb(theme::BORDER))
                                .child(detail),
                        ),
                ),
                AiPage::Instructions => d.child(self.instructions_page(cx)),
                AiPage::Pictures => d.child(self.pictures_page(cx)),
                AiPage::Web => d.child(self.web_page(cx)),
                AiPage::Limits => d.child(self.limits_page(cx)),
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(id: &'static str, name: &'static str, free: bool, tools: Option<bool>) -> ModelRow {
        ModelRow {
            id: id.into(),
            name: name.into(),
            price: "".into(),
            context: "".into(),
            free,
            tools,
        }
    }

    #[test]
    fn search_and_filters_narrow_the_models() {
        let models = [
            model("a/big", "Alpha Big", false, Some(true)),
            model("a/small:free", "Alpha Small", true, Some(false)),
            model("b/any", "बीटा", true, None),
        ];
        let find = |query, free, tools| matching(&models, query, Filter { free, tools });
        assert_eq!(find("", false, false), [0, 1, 2]);
        assert_eq!(find("  ALPHA ", false, false), [0, 1]);
        assert_eq!(find("small a/", false, false), [1]);
        assert_eq!(find("बीटा", false, false), [2]);
        assert_eq!(find("", true, false), [1, 2]);
        // Not known is not a yes.
        assert_eq!(find("", false, true), [0]);
        assert!(find("", true, true).is_empty());
    }
}
