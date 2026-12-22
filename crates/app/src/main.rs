// No console window beside the app. Measuring output still reaches a pipe or
// a file (`ed-app --bench | cat`, `ed-app --bench > out.txt`).
#![windows_subsystem = "windows"]

mod ai;
mod deck;
mod files;
mod options;
mod paint;
mod pdf_export;
mod raster;
mod sheet;
mod show;
mod stress;
mod view;

use ed_editor::Editor;
use ed_editor::rich::DocEditor;
use ed_render::{Color, DisplayList, Item, Point, Rect};
use ed_text::{FakeShaper, Shaper, TextShaper};
use ed_ui::{Icons, Kind, Shell};
use gpui::{
    App, AppContext, Bounds, Focusable, TaskExt, TitlebarOptions, WindowBounds, WindowOptions, px,
    size,
};

use ai::keys::{MemoryKeys, SystemKeys};
use ai::panel::{Assistant, Setup};
use deck::SlidesView;
use files::window::Files;
use options::{FakeAi, Options, Start};
use sheet::SheetPane;
use view::{AppShaper, Doc, DocumentView};

/// Word's default: Carlito (Calibri's stand-in) at 11 pt, 96 pixels per inch.
const PAGE_FONT_SIZE: f32 = 11.0 * 96.0 / 72.0;
const BARE_FONT_SIZE: f32 = 18.0;

fn shaper() -> AppShaper {
    match TextShaper::bundled() {
        Ok(s) => AppShaper(Box::new(s)),
        Err(e) => {
            eprintln!("bundled fonts failed to load ({e}); using the fake shaper");
            AppShaper(Box::new(FakeShaper))
        }
    }
}

/// Rectangles, lines and glyph runs at known places, for checking painting
/// without the editor.
fn fixed_display_list(shaper: &dyn Shaper, font_size: f32) -> DisplayList {
    let mut items = vec![
        Item::Rect {
            rect: Rect {
                x: 20.0,
                y: 20.0,
                w: 200.0,
                h: 40.0,
            },
            color: Color(0xdde8ffff),
        },
        Item::Line {
            from: Point { x: 20.0, y: 70.5 },
            to: Point { x: 420.0, y: 70.5 },
            width: 1.0,
            color: Color(0x000000ff),
        },
        Item::Line {
            from: Point { x: 20.0, y: 80.0 },
            to: Point { x: 120.0, y: 120.0 },
            width: 2.0,
            color: Color(0xcc0000ff),
        },
    ];
    for (i, line) in stress::SAMPLE.lines().enumerate() {
        let shaped = shaper.shape(line, font_size);
        items.push(Item::Glyphs {
            origin: Point {
                x: 20.0,
                y: 150.0 + i as f32 * font_size * 1.5,
            },
            size: font_size,
            color: Color(0x000000ff),
            glyphs: shaped.glyphs,
        });
    }
    DisplayList { items }
}

fn main() {
    let options = match options::parse(std::env::args().skip(1)) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("{e}\n{}", options::USAGE);
            std::process::exit(2);
        }
    };
    let bare = options.start == Start::Bare;
    let font_size = options
        .font_size
        .unwrap_or(if bare { BARE_FONT_SIZE } else { PAGE_FONT_SIZE });
    let doc = if options.fixed {
        let s = shaper();
        let list = fixed_display_list(&s, font_size);
        Doc::Fixed(s, list)
    } else if !bare {
        let doc = if options.stress {
            word_document(&stress::generate(10_000))
        } else {
            ed_docx::blank()
        };
        Doc::Word(Box::new(DocEditor::new(shaper(), doc)))
    } else {
        let text = if options.stress {
            stress::generate(10_000)
        } else if bare {
            stress::SAMPLE.to_string()
        } else {
            String::new()
        };
        Doc::Editor(Box::new(Editor::new(shaper(), &text, font_size)))
    };
    if bare {
        run_bare(doc, options);
    } else {
        run_shell(doc, options);
    }
}

