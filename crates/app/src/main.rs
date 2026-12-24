// No console window beside the app. Measuring output still reaches a pipe or
// a file (`ed-app --bench | cat`, `ed-app --bench > out.txt`).
#![windows_subsystem = "windows"]

mod ai;
mod canvas;
mod copied;
mod crash;
mod dark;
mod deck;
mod files;
mod fonts;
mod gallery;
mod habits;
#[cfg(target_os = "linux")]
mod linux;
mod opening;
mod options;
mod paint;
mod pdf_export;
mod pdf_view;
mod pdf_word;
mod pictures;
mod preferences;
mod print;
mod proposed;
mod raster;
mod sheet;
mod show;
mod startup;
mod stress;
mod updates;
mod view;
#[cfg(test)]
mod walk;
mod wanted;
mod windows;

use ed_editor::Editor;
use ed_editor::rich::DocEditor;
use ed_render::{Color, DisplayList, Item, Point, Rect};
use ed_text::{FakeShaper, Shaper};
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

/// Word's default: 11 pt, 96 pixels per inch.
const PAGE_FONT_SIZE: f32 = 11.0 * 96.0 / 72.0;
const BARE_FONT_SIZE: f32 = 18.0;

fn shaper() -> AppShaper {
    match fonts::shaper() {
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
    if options.check {
        println!("{}", ed_update::answer(own_build()));
        return;
    }
    if options.startup_times {
        startup::measure();
    }
    #[cfg(target_os = "linux")]
    if options.export.is_none() {
        linux::prepare(options.attempt);
    }
    fonts::read_installed(data_dir(&options));
    if let (Some(from), Some(to)) = (&options.open, &options.export) {
        let done = pdf_export::convert(from, to);
        if let Err(e) = &done {
            eprintln!("{e}");
        }
        std::process::exit(i32::from(done.is_err()));
    }
    if let (Some(out), Some(ask)) = (&options.answer, &options.ask) {
        let trial = ai::trial::Trial {
            file: options.open.clone(),
            account: match &options.fake_ai {
                Some(FakeAi::Account(account)) => Some(account.clone()),
                _ => None,
            },
            ask: ask.clone(),
            model: options.model.clone().unwrap_or(TEST_MODEL.to_owned()),
            out: out.clone(),
        };
        let done = trial.run();
        if let Err(e) = &done {
            eprintln!("{e}");
        }
        std::process::exit(i32::from(done.is_err()));
    }
    let bare = options.start == Start::Bare;
    let started = updates::starting(data_dir(&options).filter(|_| !bare));
    crash::install(data_dir(&options).as_deref(), options.attempt);
    crash::wait_before(options.attempt);
    if options.crash == Some(Crash::Start)
        || (options.crash == Some(Crash::Once) && options.attempt == 1)
    {
        panic!("failed to initialize graphics: {}", "asked for by --crash");
    }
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
        run_shell(doc, options, started);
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
/// Counted by GitHub; 0 for a program made by hand.
fn own_build() -> u32 {
    ed_update::Build::this().map_or(0, |build| build.number)
}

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
        Ok(None) => Some("The credential store has no key under that name.".to_owned()),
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
        // A window for tests, which nobody sees, never gets the user's keys.
        let keys: Box<dyn ai::keys::KeyStore> = match ed_play::silent() {
            true => Box::new(MemoryKeys::default()),
            false => Box::new(SystemKeys),
        };
        return Setup {
            keys,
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

/// The name desktops of Linux know the windows by.
pub fn app_id() -> Option<String> {
    #[cfg(target_os = "linux")]
    return Some(linux::APP_ID.to_owned());
    #[cfg(not(target_os = "linux"))]
    None
}

/// The start page, ribbon and chat, with the document on the Word page.
fn run_shell(doc: Doc, options: Options, started: updates::Start) {
    // The stores open while the graphics card gets ready. The first one
    // reads the whole file to look for damage, which takes time once it
    // holds big recovery copies.
    let stores = {
        let options = options.clone();
        let (answer, stores) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let first = ai_store(&options);
            let files = match &first.1 {
                None => files::Setup::open(data_dir(&options).as_deref(), true),
                // It would wait as long again for the same file.
                Some(problem) => {
                    let why = problem.split_once(": ").map_or("", |(_, why)| why);
                    files::Setup::in_memory(Some(format!(
                        "Settings, recent files and recovery copies cannot be kept, so they last \
                         until Nexis closes: {why}"
                    )))
                }
            };
            startup::step("data file read");
            // Nobody waits for it when the window is closed by then.
            let _ = answer.send((first, files));
        });
        stores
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
            #[cfg(target_os = "linux")]
            linux::letters(cx);
            bind_all_keys(cx);
            // The slide show has a window of its own; the app ends with the last.
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    updates::at_close(cx);
                    cx.quit();
                }
            })
            .detach();
            let bounds = Bounds::centered(None, size(px(1280.0), px(800.0)), cx);
            let window_options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(560.0), px(420.0))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Nexis".into()),
                    ..Default::default()
                }),
                app_id: app_id(),
                ..Default::default()
            };
            let opened = cx.open_window(window_options, move |window, cx| {
                startup::step("window made");
                window.on_next_frame(|_, cx| {
                    crash::started();
                    startup::step("first frame shown");
                    cx.background_spawn(async { deck::draw_pictures() })
                        .detach();
                });
                let build = move |(ai_store, file_setup): ((_, _), files::Setup),
                                  window: &mut gpui::Window,
                                  cx: &mut App| {
                    let updates = updates::Updates::new(&options, data_dir(&options), cx);
                    let went_back = options.went_back;
                    let setup = ai_setup(&options, ai_store);
                    startup::step("stores opened");
                    // The shell begins with them.
                    if let Ok(store) = file_setup.store.lock() {
                        habits::Kept::load(&store).put_into_effect(cx);
                    }
                    ed_ui::fonts::set_source(fonts::ForPeople, cx);
                    ed_grid::fonts::set_look(fonts::look);
                    view::equation::start(cx);
                    view::spell_words::Speller::start(file_setup.store.clone(), cx);
                    view::refs_parts::start(data_dir(&options).as_deref(), cx);
                    view::design_default::start(data_dir(&options).as_deref());
                    startup::step("spelling ready");
                    let parts = window_parts(doc, options, kind, setup, file_setup, window, cx);
                    let Parts {
                        shell,
                        document,
                        pdf,
                        files,
                        ..
                    } = parts;
                    let closing = files.downgrade();
                    ed_ui::frame::on_close(window, cx, move |window, cx| {
                        closing
                            .update(cx, |files, cx| files.should_close(window, cx))
                            .unwrap_or(true)
                    });
                    if pdf_times {
                        pdf.update(cx, |pdf, _| pdf.measure());
                    }
                    files.update(cx, |files, cx| {
                        if let Some(updates) = updates {
                            files.set_updates(updates, window, cx);
                        }
                        files.start(open, kind.is_none(), window, cx)
                    });
                    if went_back {
                        let news = Some(updates::WENT_BACK_TEXT.into());
                        shell.update(cx, |shell, cx| shell.set_notice(news, cx));
                    }
                    window.on_next_frame(move |_, cx| started.went_well(cx));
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
                        crash_on_purpose(crash, document, cx);
                    }
                    startup::step("views made");
                    shell
                };
                opening::Opening::new(stores, build, window, cx)
            });
            end_without_a_window(opened, cx);
            cx.activate(true);
        });
}

