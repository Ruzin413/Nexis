//! The Reuse Slides pane: another presentation in small pictures. A click
//! takes a slide of it.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ed_model::slides::{Presentation, SlideId};
use ed_pptx::Reused;
use ed_render::Point;
use ed_slides::SlideEditor;
use ed_slides::reuse::SlidePlace;
use ed_ui::controls::{check, muted, small_button};
use ed_ui::pane::{self, Pane};
use ed_ui::theme::{self, rgb};
use gpui::{
    App, AppContext, Bounds, ContentMask, Context, Entity, EventEmitter, FocusHandle, Focusable,
    PathPromptOptions, Pixels, SharedString, WeakEntity, Window, canvas, div, prelude::*,
    px as gpx, uniform_list,
};

use super::SlidesView;
use crate::files::disk::{self, FileKind};
use crate::paint::Painter;
use crate::view::AppShaper;

const PANE: &str = "slide-reuse";
const WIDTH: f32 = 208.0;
const LABEL: f32 = 26.0;

/// Asks for slides of another file to be put after the one shown.
#[derive(Clone)]
pub struct TakeSlides {
    pub name: SharedString,
    pub file: Arc<Vec<u8>>,
    pub which: Vec<usize>,
    pub keep_design: bool,
    pub place: SlidePlace,
}

impl EventEmitter<TakeSlides> for SlidesView {}

struct Other {
    name: SharedString,
    file: Arc<Vec<u8>>,
    editor: SlideEditor<AppShaper>,
    painter: Painter,
}

struct ReusePane {
    view: WeakEntity<SlidesView>,
    focus: FocusHandle,
    keep_design: bool,
    other: Option<Other>,
    /// What went wrong, or what goes on.
    note: Option<SharedString>,
}

impl Focusable for ReusePane {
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

impl ReusePane {
    fn browse(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let paths = ed_ui::outside::pick(
            PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some("Choose a presentation".into()),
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
            let _ = this.update_in(cx, |this, w, cx| this.open(path, w, cx));
        })
        .detach();
    }