/// A new document holding `text`, one paragraph per line.
fn word_document(text: &str) -> ed_model::doc::Doc {
    use ed_model::doc::{Block, Container, ParaFormat, Paragraph};
    let mut doc = ed_docx::blank();
    let first = doc.body()[0];
    let mut lines = text.split('\n');
    let ops = lines.next().filter(|l| !l.is_empty()).map(|l| {
        ed_model::doc_ops::DocOp::insert_text(
            ed_model::doc::Pos::new(first, 0),
            l,
            Default::default(),
        )
    });
    if let Some(op) = ops {
        let _ = ed_model::history::Document::apply(&mut doc, &op);
    }
    for line in lines {
        let p = Paragraph::new(line, ParaFormat::default());
        let _ = doc.append(Container::Body, Block::Paragraph(p));
    }
    doc
}

/// The folder for settings, chats, recent files and recovery copies:
/// `--data-dir`, or nothing (memory only) with `--fake-ai`, or the user's
/// app data folder.
fn data_dir(options: &Options) -> Option<std::path::PathBuf> {
    match (&options.data_dir, options.fake_ai) {
        (Some(dir), _) => Some(dir.clone()),
        (None, Some(_)) => None,
        (None, None) => ai::settings::data_dir(),
    }
}

/// Where the AI connects and keeps the keys and settings. With `--fake-ai`
/// nothing real is touched: local fake servers answer, and memory or
/// `--data-dir` holds the rest.
fn ai_setup(options: &Options) -> Setup {
    let Some(fake) = options.fake_ai else {
        let path = data_dir(options).map(|d| d.join(ai::settings::STORE_FILE));
        let (store, store_problem) = ai::settings::open_store_at(path);
        return Setup {
            keys: Box::new(SystemKeys),
            store,
            store_problem,
            addresses: Vec::new(),
        };
    };
    let server = ai::fake::start(std::time::Duration::from_millis(150));
    let (base, store_problem) = match server {
        Ok(server) => (server.base, None),
        Err(e) => (
            "http://127.0.0.1:9/api/v1".to_owned(),
            Some(format!("The fake server did not start: {e}")),
        ),
    };
    let (mut store, store_problem) = match data_dir(options) {
        Some(dir) => {
            let (store, problem) =
                ai::settings::open_store_at(Some(dir.join(ai::settings::STORE_FILE)));
            (store, problem.or(store_problem))
        }
        None => (
            ed_store::Store::in_memory().expect("in-memory store"),
            store_problem,
        ),
    };
    let keys = match fake {
        FakeAi::Ready => {
            let _ = ai::settings::set_model_for(&mut store, "openrouter", "fake/careful", None);
            let keys = MemoryKeys::with(&[
                ("openrouter-api-key", "fake-key"),
                ("anthropic-api-key", "fake-key"),
            ]);
            // A service of the user's own on this PC, whose list says
            // nothing about tools. The fake server's port changes each run.
            let custom = base.replace("/api/v1", "/custom/v1");
            let office = ai::settings::custom_services(&store)
                .into_iter()
                .find(|p| p.name == "Office server");
            let _ = match office {
                Some(p) => ai::settings::edit_custom(&mut store, &keys, &p.id, &p.name, &custom)
                    .map(|_| ()),
                None => {
                    ai::settings::add_custom(&mut store, "Office server", &custom, 1).map(|_| ())
                }
            };
            keys
        }
        FakeAi::Empty => MemoryKeys::default(),
    };
    // Every preset that talks to a server goes to the fake one, except
    // Ollama, which shows a service on this PC that is not running.
    let addresses = ed_ai_client::PRESET_IDS
        .iter()
        .map(|&id| {
            let address = if id == "ollama" {
                "http://127.0.0.1:9/v1".to_owned()
            } else {
                base.clone()
            };
            (id.to_owned(), address)
        })
        .collect();
    Setup {
        keys: Box::new(keys),
        store,
        store_problem,
        addresses,
    }
}

