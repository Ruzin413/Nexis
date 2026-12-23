//! The Compare pane: what another version of the presentation has different,
//! slide by slide, each to be taken with a click.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use ed_model::slides::{ChangeKind, Presentation, ShapeChange, SlideChange, SlideId};
use ed_slides::reuse::SlidePlace;
use ed_ui::controls::{muted, small_button};
use ed_ui::names::Named;
use ed_ui::pane::{self, Pane};
use ed_ui::theme::{self, rgb};
use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, FontWeight, PathPromptOptions,
    SharedString, Subscription, Task, WeakEntity, Window, div, prelude::*, px as gpx, uniform_list,
};

use super::{SlidesView, TakeSlides};
use crate::files::disk::{self, FileKind};

const PANE: &str = "slide-compare";
const ROW: f32 = 34.0;
/// After the last change of the presentation it is compared anew.
const PAUSE: Duration = Duration::from_millis(500);

struct Other {
    name: SharedString,
    file: Arc<Vec<u8>>,
    pres: Arc<Presentation>,
}

/// A line of the list: a slide, or one difference on the slide above it.
#[derive(Clone)]
enum Line {
    Slide(usize),
    Change(usize, usize),
}

struct ComparePane {
    view: WeakEntity<SlidesView>,
    focus: FocusHandle,
    other: Option<Other>,
    note: Option<SharedString>,
    found: Vec<SlideChange>,
    lines: Vec<Line>,
    /// The changes of the presentation when it was compared.
    seen: Option<u64>,
    work: Option<Task<()>>,
    _watch: Option<Subscription>,
}

impl Focusable for ComparePane {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn read(path: &Path) -> Result<(Vec<u8>, Presentation), String> {
    if disk::kind_of(path) != FileKind::Pptx {
        return Err("Choose a .pptx file.".into());
    }
    let bytes = disk::read(path).map_err(|e| e.to_string())?;
    let (pres, _) = ed_pptx::open(&bytes).map_err(|e| e.to_string())?;
    Ok((bytes, pres))
}

fn lines(found: &[SlideChange]) -> Vec<Line> {
    let mut out = Vec::new();
    for (i, c) in found.iter().enumerate() {
        out.push(Line::Slide(i));
        if let SlideChange::Changed { changes, .. } = c {
            out.extend((0..changes.len()).map(|n| Line::Change(i, n)));
        }
    }
    out
}

fn words(c: &ShapeChange) -> String {
    let what = match c.kind {
        ChangeKind::Text => "Text",
        ChangeKind::Place => "Place or size",
        ChangeKind::Look => "Look",
        ChangeKind::Added => "New",
        ChangeKind::Deleted => "Deleted",
        ChangeKind::Notes => return "Speaker notes".into(),
    };
    format!("{what}: {}", c.name)
}

/// "3  Title" for a slide.
fn title(pres: &Presentation, id: SlideId) -> String {
    let number = pres.slide_index(id).map_or(0, |i| i + 1);
    let title = pres.slide(id).and_then(|s| s.title()).unwrap_or_default();
    format!("{number}  {}", title.replace(['\n', '\u{b}'], " "))
}

impl ComparePane {
    fn browse(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let paths = ed_ui::outside::pick(
            PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some("Compare".into()),
            },
            cx,
        );
        cx.spawn_in(w, async move |this, cx| {
            let Some(paths) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update(cx, |this, cx| this.open(path, cx));
        })
        .detach();
    }

