//! The window chrome on its own, with made-up settings:
//! `cargo run -p ed-ui --example preview [word|excel] [dark] [general|editing|saving|ai|about]`
//! `chat` shows a made-up conversation, `failed` ones that ended early, and
//! `long` one of 4,000 entries whose last answer goes on arriving.
//! `dialog`, `link`, `date`, `pane` and `info` show those, `powerpoint` that
//! ribbon, and a number makes the window that wide.

#![windows_subsystem = "windows"]

use ed_ui::ai_runners::{Companies, CompanyList, CompanyRow, Mark, Runners};
use ed_ui::ai_settings::{
    KeyState, ModelRow, Models, ServiceDetail, ServiceRow, ServiceState, SettingsState,
    SignInState, TestState,
};
use ed_ui::asks::{self, LinkAsk};
use ed_ui::chat::{ChatState, Entry};
use ed_ui::color_picker::Colors;
use ed_ui::colors::{OFFICE, Paint};
use ed_ui::dialog::{Dialog, Input, Row};
use ed_ui::pane::{self, Pane};
use ed_ui::settings::{About, Preferences, Section};
use ed_ui::shell::file_page::{FileInfo, FileProperties, VersionRow};
use ed_ui::symbols::SymbolPicker;
use ed_ui::theme::{self, Look};
use ed_ui::{Icons, Kind, Shell};
use gpui::{
    App, Bounds, Entity, TitlebarOptions, Window, WindowAppearance, WindowBounds, WindowOptions,
    div, prelude::*, px, size,
};

fn runners() -> Runners {
    let row = |id: &'static str, name: &'static str, mark, gone| CompanyRow {
        id: id.into(),
        name: name.into(),
        detail: if gone {
            "".into()
        } else {
            "$0.03 in, $0.15 out per million tokens \u{b7} 289 tokens a second \u{b7} 4-bit".into()
        },
        mark,
        gone,
    };
    let used = |place| Mark::Used { place, of: 2 };
    Runners {
        wishes: [
            "Automatic",
            "Cheapest",
            "Fastest",
            "Quickest to begin",
            "My choice",
        ]
        .map(Into::into)
        .to_vec(),
        wish: 4,
        about: "Only yours are asked, in this order.".into(),
        warning: None,
        companies: Some(Companies {
            list: CompanyList::Read("4 companies run this model.".into()),
            rows: vec![
                row("a", "First Company", used(0), false),
                row("b", "Closed Company", used(1), true),
                row(
                    "c",
                    "\u{928}\u{947}\u{92a}\u{93e}\u{932} AI",
                    Mark::None,
                    false,
                ),
                row("d", "Other Company", Mark::Never, false),
            ],
            others: Some(false),
            never: true,
        }),
        keep_nothing: Some(true),
        keep_nothing_note: Some("Google may still keep some of it.".into()),
    }
}

fn ai() -> SettingsState {
    let service = |id: &'static str, name: &'static str, state| ServiceRow {
        id: id.into(),
        name: name.into(),
        state,
        in_use: id == "openrouter",
    };
    let models = (0..500)
        .map(|i| ModelRow {
            id: format!("maker/model-{i}").into(),
            name: format!("Maker: Model {i}").into(),
            price: "$2.50 in, $10 out per million tokens".into(),
            context: "128K context".into(),
            free: i % 7 == 0,
            tools: [Some(true), Some(false), None][i % 3],
        })
        .collect();
    SettingsState {
        notice: Some("To send messages, save your OpenRouter API key.".into()),
        services: vec![
            service("openrouter", "OpenRouter", ServiceState::NeedsKey),
            service("openai", "OpenAI", ServiceState::Ready),
            service("xai", "xAI (Grok)", ServiceState::Checking),
            service("ollama", "Ollama on this PC", ServiceState::NotRunning),
        ],
        open: Some(ServiceDetail {
            id: "openrouter".into(),
            name: "OpenRouter".into(),
            address: "https://openrouter.ai/api/v1".into(),
            key: KeyState::Missing,
            sign_in: SignInState::Offered,
            link: Some(("Get a key".into(), "https://openrouter.ai/keys".into())),
            test: TestState::Passed("Connected to OpenRouter. 500 models.".into()),
            models: Models::Loaded(models),
            selected: Some("maker/model-7".into()),
            privacy: "Document text goes to OpenRouter and the model's maker.".into(),
            sharing: Some(false),
            needs_sharing: true,
            runners: Some(runners()),
            ..Default::default()
        }),
        problem: None,
        ..Default::default()
    }
}

const ANSWER: &str = "## Sales this year

The **total** is *much* higher, see `=SUM(B2:B4)`:

- **North** grew by 12 %
- South fell
  - only in *June*, when ~~both~~ one shop was closed for the whole month
- यो नेपाली **अनुच्छेद** हो

1. Check the figures
2. Send the report

| Region | 2025 | 2026 |
|:--|--:|--:|
| North | 1,200 | 1,344 |
| दक्षिण | 900 | 850 |

