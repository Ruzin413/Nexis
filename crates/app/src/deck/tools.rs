//! What helps placing things on the slide: grid, guides, cropping, the
//! format painter, and what the ribbon needs to know.

use std::sync::LazyLock;

use ed_model::slides::{
    AnimationEffect, AnimationKind, AnimationStart, Crop, Edge, FillDetail, MoveDirection,
    SlideError, Transform, Transition, TransitionKind,
};
use ed_render::{Affine, Color, Item, Layer, Point, Rect};
use ed_slides::{Handle, NewShape, TableEdit, px};
use ed_ui::SlideState;
use ed_ui::actions::{EffectStart, ShapeEffect, Side, SlideTheme, SlideTransition, TableCommand};
use gpui::{Context, PathPromptOptions, Window};

use super::{Geometry, SlidesView};

/// Slide pixels between grid lines, and the steps things snap to.
const GRID: f32 = 48.0;
const GRID_STEP: f32 = 8.0;
const GRID_LINE: Color = Color(0x80808038);
const GUIDE_LINE: Color = Color(0xE0592A99);

/// A line across the slide that shapes snap to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Guide {
    pub upright: bool,
    /// Slide pixels from the left or the top.
    pub at: f32,
}

/// What a picked picture file is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PictureFor {
    Slide,
    Fill,
    /// In the place of the selected picture.
    Replace,
    Background {
        all: bool,
    },
    /// It stands for the selected video.
    Poster,
}

fn direction(from: Side) -> MoveDirection {
    match from {
        Side::Left => MoveDirection::Right,
        Side::Right => MoveDirection::Left,
        Side::Top => MoveDirection::Down,
        Side::Bottom => MoveDirection::Up,
    }
}

fn side(d: MoveDirection) -> Side {
    match d {
        MoveDirection::Right => Side::Left,
        MoveDirection::Left => Side::Right,
        MoveDirection::Down => Side::Top,
        MoveDirection::Up => Side::Bottom,
    }
}

fn edge(s: Side) -> Edge {
    match s {
        Side::Left => Edge::Left,
        Side::Right => Edge::Right,
        Side::Top => Edge::Top,
        Side::Bottom => Edge::Bottom,
    }
}

fn shown(kind: &TransitionKind) -> SlideTransition {
    match kind {
        TransitionKind::None => SlideTransition::None,
        TransitionKind::Fade {
            through_black: false,
        } => SlideTransition::Fade,
        TransitionKind::Fade { .. } => SlideTransition::FadeThroughBlack,
        TransitionKind::Push(d) => SlideTransition::Push(side(*d)),
        TransitionKind::Wipe(d) => SlideTransition::Wipe(side(*d)),
        TransitionKind::Other { .. } => SlideTransition::Other,
    }
}

pub(super) fn table_edit(t: TableCommand) -> TableEdit {
    match t {
        TableCommand::RowAbove => TableEdit::RowAbove,
        TableCommand::RowBelow => TableEdit::RowBelow,
        TableCommand::ColumnLeft => TableEdit::ColumnLeft,
        TableCommand::ColumnRight => TableEdit::ColumnRight,
        TableCommand::DeleteRow => TableEdit::DeleteRow,
        TableCommand::DeleteColumn => TableEdit::DeleteColumn,
        TableCommand::DeleteTable => TableEdit::DeleteTable,
        TableCommand::HeaderRow => TableEdit::HeaderRow,
        TableCommand::BandedRows => TableEdit::BandedRows,
    }
}

/// The slide editor's themes as the ribbon shows them.
fn themes() -> &'static [SlideTheme] {
    use ed_slides::looks::{COLOR_THEMES, FONT_THEMES, THEMES};
    static ALL: LazyLock<Vec<SlideTheme>> = LazyLock::new(|| {
        let theme = |(colors, fonts): &(usize, usize)| SlideTheme {
            name: COLOR_THEMES[*colors].0,
            colors: COLOR_THEMES[*colors].1,
            font: FONT_THEMES[*fonts].1,
        };
        THEMES.iter().map(theme).collect()
    });
    &ALL
}