    fn open(&mut self, path: PathBuf, w: &mut Window, cx: &mut Context<Self>) {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let name = SharedString::from(name.into_owned());
        self.note = Some(format!("Opening {name}\u{2026}").into());
        cx.notify();
        cx.spawn_in(w, async move |this, cx| {
            let work = cx.background_executor().spawn(async move { read(&path) });
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok((bytes, pres)) => {
                        this.note = None;
                        this.other = Some(Other {
                            name,
                            file: Arc::new(bytes),
                            editor: SlideEditor::new(crate::shaper(), pres),
                            painter: Painter::new(crate::options::GlyphMode::Atlas),
                        });
                    }
                    Err(why) => this.note = Some(format!("{name} cannot be read. {why}").into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn take(&self, which: Vec<usize>, w: &mut Window, cx: &mut Context<Self>) {
        let (Some(other), Some(view)) = (&self.other, self.view.upgrade()) else {
            return;
        };
        let ask = TakeSlides {
            name: other.name.clone(),
            file: other.file.clone(),
            which,
            keep_design: self.keep_design,
            place: SlidePlace::Here,
        };
        view.update(cx, |_, cx| cx.emit(ask));
        let page = view.focus_handle(cx);
        w.focus(&page, cx);
    }

    fn picture(&mut self, i: usize, at: Bounds<Pixels>, w: &mut Window, cx: &mut App) {
        let Some(Other {
            editor, painter, ..
        }) = &mut self.other
        else {
            return;
        };
        let scale = at.size.width.as_f32() / editor.slide_size().0.max(1.0);
        let list = editor.slide_list(i, scale, Point::new(0.0, 0.0), false);
        let media = Some(&editor.presentation().media);
        w.with_content_mask(Some(ContentMask { bounds: at }), |w| {
            painter.paint(&list, at.origin, editor.shaper(), media, w, cx);
        });
    }

    fn row(&self, i: usize, height: f32, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let title = self.other.as_ref().and_then(|o| {
            let pres = o.editor.presentation();
            pres.slide(*pres.slide_ids().get(i)?)?.title()
        });
        let title = title.unwrap_or_default().replace(['\n', '\u{b}'], " ");
        let label = SharedString::from(format!("{}  {title}", i + 1));
        let this = cx.entity();
        let picture = canvas(
            |_, _, _| (),
            move |at, _, w, cx| this.update(cx, |this, cx| this.picture(i, at, w, cx)),
        );
        div().h(gpx(height + LABEL + 8.)).child(
            div()
                .id(("reuse-slide", i))
                .w(gpx(WIDTH + 2.))
                .cursor_pointer()
                .child(
                    div()
                        .border_1()
                        .border_color(rgb(theme::BORDER))
                        .hover(|s| s.border_color(rgb(theme::FOCUS)))
                        .child(picture.w(gpx(WIDTH)).h(gpx(height))),
                )
                .child(div().h(gpx(LABEL)).pt_1().truncate().child(label))
                .on_click(cx.listener(move |this, _, w, cx| this.take(vec![i], w, cx))),
        )
    }
}

impl Render for ReusePane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let browse = small_button("reuse-browse", "Browse\u{2026}", self.other.is_none());
        let body = div()
            .size_full()
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .gap_2()
            .px_3()
            .pb_3()
            .text_size(gpx(13.))
            .text_color(rgb(theme::TEXT));
        let count = self.other.as_ref().map(|o| o.editor.slide_count());
        let bar = div()
            .flex()
            .items_center()
            .gap_1()
            .child(browse.on_click(cx.listener(|this, _, w, cx| this.browse(w, cx))))
            .when(count.is_some_and(|n| n > 0), |d| {
                let all = small_button("reuse-all", "Insert All", false);
                d.child(all.on_click(cx.listener(move |this, _, w, cx| {
                    this.take((0..count.unwrap_or(0)).collect(), w, cx);
                })))
            });
        let body = body
            .child(bar)
            .children(self.note.clone().map(muted))
            .child(
                check(
                    "reuse-design",
                    "Keep the design they have",
                    self.keep_design,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.keep_design = !this.keep_design;
                    cx.notify();
                })),
            );
        let Some(other) = &self.other else {
            return body.child(muted(
                "Choose a presentation. Then click the slides you want to have here.",
            ));
        };
        let (sw, sh) = other.editor.slide_size();
        let height = (WIDTH * sh / sw.max(1.0)).clamp(20.0, 400.0);
        let rows = uniform_list(
            "reuse-slides",
            count.unwrap_or(0),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range.map(|i| this.row(i, height, cx)).collect::<Vec<_>>()
            }),
        );
        body.child(
            div()
                .truncate()
                .text_color(rgb(theme::MUTED))
                .child(other.name.clone()),
        )
        .child(rows.flex_1().min_h_0())
    }
}

impl SlidesView {
    pub(super) fn toggle_reuse_pane(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if pane::is_shown(PANE, w, cx) {
            return pane::hide(PANE, w, cx);
        }
        let this: Entity<Self> = cx.entity();
        let weak = this.downgrade();
        // The pane asks where the page is, which is being changed here.
        w.defer(cx, move |w, cx| {
            let view = cx.new(|cx| ReusePane {
                view: weak,
                focus: cx.focus_handle(),
                keep_design: false,
                other: None,
                note: None,
            });
            let page = this.focus_handle(cx);
            let pane = Pane::new(PANE, "Reuse Slides", "folder-open", view, cx);
            pane::show(pane.on_close(move |w, cx| w.focus(&page, cx)), w, cx);
        });
    }

    /// What slides taken elsewhere go into: the presentation, the slide they
    /// follow and the number of changes so far.
    pub fn ready_to_take(
        &mut self,
        cx: &mut Context<Self>,
    ) -> (Presentation, Option<SlideId>, u64) {
        self.close_masters(cx);
        let e = &self.editor;
        (e.presentation().clone(), e.current_slide(), e.changes())
    }

    pub fn put_taken(
        &mut self,
        taken: Reused,
        place: SlidePlace,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let r = self
            .editor
            .insert_slides(taken.slides, taken.pages, taken.media, place);
        self.report(r, w, cx);
    }
}