    fn open(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let name = SharedString::from(name.into_owned());
        self.note = Some(format!("Comparing with {name}\u{2026}").into());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let work = cx.background_executor().spawn(async move { read(&path) });
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok((bytes, pres)) => {
                        this.other = Some(Other {
                            name,
                            file: Arc::new(bytes),
                            pres: Arc::new(pres),
                        });
                        this.seen = None;
                        this.compare(Duration::ZERO, cx);
                    }
                    Err(why) => this.note = Some(format!("{name} cannot be read. {why}").into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Compares after this pause, unless nothing has changed since.
    fn compare(&mut self, pause: Duration, cx: &mut Context<Self>) {
        let (Some(other), Some(view)) = (&self.other, self.view.upgrade()) else {
            return;
        };
        if self.seen == Some(view.read(cx).editor.changes()) {
            return;
        }
        let theirs = other.pres.clone();
        // A newer one ends the one that waits.
        self.work = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(pause).await;
            let ours = view.read_with(cx, |v, _| {
                let e = &v.editor;
                (e.presentation().clone(), e.changes())
            });
            let (ours, changes) = ours;
            let work = cx
                .background_executor()
                .spawn(async move { ed_model::slides::compare(&ours, &theirs) });
            let found = work.await;
            let _ = this.update(cx, |this, cx| {
                this.lines = lines(&found);
                this.found = found;
                this.seen = Some(changes);
                this.note = None;
                cx.notify();
            });
        }));
    }

    /// Whether the list still is about the presentation as it is now.
    fn is_fresh(&self, cx: &App) -> bool {
        let view = self.view.upgrade();
        view.is_some_and(|v| self.seen == Some(v.read(cx).editor.changes()))
    }

    fn show(&self, line: &Line, w: &mut Window, cx: &mut Context<Self>) {
        let (Line::Slide(i) | Line::Change(i, _)) = line;
        let (Some(slide), Some(view)) = (self.found.get(*i), self.view.upgrade()) else {
            return;
        };
        let slide = slide.clone();
        let line = line.clone();
        view.update(cx, |v, cx| match (line, slide) {
            (Line::Change(_, n), SlideChange::Changed { ours, changes, .. }) => {
                v.close_masters(cx);
                if let Some(c) = changes.get(n) {
                    v.editor.show_change(ours, c);
                }
                v.changed(w, cx);
            }
            (
                _,
                SlideChange::Changed { ours, .. }
                | SlideChange::Deleted { ours }
                | SlideChange::Moved { ours, .. },
            ) => {
                v.show_slide(ours, w, cx);
            }
            (_, SlideChange::Added { .. }) => {}
        });
    }

    fn accept(&mut self, line: &Line, w: &mut Window, cx: &mut Context<Self>) {
        if !self.is_fresh(cx) {
            return self.compare(Duration::ZERO, cx);
        }
        let (Some(other), Some(view)) = (&self.other, self.view.upgrade()) else {
            return;
        };
        let (Line::Slide(i) | Line::Change(i, _)) = line;
        let Some(slide) = self.found.get(*i).cloned() else {
            return;
        };
        let theirs = other.pres.clone();
        // A whole slide brings parts of the file with it.
        let whole = |id: SlideId, place| {
            Some(TakeSlides {
                name: other.name.clone(),
                file: other.file.clone(),
                which: vec![theirs.slide_index(id)?],
                keep_design: false,
                place,
            })
        };
        let ask = match (&slide, line) {
            (
                SlideChange::Changed {
                    ours,
                    theirs: t,
                    changes,
                    more,
                },
                Line::Slide(_),
            ) if *more || changes.iter().any(|c| !c.alone) => whole(*t, SlidePlace::Instead(*ours)),
            (SlideChange::Added { theirs: t }, _) => {
                let ours = view.read(cx).editor.presentation();
                let place = match ed_model::slides::slide_before(ours, &theirs, *t) {
                    Some(id) => SlidePlace::After(id),
                    None => SlidePlace::First,
                };
                whole(*t, place)
            }
            _ => None,
        };
        view.update(cx, |v, cx| {
            v.close_masters(cx);
            if let Some(ask) = ask {
                return cx.emit(ask);
            }
            let r = match (&slide, line) {
                (
                    SlideChange::Changed {
                        ours,
                        theirs: t,
                        changes,
                        ..
                    },
                    line,
                ) => {
                    let which = match line {
                        Line::Change(_, n) => changes.get(*n..*n + 1).unwrap_or_default(),
                        Line::Slide(_) => &changes[..],
                    };
                    v.editor.take_changes(&theirs, (*ours, *t), which)
                }
                (SlideChange::Moved { ours, theirs: t }, _) => {
                    v.editor.take_place(&theirs, (*ours, *t))
                }
                (SlideChange::Deleted { ours }, _) => v.editor.delete_slides(&[*ours]),
                (SlideChange::Added { .. }, _) => Ok(()),
            };
            v.report(r, w, cx);
        });
    }

    fn row(&self, i: usize, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let line = self.lines.get(i)?.clone();
        let (Line::Slide(n) | Line::Change(n, _)) = line;
        let slide = self.found.get(n)?;
        let theirs = &self.other.as_ref()?.pres;
        let view = self.view.upgrade()?;
        let ours = view.read(cx).editor.presentation();
        let (text, button): (String, Option<&'static str>) = match (&line, slide) {
            (Line::Change(_, k), SlideChange::Changed { changes, .. }) => {
                let c = changes.get(*k)?;
                (words(c), c.alone.then_some("Accept"))
            }
            (_, SlideChange::Changed { ours: id, .. }) => (title(ours, *id), Some("Accept All")),
            (_, SlideChange::Added { theirs: id }) => {
                (format!("New: {}", title(theirs, *id)), Some("Insert"))
            }
            (_, SlideChange::Deleted { ours: id }) => {
                (format!("Not there: {}", title(ours, *id)), Some("Delete"))
            }
            (_, SlideChange::Moved { ours: id, .. }) => {
                (format!("Moved: {}", title(ours, *id)), Some("Move"))
            }
        };
        let head = matches!(line, Line::Slide(_));
        let (to_show, to_accept) = (line.clone(), line);
        let text = SharedString::from(text);
        Some(
            div()
                .id(("compare", i))
                .named_as(gpui::Role::Button, text.clone())
                .h(gpx(ROW))
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .cursor_pointer()
                .hover(|s| s.bg(rgb(theme::HOVER)))
                .when(head, |d| d.font_weight(FontWeight::SEMIBOLD))
                .when(!head, |d| d.pl_6())
                .child(div().flex_1().min_w_0().truncate().child(text))
                .children(button.map(|b| {
                    small_button(("compare-accept", i), b, false).on_click(cx.listener(
                        move |this, _, w, cx| {
                            cx.stop_propagation();
                            this.accept(&to_accept, w, cx);
                        },
                    ))
                }))
                .on_click(cx.listener(move |this, _, w, cx| this.show(&to_show, w, cx))),
        )
    }
}

