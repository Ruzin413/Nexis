//! The window chrome on its own, with made-up settings:
//! `cargo run -p ed-ui --example preview [word|excel] [dark] [general|editing|saving|ai|about]`

#![windows_subsystem = "windows"]

use ed_ui::ai_settings::{
    KeyState, ModelRow, Models, ServiceDetail, ServiceRow, ServiceState, SettingsState,
    SignInState, TestState,
};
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
            selected: Some("maker/model-1".into()),
            privacy: "Document text goes to OpenRouter and the model's maker.".into(),
            ..Default::default()
        }),
        problem: None,
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |name: &str| args.iter().any(|a| a == name);
    let kind = match () {
        _ if has("word") => Some(Kind::Word),
        _ if has("excel") => Some(Kind::Excel),
        _ => None,
    };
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
                if let Some(part) = part {
                    shell.update(cx, |s, cx| s.open_settings(part, window, cx));
                }
                shell
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