impl SlidesView {
    /// What the ribbon shows as chosen.
    pub fn slide_state(&self) -> SlideState {
        let e = &self.editor;
        let t = e.transition();
        let animation = e.current_animation().map(|i| {
            let a = &e.animations()[i];
            let start = match a.start {
                AnimationStart::OnClick => EffectStart::OnClick,
                AnimationStart::WithPrevious => EffectStart::WithPrevious,
                AnimationStart::AfterPrevious => EffectStart::AfterPrevious,
            };
            (start, a.duration)
        });
        let built = e.built_in();
        SlideState {
            themes: themes(),
            theme: built.theme,
            colors: built.colors,
            fonts: built.fonts,
            hidden: e.is_hidden(e.current()),
            transition: t.map_or(SlideTransition::None, |t| shown(&t.kind)),
            transition_time: t.map_or(700, |t| t.duration),
            on_click: t.is_none_or(|t| t.on_click),
            after: t.and_then(|t| t.after),
            in_table: e.current_table().is_some(),
            can_link: e.can_link(),
            editing: e.editing_text().is_some(),
            shape_selected: !e.selected_shapes().is_empty() || e.editing_text().is_some(),
            picture_selected: e.selected_picture().is_some(),
            cropping: self.cropping,
            painting: self.painting.is_some(),
            notes: self.notes.is_some(),
            sorter: self.sorter.is_some(),
            presenter: self.presenter,
            grid: self.grid,
            guides: self.show_guides,
            animation_pane: self.animation_pane,
            animation,
            review: self.review_state(),
            fancy: self.fancy_state(),
            insert: self.insert_state(),
            pages: self.page_state(),
            view: self.view_state(),
            design: self.design_state(),
            change: self.change_state(),
            effect: self.effect_state(),
            show: self.show_state(),
            object: self.object_state(),
            shape: self.shape_state(),
            table: self.table_state(),
            chart: self.chart_state(),
            clip: self.clip_state(),
            home: self.home_state(),
        }
    }

    // ---- Transitions and animations ----

    /// Changes the current slide's transition. With nothing left to say,
    /// the slide has none.
    pub(super) fn change_transition(
        &mut self,
        change: impl FnOnce(&mut Transition),
    ) -> Result<(), SlideError> {
        let now = self.editor.transition().cloned();
        let mut t = now.unwrap_or_else(|| Transition::new(TransitionKind::None));
        change(&mut t);
        let plain =
            t.kind == TransitionKind::None && t.on_click && t.after.is_none() && t.sound.is_none();
        self.editor.set_transition((!plain).then_some(t), false)
    }

    pub(super) fn choose_transition(&mut self, t: SlideTransition) -> Result<(), SlideError> {
        let kind = match t {
            SlideTransition::None => TransitionKind::None,
            SlideTransition::Fade => TransitionKind::Fade {
                through_black: false,
            },
            SlideTransition::FadeThroughBlack => TransitionKind::Fade {
                through_black: true,
            },
            SlideTransition::Push(s) => TransitionKind::Push(direction(s)),
            SlideTransition::Wipe(s) => TransitionKind::Wipe(direction(s)),
            SlideTransition::Other => return Ok(()),
        };
        self.change_transition(|t| t.kind = kind)
    }

    pub(super) fn transition_to_all(&mut self) -> Result<(), SlideError> {
        let t = self.editor.transition().cloned();
        self.editor.set_transition(t, true)
    }

    pub(super) fn animate(&mut self, effect: ShapeEffect, exit: bool) -> Result<(), SlideError> {
        let effect = match effect {
            ShapeEffect::Appear => AnimationEffect::Appear,
            ShapeEffect::Fade => AnimationEffect::Fade,
            ShapeEffect::Fly(s) => AnimationEffect::Fly(edge(s)),
        };
        let kind = if exit {
            AnimationKind::Exit
        } else {
            AnimationKind::Entrance
        };
        // The list shows what was added.
        self.animation_pane = true;
        self.editor.animate(effect, kind)
    }

    pub(super) fn animation_start(&mut self, start: EffectStart) -> Result<(), SlideError> {
        let Some(i) = self.editor.current_animation() else {
            return Ok(());
        };
        let start = match start {
            EffectStart::OnClick => AnimationStart::OnClick,
            EffectStart::WithPrevious => AnimationStart::WithPrevious,
            EffectStart::AfterPrevious => AnimationStart::AfterPrevious,
        };
        self.editor.set_animation_start(i, start)
    }

    pub(super) fn animation_time(&mut self, ms: u32) -> Result<(), SlideError> {
        match self.editor.current_animation() {
            Some(i) => self.editor.set_animation_time(i, ms),
            None => Ok(()),
        }
    }

    // ---- Format painter ----

    /// Takes the selection's format, or puts away the one taken.
    pub(super) fn toggle_painter(&mut self) {
        self.painting = match self.painting {
            Some(_) => None,
            None => self.editor.copy_format(),
        };
    }

