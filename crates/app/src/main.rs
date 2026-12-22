// No console window beside the app. Measuring output still reaches a pipe or
// a file (`ed-app --bench | cat`, `ed-app --bench > out.txt`).
#![windows_subsystem = "windows"]

mod ai;
mod canvas;
mod crash;
mod dark;
mod deck;
mod files;
mod options;
mod paint;
mod pdf_export;
mod pdf_view;
mod pictures;
mod preferences;
mod raster;
mod sheet;
mod show;
mod startup;
mod stress;
mod view;

use ed_editor::Editor;
use ed_editor::rich::DocEditor;
use ed_render::{Color, DisplayList, Item, Point, Rect};
use ed_text::{FakeShaper, Shaper, TextShaper};
use ed_ui::{Icons, Kind, Shell};
use gpui::{
    App, AppContext, Bounds, Focusable, TitlebarOptions, WindowBounds, WindowOptions, px, size,
};

use ai::keys::{MemoryKeys, SystemKeys};
use ai::panel::{Assistant, Setup, Views};
use deck::SlidesView;
use files::window::Files;
use options::{Crash, FakeAi, Options, Start};
use pdf_view::{PdfEvent, PdfView};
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
    // `args` would panic on a file name that is not valid Unicode.
    let args = std::env::args_os().skip(1);
    let options = match options::parse(args.map(|a| a.to_string_lossy().into_owned())) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("{}", options::USAGE);
            crash::bad_options(&e);
        }
    };
    if options.startup_times {
        startup::measure();
    }
    crash::install(data_dir(&options).as_deref(), options.attempt);
    crash::wait_before(options.attempt);
    if options.crash == Some(Crash::Start)
        || (options.crash == Some(Crash::Once) && options.attempt == 1)
    {
        panic!("failed to initialize graphics: {}", "asked for by --crash");
    }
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
    startup::step("document made");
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
    match (&options.data_dir, &options.fake_ai) {
        (Some(dir), _) => Some(dir.clone()),
        (None, Some(_)) => None,
        (None, None) => ai::settings::data_dir(),
    }
}

/// The AI's settings and chats, and why they cannot be kept, if they cannot.
fn ai_store(options: &Options) -> (ed_store::Store, Option<String>) {
    match (data_dir(options), &options.fake_ai) {
        (None, Some(_)) => (ed_store::Store::in_memory().expect("in-memory store"), None),
        (dir, _) => ai::settings::open_store_at(dir.map(|d| d.join(ai::settings::STORE_FILE))),
    }
}

/// The model for a test account: cheap, and it thinks before it answers.
const TEST_MODEL: &str = "deepseek/deepseek-v4.1-flash-1214";

/// The key of a test account, in memory only, so the user's own key is
/// neither used nor changed.
fn test_account(account: &str) -> (MemoryKeys, Option<String>) {
    use ai::keys::KeyStore;
    let router = ed_ai_client::Provider::openrouter();
    let keys = MemoryKeys::default();
    let host = router.host().unwrap_or_default();
    let problem = match ed_ai_client::ApiKey::load(account, &host) {
        Ok(Some(key)) => keys.save(&router, &key).err(),
        Ok(None) => Some("The Credential Manager has no key under that name.".to_owned()),
        Err(e) => Some(e.to_string()),
    };
    (keys, problem)
}