/// The views of the window, which know each other.
struct Parts {
    shell: gpui::Entity<Shell>,
    document: gpui::Entity<DocumentView>,
    #[allow(dead_code)]
    sheet: gpui::Entity<SheetPane>,
    #[allow(dead_code)]
    slides: gpui::Entity<SlidesView>,
    pdf: gpui::Entity<PdfView>,
    files: gpui::Entity<Files>,
}

fn bind_all_keys(cx: &mut App) {
    ed_ui::init(cx);
    ed_grid::bind_keys(cx);
    ed_grid::note_names(ed_ui::names::note);
    cx.set_global(ed_grid::Clipboard {
        read: ed_ui::clipboard::read,
        write: ed_ui::clipboard::write,
        read_all: |cx| {
            let Some(all) = ed_ui::clipboard::read_all(cx) else {
                return ed_grid::Found::default();
            };
            let ours = ed_ui::clipboard::ours(&all);
            ed_grid::Found {
                part: copied::cells(&all, ours),
                ours,
                item: Some(all.item),
                html: all.html,
                sheet: all.sheet,
            }
        },
        write_all: copied::put_cells,
    });
    cx.bind_keys(view::key_bindings());
    cx.bind_keys(deck::key_bindings());
    cx.bind_keys(sheet::key_bindings());
    cx.bind_keys(show::key_bindings());
    cx.bind_keys(pdf_view::key_bindings());
}