    /// Puts the taken format on what was just clicked or selected.
    pub(super) fn paint_clicked(&mut self) -> Result<(), SlideError> {
        let Some(format) = self.painting.take() else {
            return Ok(());
        };
        // A click in a shape's text means the shape, for a shape's format.
        if let (Some(loc), true) = (self.editor.editing_text(), format.of_shape())
            && self.editor.selected_text().is_empty()
            && loc.cell.is_none()
        {
            self.editor.select_shapes(vec![loc.shape]);
        }
        self.editor.paint_format(&format)
    }

    // ---- Pictures ----

    /// Asks for a picture file for the slide.
    pub fn choose_picture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pick_picture(PictureFor::Slide, window, cx);
    }

    /// Asks for a picture file and puts it where it is wanted.
    pub(super) fn pick_picture(
        &mut self,
        want: PictureFor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let paths = ed_ui::outside::pick(
            PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some("Choose a picture".into()),
            },
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let Some(paths) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let bytes = cx
                .background_executor()
                .spawn(async move { std::fs::read(&path) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                let r = match bytes {
                    Ok(bytes) if bytes.len() <= 64 << 20 => this.use_picture(want, bytes, &name),
                    _ => Err(SlideError::NoMedia(name.clone())),
                };
                if r.is_err() {
                    let detail = format!(
                        "{name} is not a picture Nexis can place. PNG, JPEG, GIF and BMP files work."
                    );
                    let _answer = window.prompt(
                        gpui::PromptLevel::Info,
                        "The picture could not be used",
                        Some(&detail),
                        &["OK"],
                        cx,
                    );
                }
                this.changed(window, cx);
            });
        })
        .detach();
    }

    fn use_picture(
        &mut self,
        want: PictureFor,
        bytes: Vec<u8>,
        name: &str,
    ) -> Result<(), SlideError> {
        let e = &mut self.editor;
        match want {
            PictureFor::Slide => {
                let r = e.insert_picture(bytes, name).map(|_| ());
                self.open_object_tab();
                r
            }
            PictureFor::Replace => e.replace_picture(bytes, name),
            PictureFor::Poster => e.set_poster(bytes, name),
            PictureFor::Fill => {
                let key = e.add_media(bytes, name)?;
                e.fill_with(FillDetail::picture(&key))
            }
            PictureFor::Background { all } => {
                let key = e.add_media(bytes, name)?;
                e.fill_background(FillDetail::picture(&key), all)
            }
        }
    }

    pub(super) fn toggle_crop(&mut self) {
        self.cropping = !self.cropping && self.editor.selected_picture().is_some();
    }

    // ---- Grid and guides ----

    pub(super) fn toggle_guides(&mut self) {
        self.show_guides = !self.show_guides;
        if self.guides.is_empty() {
            let (w, h) = self.editor.slide_size();
            self.guides = vec![
                Guide {
                    upright: true,
                    at: w / 2.0,
                },
                Guide {
                    upright: false,
                    at: h / 2.0,
                },
            ];
        }
    }

    pub(super) fn guide_at(&self, p: Point, tol: f32) -> Option<usize> {
        if !self.show_guides {
            return None;
        }
        self.guides.iter().position(|g| {
            let d = if g.upright { p.x - g.at } else { p.y - g.at };
            d.abs() <= tol
        })
    }

    /// Lines for shapes to snap to, as boxes without a size: far off in the
    /// direction that does not count.
    pub(super) fn guide_targets(&self) -> Vec<Rect> {
        if !self.show_guides {
            return Vec::new();
        }
        let far = -1.0e9;
        let line = |g: &Guide| match g.upright {
            true => Rect::new(g.at, far, 0.0, 0.0),
            false => Rect::new(far, g.at, 0.0, 0.0),
        };
        self.guides.iter().map(line).collect()
    }

    /// A move adjusted so that the box lands on the grid.
    pub(super) fn to_grid(&self, from: Rect, dx: f32, dy: f32) -> (f32, f32) {
        if !self.grid {
            return (dx, dy);
        }
        let to = |at: f32, d: f32| ((at + d) / GRID_STEP).round() * GRID_STEP - at;
        // A drag straight across keeps its height.
        let keep = |d: f32, at: f32| if d == 0.0 { 0.0 } else { to(at, d) };
        (keep(dx, from.x), keep(dy, from.y))
    }

    /// Grid and guide lines over the slide.
    pub(super) fn line_marks(&self, g: &Geometry, items: &mut Vec<Item>) {
        let (w, h) = self.editor.slide_size();
        let to = g.to_element();
        let mut line = |upright: bool, at: f32, color: Color| {
            let (a, b) = if upright {
                (Point::new(at, 0.0), Point::new(at, h))
            } else {
                (Point::new(0.0, at), Point::new(w, at))
            };
            items.push(Item::Line {
                from: to.point(a),
                to: to.point(b),
                width: 1.0,
                color,
            });
        };
        if self.grid {
            let lines = |size: f32| (1..(size / GRID).ceil() as usize).map(|i| i as f32 * GRID);
            lines(w).for_each(|x| line(true, x, GRID_LINE));
            lines(h).for_each(|y| line(false, y, GRID_LINE));
        }
        if self.show_guides {
            for g in &self.guides {
                line(g.upright, g.at, GUIDE_LINE);
            }
        }
    }
}