/// The start page, ribbon and chat, with the document on the Word page.
fn run_shell(doc: Doc, options: Options) {
    let setup = ai_setup(&options);
    let file_setup = files::Setup::open(data_dir(&options).as_deref());
    let open = options.open.clone();
    let ask = options.ask.clone();
    let ai_settings = options.ai_settings;
    let kind = match options.start {
        Start::Word => Some(Kind::Word),
        Start::Excel => Some(Kind::Excel),
        Start::Home | Start::Bare => None,
    };
    gpui_platform::application()
        .with_assets(Icons)
        .run(move |cx: &mut App| {
            ed_ui::init(cx);
            ed_grid::bind_keys(cx);
            cx.bind_keys(view::key_bindings());
            cx.bind_keys(deck::key_bindings());
            cx.bind_keys(show::key_bindings());
            // The slide show has a window of its own; the app ends with the last.
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let bounds = Bounds::centered(None, size(px(1280.0), px(800.0)), cx);
            let window_options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Nexis".into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            cx.open_window(window_options, move |window, cx| {
                let document = cx.new(|cx| DocumentView::new(doc, options, true, cx));
                let sheet = cx.new(SheetPane::new);
                let sheet_view = sheet.read(cx).view();
                let sheet_focus = sheet.focus_handle(cx);
                let sheet_state = sheet.read(cx).edit_state(cx);
                let pres = ed_pptx::blank().map(|(p, _)| p).unwrap_or_default();
                let slides = cx.new(|cx| SlidesView::new(shaper(), pres, cx));
                let slides_focus = slides.focus_handle(cx);
                let shell = cx.new(|cx| Shell::new(kind, window, cx));
                let focus = document.focus_handle(cx);
                let state = document.read(cx).edit_state();
                let format = document.read(cx).format_state();
                let status = document.update(cx, |d, _| d.page_status());
                shell.update(cx, |shell, cx| {
                    shell.set_document(document.clone().into(), cx);
                    shell.set_document_focus(focus);
                    shell.set_document_state(state, cx);
                    shell.set_document_format(format, cx);
                    if let Some(status) = status {
                        shell.set_document_status(status, cx);
                    }
                    shell.set_sheet(sheet.clone().into(), cx);
                    shell.set_sheet_focus(sheet_focus);
                    shell.set_sheet_state(sheet_state, cx);
                    shell.set_sheet_format(sheet.read(cx).format_state(cx), cx);
                    shell.set_slides(slides.clone().into(), cx);
                    shell.set_slides_focus(slides_focus);
                    let s = slides.read(cx);
                    let (state, status) = (s.edit_state(), s.status());
                    let layouts = s.layout_names().into_iter().map(Into::into).collect();
                    shell.set_slides_state(state, cx);
                    shell.set_slides_status(status, cx);
                    shell.set_slide_layouts(layouts, cx);
                    if kind.is_some() {
                        shell.focus_editor(window, cx);
                    }
                });
                let weak = shell.downgrade();
                cx.observe(&sheet, move |sheet, cx| {
                    let pane = sheet.read(cx);
                    let (state, status) = (pane.edit_state(cx), pane.status(cx));
                    let format = pane.format_state(cx);
                    weak.update(cx, |shell, cx| {
                        shell.set_sheet_state(state, cx);
                        shell.set_sheet_format(format, cx);
                        shell.set_sheet_status(status, cx);
                    })
                    .ok();
                })
                .detach();
                let weak = shell.downgrade();
                cx.observe(&slides, move |slides, cx| {
                    if let Some(from) = slides.update(cx, |s, _| s.take_show()) {
                        let pres = slides.read(cx).editor().presentation().clone();
                        show::open(pres, from, shaper(), cx);
                    }
                    let s = slides.read(cx);
                    let (state, status, format) = (s.edit_state(), s.status(), s.format_state());
                    let layouts: Vec<gpui::SharedString> =
                        s.layout_names().into_iter().map(Into::into).collect();
                    weak.update(cx, |shell, cx| {
                        shell.set_slides_state(state, cx);
                        shell.set_slides_status(status, cx);
                        shell.set_slide_layouts(layouts, cx);
                        if shell.kind() == Kind::Presentation {
                            shell.set_document_format(format, cx);
                        }
                    })
                    .ok();
                })
                .detach();
                let weak = shell.downgrade();
                cx.observe(&document, move |document, cx| {
                    let (state, format) = {
                        let d = document.read(cx);
                        (d.edit_state(), d.format_state())
                    };
                    let status = document.update(cx, |d, _| d.page_status());
                    weak.update(cx, |shell, cx| {
                        shell.set_document_state(state, cx);
                        shell.set_document_format(format, cx);
                        if let Some(status) = status {
                            shell.set_document_status(status, cx);
                        }
                    })
                    .ok();
                })
                .detach();
                let target = document.clone();
                let deck = slides.clone();
                let cells = sheet.clone();
                cx.subscribe(&shell, move |_, command: &ed_ui::SheetCommand, cx| {
                    sheet.update(cx, |s, cx| s.command(command.clone(), cx));
                })
                .detach();
                window
                    .subscribe(
                        &shell,
                        cx,
                        move |shell, event: &ed_ui::ShellEvent, window, cx| {
                            if let ed_ui::ShellEvent::Slides(command) = event {
                                deck.update(cx, |d, cx| d.command(command.clone(), window, cx));
                            }
                            if let ed_ui::ShellEvent::Format(command) = event
                                && shell.read(cx).kind() == Kind::Presentation
                            {
                                deck.update(cx, |d, cx| d.format(command.clone(), window, cx));
                            } else if let ed_ui::ShellEvent::Format(command) = event
                                && shell.read(cx).kind() == Kind::Excel
                            {
                                cells.update(cx, |c, cx| c.format(command.clone(), cx));
                            } else if let ed_ui::ShellEvent::Format(command) = event {
                                target.update(cx, |d, cx| d.format(command.clone(), window, cx));
                                let focus = target.read(cx).focus_handle(cx);
                                if shell.read(cx).kind() == Kind::Word {
                                    window.focus(&focus, cx);
                                }
                            }
                        },
                    )
                    .detach();
                let assistant = cx.new(|cx| {
                    Assistant::new(
                        &shell,
                        sheet_view.clone(),
                        document.clone(),
                        slides.clone(),
                        setup,
                        window,
                        cx,
                    )
                });
                shell.update(cx, |shell, _| shell.keep(assistant.clone().into()));
                let files = cx.new(|cx| {
                    Files::new(
                        shell.clone(),
                        sheet_view,
                        document.clone(),
                        slides.clone(),
                        assistant,
                        file_setup,
                        window,
                        cx,
                    )
                });
                let closing = files.downgrade();
                window.on_window_should_close(cx, move |window, cx| {
                    closing
                        .update(cx, |files, cx| files.should_close(window, cx))
                        .unwrap_or(true)
                });
                if let Some(path) = open {
                    files.update(cx, |files, cx| {
                        files.command(ed_ui::FileCommand::OpenPath(path), window, cx)
                    });
                }
                shell.update(cx, |shell, _| shell.keep(files.into()));
                if let Some(text) = &ask {
                    let chat = shell.read(cx).chat();
                    chat.update(cx, |chat, cx| chat.send(text, cx));
                }
                if ai_settings {
                    let chat = shell.read(cx).chat();
                    chat.update(cx, |chat, cx| chat.open_settings(window, cx));
                }
                shell
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}

/// The document alone, filling the window: for measuring.
fn run_bare(doc: Doc, options: Options) {
    gpui_platform::application().run(move |cx: &mut App| {
        cx.bind_keys(view::key_bindings());
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let bounds = Bounds::centered(None, size(px(900.0), px(700.0)), cx);
        let window_options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("Nexis".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        cx.open_window(window_options, move |window, cx| {
            let view = cx.new(|cx| DocumentView::new(doc, options, false, cx));
            window.focus(&view.focus_handle(cx), cx);
            view
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_list_has_every_item_kind() {
        let list = fixed_display_list(&FakeShaper, 18.0);
        assert!(list.items.iter().any(|i| matches!(i, Item::Rect { .. })));
        assert!(list.items.iter().any(|i| matches!(i, Item::Line { .. })));
        let runs = list
            .items
            .iter()
            .filter(|i| matches!(i, Item::Glyphs { .. }))
            .count();
        assert_eq!(runs, stress::SAMPLE.lines().count());
    }
}