```
=IF(A1>0, \"up\", \"down\")
```

> Figures are not final.

Read [the guide](https://example.com/guide), not [this](http://example.com).";

fn conversation(kind: &str) -> ChatState {
    let thought = |now| Entry::Thinking {
        text: "The user wants a summary.\nFirst I look at what is there.".into(),
        secs: 12,
        now,
    };
    let round = [
        Entry::User("Sum up the sales".into()),
        thought(false),
        Entry::Assistant(ANSWER.into()),
        Entry::Note("Cost: $0.0012 \u{b7} 1,234 tokens \u{b7} 8 s".into()),
    ];
    let mut state = ChatState {
        model: "OpenRouter \u{b7} Maker: Model 1".into(),
        ..Default::default()
    };
    match kind {
        "failed" => {
            state.entries = vec![
                Entry::User("Write everything".into()),
                Entry::CutOff("The answer stops here because it reached the longest one the model may give.".into()),
                Entry::User("Again".into()),
                thought(false),
                Entry::Error("Today's free OpenRouter requests are used up (429). They start again tomorrow at 05:45.".into()),
                Entry::NeedsSharing("OpenRouter found no service for this model that promises not to keep or learn from what you send. Most free models need that to be allowed.".into()),
            ];
        }
        "long" => {
            state.entries = round.iter().cycle().take(4000).cloned().collect();
            state.entries.push(Entry::Assistant("".into()));
            state.running = true;
            state.activity =
                Some("Too many requests for the moment. Trying again in 12 s (2 of 3)".into());
        }
        _ => {
            state.entries = round.to_vec();
            state
                .entries
                .extend([Entry::User("And now?".into()), thought(true)]);
            state.running = true;
        }
    }
    state
}

/// Lets the last answer of a long chat grow by a piece every 50 ms and
/// prints how long the panel took to take each one in.
fn keep_answering(chat: gpui::Entity<ed_ui::chat::Chat>, cx: &mut App) {
    cx.spawn(async move |cx| {
        let mut state = conversation("long");
        let mut took = Vec::new();
        for i in 0..400 {
            let piece = ANSWER.repeat(i / 40 + 1);
            let mut end = (i % 40 + 1) * ANSWER.len() / 40 + i / 40 * ANSWER.len();
            while !piece.is_char_boundary(end) {
                end -= 1;
            }
            state.entries.pop();
            state
                .entries
                .push(Entry::Assistant(piece[..end].to_owned().into()));
            let next = state.clone();
            let began = std::time::Instant::now();
            chat.update(cx, |chat, cx| chat.set_state(next, cx));
            took.push(began.elapsed());
            cx.background_executor()
                .timer(std::time::Duration::from_millis(50))
                .await;
        }
        took.sort();
        eprintln!(
            "4,000 entries, one piece: median {:?}, slowest {:?}",
            took[took.len() / 2],
            took[took.len() - 1]
        );
    })
    .detach();
}

fn paragraph() -> Dialog {
    let colors = || Colors::new(OFFICE, Paint::Theme { slot: 4, tint: 40 }).clear("No fill");
    Dialog::new("Paragraph")
        .page(
            "Indents and spacing",
            [
                Row::new(
                    "Alignment",
                    Input::choice("align", ["Left", "Center", "Right", "Justified"], 0),
                ),
                Row::heading("Indentation"),
                Row::new("Left", Input::length("left", 0.0).range(0.0, 1584.0)),
                Row::new("Right", Input::length("right", 36.0).range(0.0, 1584.0)),
                Row::of(
                    "Special",
                    [
                        Input::pick("special", ["None", "First line", "Hanging"], 0),
                        Input::length("by", 36.0)
                            .range(0.0, 1584.0)
                            .enabled(|f| f.chosen("special") != Some(0)),
                    ],
                ),
                Row::heading("Spacing"),
                Row::new(
                    "Before",
                    Input::points("before", 6.0).range(0.0, 1584.0).step(6.0),
                ),
                Row::new(
                    "After",
                    Input::points("after", None).hint("Automatic").step(6.0),
                ),
                Row::new("Shading", Input::color("fill", colors())),
                Row::wide(Input::check(
                    "same",
                    "No space between paragraphs of one style",
                    None,
                )),
                Row::note("With \u{201c}Hanging\u{201d} all lines but the first are indented.")
                    .when(|f| f.chosen("special") == Some(2)),
                Row::wide(Input::own(|form, _, _| {
                    let left = form.number("left").unwrap_or(0.0) as f32;
                    div()
                        .flex_1()
                        .h(px(56.))
                        .p_2()
                        .bg(gpui::white())
                        .text_color(gpui::black())
                        .child(
                            div()
                                .pl(px(left / 4.))
                                .child("नमस्ते  Sample text of this paragraph"),
                        )
                })),
            ],
        )
        .page(
            "Line and page breaks",
            [
                Row::wide(Input::check(
                    "widow",
                    "Keep at least two lines together",
                    true,
                )),
                Row::wide(Input::check("next", "Keep with the next paragraph", false)),
                Row::wide(Input::list(
                    "style",
                    (1..=500).map(|i| format!("Style {i}")),
                    3,
                    180.,
                )),
            ],
        )
        .button("Set as default", |form, _, cx| {
            form.set_error(Some("This is only a preview.".into()), cx)
        })
        .on_ok(|form, _, _| match form.text("nothing") {
            "" => Ok(()),
            _ => Err("Something is wrong.".into()),
        })
}

fn show(sample: &str, shell: Entity<Shell>, window: &mut Window, cx: &mut App) {
    match sample {
        "dialog" => {
            paragraph().open(window, cx);
        }
        "link" => {
            let ask = LinkAsk {
                text: Some("the plan".into()),
                places: (1..30).map(|i| format!("Heading {i}").into()).collect(),
                ..Default::default()
            };
            asks::link(ask, |link, _, _| println!("{link:?}"), None, window, cx);
        }
        "date" => {
            let words = |w: &[&'static str]| w.iter().map(|w| (*w).into()).collect();
            asks::date(
                words(&["22 December 2026", "2026-12-22", "22/12/26"]),
                words(&["२०८३ पुष ७", "७ पुष २०८३, मंगलबार"]),
                false,
                |i, nepali, follow, _, _| println!("{i} {nepali} {follow}"),
                window,
                cx,
            );
        }
        "pane" => {
            for (id, title, icon) in [
                ("symbols", "Symbols", "omega"),
                ("more", "Styles and formatting", "pen-line"),
            ] {
                let view = cx.new(|cx| SymbolPicker::new(window, cx));
                pane::show(Pane::new(id, title, icon, view, cx), window, cx);
            }
        }
        _ => shell.update(cx, |shell, cx| {
            shell.set_file_info(
                FileInfo {
                    name: "Plan for 2027.docx".into(),
                    folder: "C:\\Papers\\नेपाल".into(),
                    facts: vec![
                        ("Size".into(), "24 KB".into()),
                        ("Words".into(), "1,204".into()),
                    ],
                    properties: Some(FileProperties {
                        title: "Plan".into(),
                        ..Default::default()
                    }),
                    versions: (0..4)
                        .map(|id| VersionRow {
                            id,
                            when: "Yesterday, 14:05".into(),
                            size: "23 KB".into(),
                        })
                        .collect(),
                    instructions: true,
                },
                cx,
            );
            shell.show_info(window, cx);
        }),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |name: &str| args.iter().any(|a| a == name);
    let kind = match () {
        _ if has("word") => Some(Kind::Word),
        _ if has("excel") => Some(Kind::Excel),
        _ if has("powerpoint") => Some(Kind::Presentation),
        _ => None,
    };
    let chat = ["chat", "failed", "long"].into_iter().find(|k| has(k));
    let look = if has("dark") { Look::Dark } else { Look::Light };
    theme::set_look(look, WindowAppearance::Light);
    let part = [
        ("general", Section::General),
        ("editing", Section::Editing),
        ("saving", Section::Saving),
        ("ai", Section::Ai),
        ("about", Section::About),
    ]
    .into_iter()
    .find(|(name, _)| has(name))
    .map(|(_, part)| part);
    let wide: f32 = args.iter().find_map(|a| a.parse().ok()).unwrap_or(1280.);
    let sample = ["dialog", "link", "date", "pane", "info"]
        .into_iter()
        .find(|k| has(k));
    gpui_platform::application()
        .with_assets(Icons)
        .run(move |cx: &mut App| {
            ed_ui::init(cx);
            let bounds = Bounds::centered(None, size(px(wide), px(800.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Editor (preview)".into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            cx.open_window(options, move |window, cx| {
                let shell = cx.new(|cx| Shell::new(kind, window, cx));
                let settings = shell.read(cx).settings();
                settings.update(cx, |s, cx| {
                    s.set_preferences(
                        Preferences {
                            look,
                            ..Default::default()
                        },
                        cx,
                    );
                    s.set_about(
                        About {
                            build: "build 1234, 24 December 2026".into(),
                            can_update: true,
                            version: "0.0.0".into(),
                            licences: (0..350)
                                .map(|i| format!("part {i}  -  MIT OR Apache-2.0").into())
                                .collect(),
                            has_texts: true,
                        },
                        cx,
                    );
                    s.ai().update(cx, |s, cx| s.set_state(ai(), cx));
                });
                if let Some(kind) = chat {
                    let panel = shell.read(cx).chat();
                    panel.update(cx, |c, cx| c.set_state(conversation(kind), cx));
                    if kind == "long" {
                        keep_answering(panel, cx);
                    }
                }
                if let Some(part) = part {
                    shell.update(cx, |s, cx| s.open_settings(part, window, cx));
                }
                if let Some(sample) = sample {
                    let shell = shell.clone();
                    window.defer(cx, move |window, cx| show(sample, shell, window, cx));
                }
                shell
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