/// The part of a picture a crop hides, faint, under the slide's drawing.
pub(super) fn crop_ghost(t: Transform, crop: Crop, media: &str) -> Item {
    let f = Rect::new(px(t.x), px(t.y), px(t.width), px(t.height));
    let part = |v: i32| v as f32 / 100_000.0;
    let w = f.w / (1.0 - part(crop.left) - part(crop.right)).max(0.001);
    let h = f.h / (1.0 - part(crop.top) - part(crop.bottom)).max(0.001);
    let whole = Rect::new(f.x - part(crop.left) * w, f.y - part(crop.top) * h, w, h);
    Item::Rotated {
        center: Point::new(f.x + f.w / 2.0, f.y + f.h / 2.0),
        degrees: t.rotation as f32 / 60_000.0,
        flip_h: t.flip_h,
        flip_v: t.flip_v,
        items: vec![Item::Layer(Layer {
            clip: None,
            alpha: 0.35,
            blend: Default::default(),
            items: vec![Item::Image {
                rect: whole,
                media: media.to_string(),
            }],
        })],
    }
}

/// The thick black corner and side marks of a crop.
pub(super) fn crop_marks(frame: Rect, turn: &Affine, scale: f32) -> Vec<Item> {
    let thick = 4.0 / scale;
    let long = (18.0 / scale).min(frame.w / 3.0).min(frame.h / 3.0);
    let (x0, y0, x1, y1) = (frame.x, frame.y, frame.x + frame.w, frame.y + frame.h);
    let (mx, my) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let half = long / 2.0;
    let strokes: [&[(f32, f32)]; 8] = [
        &[(x0, y0 + long), (x0, y0), (x0 + long, y0)],
        &[(x1 - long, y0), (x1, y0), (x1, y0 + long)],
        &[(x1, y1 - long), (x1, y1), (x1 - long, y1)],
        &[(x0 + long, y1), (x0, y1), (x0, y1 - long)],
        &[(mx - half, y0), (mx + half, y0)],
        &[(mx - half, y1), (mx + half, y1)],
        &[(x0, my - half), (x0, my + half)],
        &[(x1, my - half), (x1, my + half)],
    ];
    strokes
        .iter()
        .map(|points| {
            let point = |(i, (x, y)): (usize, &(f32, f32))| {
                let q = turn.apply(Point::new(*x, *y));
                if i == 0 {
                    ed_render::PathCmd::MoveTo(q)
                } else {
                    ed_render::PathCmd::LineTo(q)
                }
            };
            Item::Path {
                cmds: points.iter().enumerate().map(point).collect(),
                color: Color(0x000000FF),
                stroke: Some(thick),
            }
        })
        .collect()
}

/// Whether a handle crops: not the one that turns.
pub(super) fn crops(h: Handle) -> bool {
    !matches!(h, Handle::Rotate | Handle::Start | Handle::End)
}

/// Where a new shape ends when the mouse is at `p`. With `square` boxes get
/// equal sides and lines go straight or at 45 degrees; icons always are
/// square.
pub(super) fn drawn_to(kind: NewShape, start: Point, p: Point, square: bool) -> Point {
    let (w, h) = (p.x - start.x, p.y - start.y);
    let (a, b) = (w.abs(), h.abs());
    let even = Point::new(
        start.x + a.max(b).copysign(w),
        start.y + a.max(b).copysign(h),
    );
    match kind {
        NewShape::Icon(_) => even,
        _ if !square => p,
        _ if !kind.is_line() => even,
        _ if a > 2.0 * b => Point::new(p.x, start.y),
        _ if b > 2.0 * a => Point::new(start.x, p.y),
        _ => even,
    }
}
