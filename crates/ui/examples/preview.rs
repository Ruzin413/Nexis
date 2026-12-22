//! The window chrome on its own, with made-up settings:
//! `cargo run -p ed-ui --example preview [word|excel] [dark] [general|editing|saving|ai|about]`
//! `chat` shows a made-up conversation, `failed` ones that ended early, and
//! `long` one of 4,000 entries whose last answer goes on arriving.

#![windows_subsystem = "windows"]

use ed_ui::ai_settings::{
    KeyState, ModelRow, Models, ServiceDetail, ServiceRow, ServiceState, SettingsState,
    SignInState, TestState,
};
use ed_ui::chat::{ChatState, Entry};
use ed_ui::settings::{About, Preferences, Section};
use ed_ui::theme::{self, Look};
use ed_ui::{Icons, Kind, Shell};
use gpui::{
    App, Bounds, TitlebarOptions, WindowAppearance, WindowBounds, WindowOptions, prelude::*, px,
    size,
};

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
            ..Default::default()
        }),
        problem: None,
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

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |name: &str| args.iter().any(|a| a == name);
    let kind = match () {
        _ if has("word") => Some(Kind::Word),
        _ if has("excel") => Some(Kind::Excel),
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
    gpui_platform::application()
        .with_assets(Icons)
        .run(move |cx: &mut App| {
            ed_ui::init(cx);
            let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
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
                shell
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