/// Where the AI connects and keeps the keys and settings. With `--fake-ai`
/// nothing real is touched: local fake servers answer, and memory or
/// `--data-dir` holds the rest.
fn ai_setup(
    options: &Options,
    (mut store, store_problem): (ed_store::Store, Option<String>),
) -> Setup {
    let Some(fake) = &options.fake_ai else {
        return Setup {
            keys: Box::new(SystemKeys),
            store,
            store_problem,
            addresses: Vec::new(),
        };
    };
    if let FakeAi::Account(account) = fake {
        let (keys, problem) = test_account(account);
        // Unless another one was chosen in this data folder.
        if ai::settings::model_for(&store, "openrouter").is_none() {
            let _ = ai::settings::set_model_for(&mut store, "openrouter", TEST_MODEL, None);
        }
        return Setup {
            keys: Box::new(keys),
            store,
            store_problem: store_problem.or(problem),
            addresses: Vec::new(),
        };
    }
    let server = ai::fake::start(std::time::Duration::from_millis(150));
    let (base, server_problem) = match server {
        Ok(server) => (server.base, None),
        Err(e) => (
            "http://127.0.0.1:9/api/v1".to_owned(),
            Some(format!("The fake server did not start: {e}")),
        ),
    };
    let store_problem = store_problem.or(server_problem);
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
        FakeAi::Empty | FakeAi::Account(_) => MemoryKeys::default(),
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
    // The stores open while the graphics card gets ready. The first one
    // reads the whole file to look for damage, which takes time once it
    // holds big recovery copies.
    let stores = {
        let options = options.clone();
        std::thread::spawn(move || {
            let first = ai_store(&options);
            let files = files::Setup::open(data_dir(&options).as_deref(), first.1.is_none());
            (first, files)
        })
    };
    let open = options.open.clone();
    let ask = options.ask.clone();
    let ai_settings = options.ai_settings;
    let crash = options.crash;
    let pdf_times = options.pdf_times;
    let kind = match options.start {
        Start::Word => Some(Kind::Word),
        Start::Excel => Some(Kind::Excel),
        Start::Home | Start::Bare => None,
    };
    gpui_platform::application()
        .with_assets(Icons)
        .run(move |cx: &mut App| {
            startup::step("graphics ready");
            ed_ui::init(cx);
            ed_grid::bind_keys(cx);
            cx.bind_keys(view::key_bindings());
            cx.bind_keys(deck::key_bindings());
            cx.bind_keys(show::key_bindings());
            cx.bind_keys(pdf_view::key_bindings());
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
            let opened = cx.open_window(window_options, move |window, cx| {
                startup::step("window made");
                let (ai_store, file_setup) = match stores.join() {
                    Ok(stores) => stores,
                    Err(panic) => std::panic::resume_unwind(panic),
                };
                let setup = ai_setup(&options, ai_store);
                startup::step("stores opened");
                window.on_next_frame(|_, _| {
                    crash::started();
                    startup::step("first frame shown");
                });
                let document = cx.new(|cx| DocumentView::new(doc, options, true, cx));
                let sheet = cx.new(SheetPane::new);
                let sheet_view = sheet.read(cx).view();
                let sheet_focus = sheet.focus_handle(cx);
                let sheet_state = sheet.read(cx).edit_state(cx);
                let pres = ed_pptx::blank().map(|(p, _)| p).unwrap_or_default();
                let slides = cx.new(|cx| SlidesView::new(shaper(), pres, cx));
                let slides_focus = slides.focus_handle(cx);
                let pdf = cx.new(PdfView::new);
                let shell = cx.new(|cx| Shell::new(kind, window, cx));
                let focus = document.focus_handle(cx);
                let state = document.read(cx).edit_state();
                let format = document.read(cx).format_state();
                let catalog = document.update(cx, |d, _| d.word_catalog());
                let word = document.read(cx).word_state();
                let status = document.update(cx, |d, _| d.page_status());
                shell.update(cx, |shell, cx| {
                    shell.set_document(document.clone().into(), cx);
                    shell.set_document_focus(focus);
                    shell.set_document_state(state, cx);
                    shell.set_document_format(format, cx);
                    shell.set_word_catalog(catalog, cx);
                    shell.set_word_state(word, cx);
                    if let Some(status) = status {
                        shell.set_document_status(status, cx);
                    }
                    shell.set_sheet(sheet.clone().into(), cx);
                    shell.set_sheet_focus(sheet_focus);
                    shell.set_sheet_state(sheet_state, cx);
                    shell.set_sheet_format(sheet.read(cx).format_state(cx), cx);
                    shell.set_slides(slides.clone().into(), cx);
                    shell.set_slides_focus(slides_focus);
                    shell.set_pdf(pdf.clone().into(), pdf.focus_handle(cx), cx);
                    let s = slides.read(cx);
                    let (state, status) = (s.edit_state(), s.status());
                    let ribbon = s.slide_state();
                    let layouts = s.layout_names().into_iter().map(Into::into).collect();
                    shell.set_slides_state(state, cx);
                    shell.set_slide_state(ribbon, cx);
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
                        let presenter = slides.read(cx).wants_presenter();
                        show::open(pres, from, presenter, shaper(), cx);
                    }
                    let s = slides.read(cx);
                    let (state, status, format) = (s.edit_state(), s.status(), s.format_state());
                    let ribbon = s.slide_state();
                    let layouts: Vec<gpui::SharedString> =
                        s.layout_names().into_iter().map(Into::into).collect();
                    weak.update(cx, |shell, cx| {
                        shell.set_slides_state(state, cx);
                        shell.set_slide_state(ribbon, cx);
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
                    let catalog = document.update(cx, |d, _| d.word_catalog());
                    let (state, format, word) = {
                        let d = document.read(cx);
                        (d.edit_state(), d.format_state(), d.word_state())
                    };
                    let status = document.update(cx, |d, _| d.page_status());
                    weak.update(cx, |shell, cx| {
                        shell.set_document_state(state, cx);
                        shell.set_word_catalog(catalog, cx);
                        shell.set_word_state(word, cx);
                        shell.set_document_format(format, cx);
                        if let Some(status) = status {
                            shell.set_document_status(status, cx);
                        }
                    })
                    .ok();
                })
                .detach();
                let weak = shell.downgrade();
                cx.observe(&pdf, move |pdf, cx| {
                    let state = pdf.read(cx).state();
                    weak.update(cx, |shell, cx| shell.set_pdf_state(state, cx))
                        .ok();
                })
                .detach();
                let weak = shell.downgrade();
                window
                    .subscribe(&pdf, cx, move |_, PdfEvent::Find, window, cx| {
                        weak.update(cx, |shell, cx| shell.focus_pdf_find(window, cx))
                            .ok();
                    })
                    .detach();
                let target = document.clone();
                let document_to_crash = document.clone();
                let deck = slides.clone();
                let cells = sheet.clone();
                let pages = pdf.clone();
                cx.subscribe(&shell, move |_, command: &ed_ui::SheetCommand, cx| {
                    sheet.update(cx, |s, cx| s.command(command.clone(), cx));
                })
                .detach();
                window
                    .subscribe(
                        &shell,
                        cx,
                        move |shell, event: &ed_ui::ShellEvent, window, cx| {
                            if let ed_ui::ShellEvent::Word(command) = event {
                                // The command may go on to a box to write in.
                                window.focus(&target.read(cx).focus_handle(cx), cx);
                                target.update(cx, |d, cx| d.word_command(*command, window, cx));
                            }
                            if let ed_ui::ShellEvent::TryWord(command) = event {
                                target.update(cx, |d, cx| d.try_command(*command, window, cx));
                            }
                            if let ed_ui::ShellEvent::Pdf(command) = event {
                                pages.update(cx, |p, cx| p.command(command.clone(), cx));
                            }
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
                        Views {
                            sheet: sheet_view.clone(),
                            document: document.clone(),
                            deck: slides.clone(),
                            file: pdf.clone(),
                        },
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
                        pdf.clone(),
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
                if pdf_times {
                    pdf.update(cx, |pdf, _| pdf.measure());
                }
                files.update(cx, |files, cx| {
                    files.start(open, kind.is_none(), window, cx)
                });
                shell.update(cx, |shell, _| shell.keep(files.into()));
                if let Some(text) = &ask {
                    let chat = shell.read(cx).chat();
                    chat.update(cx, |chat, cx| chat.send(text, cx));
                }
                if ai_settings {
                    let chat = shell.read(cx).chat();
                    chat.update(cx, |chat, cx| chat.open_settings(cx));
                }
                if let Some(crash @ (Crash::Open | Crash::Edited)) = crash {
                    crash_on_purpose(crash, document_to_crash, cx);
                }
                startup::step("views made");
                shell
            });
            end_without_a_window(opened, cx);
            cx.activate(true);
        });
}

/// Without its window the app would go on running where nobody sees it.
fn end_without_a_window<V: 'static>(
    opened: gpui::Task<gpui::Result<gpui::WindowHandle<V>>>,
    cx: &mut App,
) {
    cx.spawn(async move |_| {
        if let Err(e) = opened.await {
            crash::window_failed(&format!("{e:#}"));
        }
    })
    .detach();
}

/// For `--crash` and `--crash=edited`: panics where a real bug would, in the
/// running app.
fn crash_on_purpose(crash: Crash, document: gpui::Entity<DocumentView>, cx: &mut App) {
    let wait = if crash == Crash::Edited {
        document.update(cx, |d, cx| {
            if let Some(word) = d.word_mut() {
                word.type_text("Recovered नमस्ते");
            }
            cx.notify();
        });
        6
    } else {
        1
    };
    cx.spawn(async move |cx| {
        cx.background_executor()
            .timer(std::time::Duration::from_secs(wait))
            .await;
        panic!("asked for by --crash");
    })
    .detach();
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
        let opened = cx.open_window(window_options, move |window, cx| {
            window.on_next_frame(|_, _| crash::started());
            let view = cx.new(|cx| DocumentView::new(doc, options, false, cx));
            window.focus(&view.focus_handle(cx), cx);
            view
        });
        end_without_a_window(opened, cx);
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
