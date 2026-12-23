//! Photo Album: many picture files become a new presentation.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ed_slides::album::{Album, AlbumFrame, MOST_PICTURES};
use ed_ui::dialog::{Dialog, Form, Input, Row};
use gpui::{App, Context, EventEmitter, PathPromptOptions, WeakEntity, Window};

use super::SlidesView;

const FRAMES: [(AlbumFrame, &str); 4] = [
    (AlbumFrame::None, "None"),
    (AlbumFrame::White, "White border"),
    (AlbumFrame::Black, "Black border"),
    (AlbumFrame::Shadow, "Shadow"),
];
/// Pictures on a slide, and whether it has a title.
const LAYOUTS: [(usize, bool, &str); 7] = [
    (0, false, "Fit to slide"),
    (1, false, "1 picture"),
    (2, false, "2 pictures"),
    (4, false, "4 pictures"),
    (1, true, "1 picture with title"),
    (2, true, "2 pictures with title"),
    (4, true, "4 pictures with title"),
];

/// Asks for a new presentation with these pictures.
#[derive(Clone)]
pub struct MakeAlbum {
    pub pictures: Arc<Vec<PathBuf>>,
    pub how: Album,
}

impl EventEmitter<MakeAlbum> for SlidesView {}

fn name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// The pictures chosen so far; the dialog shows their names.
type Chosen = std::rc::Rc<std::cell::RefCell<Vec<PathBuf>>>;

fn show(form: &mut Form, all: &Chosen, at: Option<usize>, cx: &mut Context<Form>) {
    let names: Vec<String> = all.borrow().iter().map(|p| name(p)).collect();
    let at = at.map(|i| i.min(names.len().saturating_sub(1)));
    let at = at.filter(|_| !names.is_empty());
    form.set_options("pictures", names, at, cx);
}

fn add(all: &Chosen, window: &mut Window, cx: &mut Context<Form>) {
    let paths = ed_ui::outside::pick(
        PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Choose pictures".into()),
        },
        cx,
    );
    let all = all.clone();
    cx.spawn_in(window, async move |form, cx| {
        let Some(paths) = paths.await else {
            return;
        };
        let _ = form.update(cx, |form, cx| {
            let at = all.borrow().len();
            all.borrow_mut().extend(paths);
            all.borrow_mut().truncate(MOST_PICTURES);
            form.set_error(None, cx);
            show(form, &all, Some(at), cx);
        });
    })
    .detach();
}

/// Puts the chosen picture one place up or down.
fn shift(form: &mut Form, all: &Chosen, down: bool, cx: &mut Context<Form>) {
    let Some(at) = form.chosen("pictures") else {
        return;
    };
    let to = if down { at + 1 } else { at.wrapping_sub(1) };
    if at.max(to) >= all.borrow().len() {
        return;
    }
    all.borrow_mut().swap(at, to);
    show(form, all, Some(to), cx);
}

pub(super) fn ask(view: WeakEntity<SlidesView>, window: &mut Window, cx: &mut App) {
    let all = Chosen::default();
    let (more, up, down, gone, ok) = (
        all.clone(),
        all.clone(),
        all.clone(),
        all.clone(),
        all.clone(),
    );
    let picked = |form: &Form| form.chosen("pictures").is_some();
    Dialog::new("Photo Album")
        .width(460.)
        .confirm("Create")
        .rows([
            Row::new("Title", Input::text("title", "Photo Album")),
            Row::wide(Input::list("pictures", Vec::<String>::new(), None, 160.)),
            Row::wides([
                Input::button("add", "Add Pictures\u{2026}", move |_, w, cx| {
                    add(&more, w, cx)
                }),
                Input::button("up", "Move Up", move |f, _, cx| shift(f, &up, false, cx))
                    .enabled(picked),
                Input::button("down", "Move Down", move |f, _, cx| {
                    shift(f, &down, true, cx)
                })
                .enabled(picked),
                Input::button("remove", "Remove", move |f, _, cx| {
                    if let Some(at) = f.chosen("pictures")
                        && at < gone.borrow().len()
                    {
                        gone.borrow_mut().remove(at);
                        show(f, &gone, Some(at), cx);
                    }
                })
                .enabled(picked),
            ]),
            Row::new(
                "On each slide",
                Input::pick("layout", LAYOUTS.map(|l| l.2), 0),
            ),
            Row::new("Frame", Input::pick("frame", FRAMES.map(|f| f.1), 0)),
            Row::wide(
                Input::check("captions", "File names below the pictures", false)
                    .enabled(|f| f.chosen("layout") != Some(0)),
            ),
        ])
        .on_ok(move |form, _, cx| {
            if ok.borrow().is_empty() {
                return Err("Add a picture first.".into());
            }
            let (on_slide, titles, _) = LAYOUTS[form.chosen("layout").unwrap_or(0)];
            let ask = MakeAlbum {
                pictures: Arc::new(ok.borrow().clone()),
                how: Album {
                    title: form.text("title").to_owned(),
                    on_slide,
                    titles,
                    frame: FRAMES[form.chosen("frame").unwrap_or(0)].0,
                    captions: form.is_on("captions"),
                },
            };
            let _ = view.update(cx, |_, cx| cx.emit(ask));
            Ok(())
        })
        .open(window, cx);
}