impl Render for ComparePane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let browse = small_button("compare-browse", "Browse\u{2026}", self.other.is_none())
            .on_click(cx.listener(|this, _, w, cx| this.browse(w, cx)));
        let body = div()
            .size_full()
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .gap_2()
            .pb_3()
            .text_size(gpx(13.))
            .text_color(rgb(theme::TEXT))
            .child(div().flex().px_3().child(browse));
        if let Some(note) = &self.note {
            return body.child(div().px_3().child(muted(note.clone())));
        }
        let Some(other) = &self.other else {
            return body.child(div().px_3().child(muted(
                "Choose another version of this presentation. What is different there is \
                 listed here, and you take what you want.",
            )));
        };
        let said = match self.found.len() {
            0 if self.seen.is_none() => format!("Comparing with {}\u{2026}", other.name),
            0 => format!("{} has nothing different.", other.name),
            _ => format!("{} has this different:", other.name),
        };
        let rows = uniform_list(
            "compare-lines",
            self.lines.len(),
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                range.filter_map(|i| this.row(i, cx)).collect::<Vec<_>>()
            }),
        );
        body.child(div().px_3().child(muted(said)))
            .child(rows.flex_1().min_h_0())
    }
}

impl SlidesView {
    pub(super) fn toggle_compare_pane(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if pane::is_shown(PANE, w, cx) {
            return pane::hide(PANE, w, cx);
        }
        let this: Entity<Self> = cx.entity();
        // The pane asks where the page is, which is being changed here.
        w.defer(cx, move |w, cx| {
            let view = cx.new(|cx| {
                let watch = cx.observe(&this, |pane: &mut ComparePane, _, cx| {
                    pane.compare(PAUSE, cx);
                });
                ComparePane {
                    view: this.downgrade(),
                    focus: cx.focus_handle(),
                    other: None,
                    note: None,
                    found: Vec::new(),
                    lines: Vec::new(),
                    seen: None,
                    work: None,
                    _watch: Some(watch),
                }
            });
            let page = this.focus_handle(cx);
            view.update(cx, |v, cx| v.browse(w, cx));
            let pane = Pane::new(PANE, "Compare", "columns-2", view, cx);
            pane::show(pane.on_close(move |w, cx| w.focus(&page, cx)), w, cx);
        });
    }
}