/// Makes the views and tells each what it must know of the others.
fn window_parts(
    doc: Doc,
    options: Options,
    kind: Option<Kind>,
    setup: Setup,
    file_setup: files::Setup,
    window: &mut gpui::Window,
    cx: &mut App,
) -> Parts {
    let document = cx.new(|cx| DocumentView::new(doc, options, true, cx));
    let sheet = cx.new(|cx| SheetPane::new(cx).in_window(window));
    let sheet_view = sheet.read(cx).view();
    let pres = ed_pptx::blank().map(|(p, _)| p).unwrap_or_default();
    let slides = cx.new(|cx| SlidesView::new(shaper(), pres, cx));
    let pdf = cx.new(PdfView::new);
    let pages = Pages {
        document: document.clone(),
        slides: slides.clone(),
        pdf: pdf.clone(),
    };
    let shell = make_shell(kind, pages, &sheet, window, cx);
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
            assistant.clone(),
            file_setup,
            window,
            cx,
        )
    });
    assistant.update(cx, |a, _| a.know_files(files.downgrade()));
    Parts {
        shell,
        document,
        sheet,
        slides,
        pdf,
        files,
    }
}

/// The pages every window of the app shows; of the sheet each has its own
/// pane.
pub struct Pages {
    pub document: gpui::Entity<DocumentView>,
    pub slides: gpui::Entity<SlidesView>,
    pub pdf: gpui::Entity<PdfView>,
}

/// The frame of a window: tells the pages and the ribbon what each must know
/// of the other.
pub fn make_shell(
    kind: Option<Kind>,
    pages: Pages,
    sheet: &gpui::Entity<SheetPane>,
    window: &mut gpui::Window,
    cx: &mut App,
) -> gpui::Entity<Shell> {
    let Pages {
        document,
        slides,
        pdf,
    } = pages;
    let sheet = sheet.clone();
    let sheet_focus = sheet.focus_handle(cx);
    let sheet_state = sheet.read(cx).edit_state(cx);
    let slides_focus = slides.focus_handle(cx);
    let shell = cx.new(|cx| Shell::new(kind, window, cx));
    startup::step("pages made");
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
        shell.set_slides_state(state, cx);
        shell.set_slide_state(ribbon, cx);
        shell.set_slides_status(status, cx);
        if kind.is_some() {
            shell.focus_editor(window, cx);
        }
    });
    windows::wire_sheet(&shell, &sheet, cx);
    let weak = shell.downgrade();
    cx.observe(&slides, move |slides, cx| {
        if let Some(start) = slides.update(cx, |s, _| s.take_show()) {
            let pres = slides.read(cx).editor().presentation().clone();
            show::open(pres, start, shaper(), cx);
        }
        if let Some(from) = slides.update(cx, |s, _| s.take_reading()) {
            let pres = slides.read(cx).editor().presentation().clone();
            let beside = slides.read(cx).folder();
            show::read(pres, from, beside, shaper(), cx);
        }
        let s = slides.read(cx);
        if s.editor().is_trial() {
            return;
        }
        let (state, status, format) = (s.edit_state(), s.status(), s.format_state());
        let ribbon = s.slide_state();
        weak.update(cx, |shell, cx| {
            shell.set_slides_state(state, cx);
            shell.set_slide_state(ribbon, cx);
            shell.set_slides_status(status, cx);
            if shell.kind() == Kind::Presentation {
                shell.set_document_format(format, cx);
            }
        })
        .ok();
    })
    .detach();
    let weak = shell.downgrade();
    cx.observe(&document, move |document, cx| {
        if document.read(cx).is_trial() {
            return;
        }
        let catalog = document.update(cx, |d, _| d.word_catalog());
        let (state, format, word) = {
            let d = document.read(cx);
            (d.edit_state(), d.format_state(), d.word_state())
        };
        let columns = document.read(cx).mail_columns();
        let status = document.update(cx, |d, cx| {
            d.count_pages(cx);
            d.page_status()
        });
        weak.update(cx, |shell, cx| {
            shell.set_document_state(state, cx);
            shell.set_word_catalog(catalog, cx);
            shell.set_word_state(word, cx);
            shell.set_mail_columns(columns, cx);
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
    let deck = slides.clone();
    let cells = sheet.clone();
    let pages = pdf.clone();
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
                if let ed_ui::ShellEvent::TryFont(name) = event {
                    let name = name.as_deref();
                    match shell.read(cx).kind() {
                        Kind::Presentation => deck.update(cx, |d, cx| d.try_font(name, cx)),
                        Kind::Excel => cells.update(cx, |c, cx| c.try_font(name, cx)),
                        _ => {}
                    }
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
    shell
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
        #[cfg(target_os = "linux")]
        linux::letters(cx);
        cx.bind_keys(view::key_bindings());
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let bounds = Bounds::centered(None, size(px(900.0), px(700.0)), cx);
        let window_options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("Nexis".into()),
                ..Default::default()
            }),
            app_id: app_id(),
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
