//! Working with whole shapes: selecting, moving, resizing and turning,
//! deleting, copying, stacking order, new shapes and pictures, colours, and
//! guides that snap a moving shape to the slide's centre and other shapes.
//!
//! The geometry of dragging is in [`ed_editor::frame`], for the Word page
//! uses it too.

use ed_model::doc::{Align, CharFormat, Color, Emu, Media, ThemeColor};
use ed_model::slide_ops::SlideOp;
use ed_model::slides::{
    Autofit, BodyProps, Fill, Geometry, Outline, Picture, Shape, ShapeId, ShapeKind, SlideError,
    SlideParaFormat, TextAnchor, TextBody, TextLoc, Transform,
};
use ed_render::Rect;
use ed_text::Shaper;

pub use ed_editor::frame::{Handle, handles, resize, rotation_towards, snap};
pub use ed_editor::picture::{picture_size, picture_type};

use crate::editor::{SlideEditor, View};
use crate::table::{resized, table_ops};
use crate::text::EMU_PER_PX;

pub(crate) fn emu(v: f32) -> Emu {
    (v * EMU_PER_PX).round() as Emu
}

/// Undo merge key for arrow-key nudges.
pub(crate) const NUDGE: u64 = 4;

/// Shapes the ribbon inserts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewShape {
    TextBox,
    Rect,
    RoundRect,
    Ellipse,
    Line,
    /// Any preset, by its name in files; a line can get arrows at its start
    /// and at its end.
    Form {
        preset: &'static str,
        arrows: [bool; 2],
    },
    /// One of [`ed_shapes::icons`].
    Icon(&'static str),
}

impl NewShape {
    /// Drawn from one point to another, not as a box.
    pub fn is_line(self) -> bool {
        match self {
            NewShape::Line => true,
            NewShape::Form { preset, .. } => crate::form::is_line(preset),
            _ => false,
        }
    }
}

/// PowerPoint's look for a new shape: accent 1 with a darker edge.
pub(crate) fn styled(mut s: Shape) -> Shape {
    let accent = |shade| Color::Theme {
        color: ThemeColor::Accent1,
        tint: None,
        shade,
    };
    s.fill = Some(Fill::Solid(accent(None)));
    s.outline = Some(Outline {
        width: Some(12_700),
        fill: Some(Fill::Solid(accent(Some(128)))),
        ..Outline::default()
    });
    s
}

/// Text centred in white, as in a new PowerPoint shape.
pub(crate) fn shape_text() -> TextBody {
    let mut body = TextBody {
        props: BodyProps {
            anchor: Some(TextAnchor::Middle),
            ..BodyProps::default()
        },
        ..TextBody::default()
    };
    body.paragraphs[0].format = SlideParaFormat {
        align: Some(Align::Center),
        ..SlideParaFormat::default()
    };
    body.paragraphs[0].end = CharFormat {
        color: Some(Color::Theme {
            color: ThemeColor::Light1,
            tint: None,
            shade: None,
        }),
        ..CharFormat::default()
    };
    body
}

impl<S: Shaper> SlideEditor<S> {
    pub fn selected_shapes(&self) -> &[ShapeId] {
        &self.deck.view.shapes
    }

    /// Selects these shapes and stops editing text.
    pub fn select_shapes(&mut self, ids: Vec<ShapeId>) {
        self.deck.view.shapes = ids;
        self.deck.view.text = None;
        self.deck.view.cells = None;
        self.reset_typing();
    }

    /// Adds a shape to the selection, or takes it out.
    pub fn toggle_shape(&mut self, id: ShapeId) {
        let mut ids = self.deck.view.shapes.clone();
        match ids.iter().position(|s| *s == id) {
            Some(i) => {
                ids.remove(i);
            }
            None => ids.push(id),
        }
        self.select_shapes(ids);
    }

    pub fn select_all_shapes(&mut self) {
        let ids = self
            .deck
            .view
            .slide
            .and_then(|s| self.deck.pres.slide(s))
            .map(|s| {
                let shown = s.shapes.iter().filter(|x| !x.hidden);
                shown.map(|x| x.id).collect()
            })
            .unwrap_or_default();
        self.select_shapes(ids);
    }

    /// Where a shape of the current slide is, inherited or its own.
    pub fn transform_of(&self, id: ShapeId) -> Option<Transform> {
        self.deck.pres.placed_transform(self.deck.view.slide?, id)
    }

    pub(crate) fn keep_selection(
        &self,
    ) -> impl FnOnce(&ed_model::slides::Presentation, &View) -> View + use<S> {
        |_, v| v.clone()
    }

    /// Moves the selected shapes by `(dx, dy)` EMU. `nudge` joins
    /// consecutive arrow-key moves into one undo step.
    pub fn move_shapes(&mut self, dx: Emu, dy: Emu, nudge: bool) -> Result<(), SlideError> {
        let Some(slide) = self.deck.view.slide else {
            return Ok(());
        };
        if dx == 0 && dy == 0 {
            if !nudge {
                self.history.end_merge();
            }
            return Ok(());
        }
        let places: Vec<(ShapeId, Transform)> = self
            .deck
            .view
            .shapes
            .iter()
            .filter_map(|id| {
                let t = self.transform_of(*id)?;
                let to = Transform {
                    x: t.x + dx,
                    y: t.y + dy,
                    ..t
                };
                Some((*id, to))
            })
            .collect();
        let ops = self.deck.pres.place_shapes(slide, &places)?;
        if !nudge {
            self.history.end_merge();
        }
        let r = self.edit("Move", nudge.then_some(NUDGE), ops, self.keep_selection());
        if !nudge {
            self.history.end_merge();
        }
        r
    }

    /// Gives a shape a new place, size or rotation.
    pub fn set_transform(
        &mut self,
        id: ShapeId,
        t: Transform,
        label: &str,
    ) -> Result<(), SlideError> {
        let Some(slide) = self.deck.view.slide else {
            return Ok(());
        };
        let table = self.deck.pres.shape(slide, id).and_then(Shape::table);
        let ops = match (table, self.transform_of(id)) {
            (Some(table), Some(now)) if (now.width, now.height) != (t.width, t.height) => {
                table_ops(slide, id, t, resized(table, t.width, t.height))
            }
            _ => self.deck.pres.place_shapes(slide, &[(id, t)])?,
        };
        self.history.end_merge();
        self.edit(label, None, ops, self.keep_selection())
    }

    pub fn delete_shapes(&mut self) -> Result<(), SlideError> {
        if self.cell_selection().is_some() {
            return self.empty_cells();
        }
        let Some(slide) = self.deck.view.slide else {
            return Ok(());
        };
        let ops = self
            .deck
            .pres
            .delete_shapes(slide, &self.deck.view.shapes)?;
        self.history.end_merge();
        self.edit("Delete", None, ops, |_, v| View {
            shapes: Vec::new(),
            text: None,
            ..v.clone()
        })
    }

    /// Brings the selected shapes to the front, or sends them to the back,
    /// keeping their order among themselves.
    pub fn restack(&mut self, front: bool) -> Result<(), SlideError> {
        let Some(slide) = self.deck.view.slide else {
            return Ok(());
        };
        let Some(s) = self.deck.pres.slide(slide) else {
            return Ok(());
        };
        let chosen: Vec<ShapeId> = s
            .shapes
            .iter()
            .map(|x| x.id)
            .filter(|id| self.deck.view.shapes.contains(id))
            .collect();
        let last = s.shapes.len().saturating_sub(1);
        let ops: Vec<SlideOp> = if front {
            chosen
                .iter()
                .map(|id| SlideOp::ReorderShape {
                    slide,
                    shape: *id,
                    index: last,
                })
                .collect()
        } else {
            chosen
                .iter()
                .rev()
                .map(|id| SlideOp::ReorderShape {
                    slide,
                    shape: *id,
                    index: 0,
                })
                .collect()
        };
        self.history.end_merge();
        let label = if front {
            "Bring to front"
        } else {
            "Send to back"
        };
        self.edit(label, None, ops, self.keep_selection())
    }

    /// Fill of the selected shapes: a colour, or none.
    pub fn set_fill(&mut self, rgb: Option<u32>) -> Result<(), SlideError> {
        let Some(slide) = self.deck.view.slide else {
            return Ok(());
        };
        let fill = Some(rgb.map_or(Fill::None, |c| Fill::Solid(Color::Rgb(c))));
        let ops = self
            .drawable_selected()
            .into_iter()
            .map(|id| SlideOp::SetFill {
                slide,
                shape: id,
                fill: fill.clone(),
            })
            .collect();
        self.history.end_merge();
        self.edit("Fill", None, ops, self.keep_selection())
    }

    /// Outline of the selected shapes: a colour, or none.
    pub fn set_outline(&mut self, rgb: Option<u32>) -> Result<(), SlideError> {
        let Some(slide) = self.deck.view.slide else {
            return Ok(());
        };
        let mut ops = Vec::new();
        for id in self.drawable_selected() {
            let mut o = self
                .deck
                .pres
                .shape(slide, id)
                .and_then(|s| s.outline.clone())
                .unwrap_or_default();
            o.fill = Some(rgb.map_or(Fill::None, |c| Fill::Solid(Color::Rgb(c))));
            if rgb.is_some() && o.width.is_none() {
                o.width = Some(12_700);
            }
            ops.push(SlideOp::SetOutline {
                slide,
                shape: id,
                outline: Some(o),
            });
        }
        self.history.end_merge();
        self.edit("Outline", None, ops, self.keep_selection())
    }

    /// Selected shapes whose fill and outline can change; for a group, those
    /// in it.
    pub(crate) fn drawable_selected(&self) -> Vec<ShapeId> {
        let Some(slide) = self.deck.view.slide.and_then(|s| self.deck.pres.slide(s)) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for id in &self.deck.view.shapes {
            if let Some(s) = slide.find_shape(*id) {
                s.visit(&mut |x| {
                    if matches!(x.kind, ShapeKind::Auto(_) | ShapeKind::Picture(_)) {
                        out.push(x.id);
                    }
                });
            }
        }
        out
    }

    /// A new shape in `rect` (slide pixels), selected; a text box starts
    /// taking typing.
    pub fn insert_shape(&mut self, kind: NewShape, rect: Rect) -> Result<ShapeId, SlideError> {
        self.insert_shape_with("Insert shape", None, kind, rect)
    }

    /// What follows with the same `merge` is one step with it.
    pub(crate) fn insert_shape_with(
        &mut self,
        label: &str,
        merge: Option<u64>,
        kind: NewShape,
        rect: Rect,
    ) -> Result<ShapeId, SlideError> {
        let Some(slide) = self.deck.view.slide else {
            return Err(SlideError::NoSlide(ed_model::slides::SlideId(0)));
        };
        let id = self.deck.pres.new_shape_id();
        // A box drawn up or to the left: a line points that way.
        let line = kind.is_line();
        let t = Transform {
            flip_h: line && rect.w < 0.0,
            flip_v: line && rect.h < 0.0,
            ..Transform::new(
                emu(rect.x.min(rect.x + rect.w)),
                emu(rect.y.min(rect.y + rect.h)),
                emu(rect.w.abs()),
                emu(rect.h.abs()),
            )
        };
        let shape = match kind {
            NewShape::TextBox => {
                let mut s = Shape::text_box(id, t, "");
                if let ShapeKind::Auto(a) = &mut s.kind
                    && let Some(body) = &mut a.text
                {
                    body.props.autofit = Some(Autofit::Resize);
                }
                s.name = format!("TextBox {}", id.0);
                s
            }
            NewShape::Line => {
                let mut s = Shape::geometry(id, t, Geometry::Line);
                s.outline = Some(Outline {
                    width: Some(12_700),
                    fill: Some(Fill::Solid(Color::Theme {
                        color: ThemeColor::Accent1,
                        tint: None,
                        shade: None,
                    })),
                    ..Outline::default()
                });
                s.name = format!("Straight Connector {}", id.0);
                s
            }
            NewShape::Form { preset, arrows } => crate::form::new_form(id, t, preset, arrows),
            NewShape::Icon(name) => {
                crate::form::new_icon(id, t, name).ok_or(SlideError::NotEditable(id))?
            }
            NewShape::Rect | NewShape::RoundRect | NewShape::Ellipse => {
                let g = match kind {
                    NewShape::Rect => Geometry::Rect,
                    NewShape::RoundRect => Geometry::RoundRect,
                    _ => Geometry::Ellipse,
                };
                let mut s = styled(Shape::geometry(id, t, g));
                if let ShapeKind::Auto(a) = &mut s.kind {
                    a.text = Some(shape_text());
                }
                s.name = format!("Shape {}", id.0);
                s
            }
        };
        let index = self.deck.pres.slide(slide).map_or(0, |s| s.shapes.len());
        self.history.end_merge();
        let text = kind == NewShape::TextBox;
        self.edit(
            label,
            merge,
            vec![SlideOp::InsertShape {
                slide,
                index,
                shape: Box::new(shape),
            }],
            move |_, v| View {
                shapes: vec![id],
                text: text.then(|| {
                    let at = TextLoc::shape(slide, id).at(0, 0);
                    (at, at)
                }),
                ..v.clone()
            },
        )?;
        Ok(id)
    }

    /// Keeps a picture file's bytes in the presentation and gives the key
    /// for it, or an error when it is not a picture that can be shown.
    pub fn add_media(&mut self, bytes: Vec<u8>, name: &str) -> Result<String, SlideError> {
        let Some((mime, ext)) = picture_type(&bytes) else {
            return Err(SlideError::NoMedia(name.to_string()));
        };
        let mut n = 1;
        let key = loop {
            let k = format!("/ppt/media/nexis{n}.{ext}");
            if !self.deck.pres.media.contains_key(&k) {
                break k;
            }
            n += 1;
        };
        // Media is not an edit: an unused picture is left out when saving.
        self.deck.pres.media.insert(
            key.clone(),
            Media {
                content_type: mime.into(),
                bytes: bytes.into(),
            },
        );
        Ok(key)
    }

    /// A picture from a file's bytes, centred on the slide at its own size
    /// (96 pixels per inch), shrunk to fit.
    pub fn insert_picture(&mut self, bytes: Vec<u8>, name: &str) -> Result<ShapeId, SlideError> {
        let Some(slide) = self.deck.view.slide else {
            return Err(SlideError::NoSlide(ed_model::slides::SlideId(0)));
        };
        let (w, h) = picture_size(&bytes).unwrap_or((400, 300));
        let (sw, sh) = self.slide_size();
        let fit = (sw * 0.8 / w.max(1) as f32)
            .min(sh * 0.8 / h.max(1) as f32)
            .min(1.0);
        let (pw, ph) = (w as f32 * fit, h as f32 * fit);
        let key = self.add_media(bytes, name)?;
        let id = self.deck.pres.new_shape_id();
        let mut shape = Shape::new(
            id,
            &format!("Picture {}", id.0),
            ShapeKind::Picture(Picture {
                media: key,
                crop: Default::default(),
                clip: None,
            }),
        );
        shape.description = name.to_string();
        shape.transform = Some(Transform::new(
            emu((sw - pw) / 2.0),
            emu((sh - ph) / 2.0),
            emu(pw),
            emu(ph),
        ));
        let index = self.deck.pres.slide(slide).map_or(0, |s| s.shapes.len());
        self.history.end_merge();
        self.edit(
            "Insert picture",
            None,
            vec![SlideOp::InsertShape {
                slide,
                index,
                shape: Box::new(shape),
            }],
            move |_, v| View {
                shapes: vec![id],
                text: None,
                ..v.clone()
            },
        )?;
        Ok(id)
    }

    /// Copies of the selected shapes, in drawing order.
    pub fn copy_shapes(&self) -> Vec<Shape> {
        let Some(slide) = self.deck.view.slide.and_then(|s| self.deck.pres.slide(s)) else {
            return Vec::new();
        };
        let slide_id = self.deck.view.slide.unwrap_or(ed_model::slides::SlideId(0));
        let mut out = Vec::new();
        for top in &slide.shapes {
            top.visit(&mut |s| {
                if self.deck.view.shapes.contains(&s.id)
                    && let Some(mut s) = self.deck.pres.apart(slide_id, s.id)
                {
                    // Its place on the slide: a placeholder may inherit it, a
                    // shape in a group has it in the group's space.
                    s.transform = self.deck.pres.placed_transform(slide_id, s.id);
                    out.push(s);
                }
            });
        }
        out
    }

    /// Pastes shapes on the current slide with new ids, moved a little when
    /// the same shapes are still there, and selects them.
    pub fn paste_shapes(&mut self, shapes: &[Shape]) -> Result<(), SlideError> {
        let Some(slide) = self.deck.view.slide else {
            return Ok(());
        };
        let Some(s) = self.deck.pres.slide(slide) else {
            return Ok(());
        };
        let mut index = s.shapes.len();
        let overlap = shapes.iter().any(|x| {
            s.shapes
                .iter()
                .any(|y| self.deck.pres.shape_transform(slide, y.id) == x.transform)
        });
        let offset: Emu = if overlap { 152_400 } else { 0 };
        let mut ops = Vec::new();
        let mut ids = Vec::new();
        for shape in shapes {
            let known = |m: &&str| self.deck.pres.media.contains_key(*m);
            if !shape.media().iter().all(known) {
                continue;
            }
            let mut x = shape.clone();
            self.deck.pres.renew_shape_ids(&mut x);
            x.placeholder = None;
            if let Some(t) = &mut x.transform {
                t.x += offset;
                t.y += offset;
            }
            ids.push(x.id);
            ops.push(SlideOp::InsertShape {
                slide,
                index,
                shape: Box::new(x),
            });
            index += 1;
        }
        self.history.end_merge();
        self.edit("Paste", None, ops, move |_, v| View {
            shapes: ids,
            text: None,
            ..v.clone()
        })
    }

    /// Every shape box on the current slide but the selected ones, slide
    /// pixels, unturned: what a moving shape snaps to.
    pub fn snap_targets(&mut self) -> Vec<Rect> {
        let selected = self.deck.view.shapes.clone();
        let Some(scene) = self.scene(self.current()) else {
            return Vec::new();
        };
        // For a shape in a group: the others in it, not the group's own box.
        let groups: Vec<ShapeId> = selected
            .iter()
            .filter_map(|id| scene.shape(*id)?.group)
            .collect();
        let others = scene.shapes.iter().filter(|s| !groups.contains(&s.id));
        let inside = scene
            .inner
            .iter()
            .filter(|s| s.group.is_some_and(|g| groups.contains(&g)));
        others
            .chain(inside)
            .filter(|s| !selected.contains(&s.id))
            .map(|s| s.frame)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use ed_render::Point;

    use super::*;
    use crate::text::px;

    fn t(x: f32, y: f32, w: f32, h: f32) -> Transform {
        Transform::new(emu(x), emu(y), emu(w), emu(h))
    }

    fn near(a: Emu, b: Emu) -> bool {
        (a - b).abs() <= 2
    }

    #[test]
    fn edges_and_corners_resize_from_the_opposite_side() {
        let r = resize(t(100.0, 100.0, 200.0, 100.0), Handle::E, 50.0, 30.0, false);
        assert_eq!(r, t(100.0, 100.0, 250.0, 100.0));
        let r = resize(
            t(100.0, 100.0, 200.0, 100.0),
            Handle::NW,
            -20.0,
            -10.0,
            false,
        );
        assert_eq!(r, t(80.0, 90.0, 220.0, 110.0));
        // Shift keeps 2:1 at a corner.
        let r = resize(t(100.0, 100.0, 200.0, 100.0), Handle::SE, 100.0, 10.0, true);
        assert_eq!(r, t(100.0, 100.0, 300.0, 150.0));
    }

    #[test]
    fn dragging_past_the_other_edge_mirrors() {
        let r = resize(t(100.0, 100.0, 200.0, 100.0), Handle::E, -250.0, 0.0, false);
        assert_eq!((r.x, r.width, r.flip_h), (emu(50.0), emu(50.0), true));
    }

    #[test]
    fn a_turned_shape_keeps_its_opposite_edge() {
        // Turned 90° clockwise, the box's right edge faces down. Dragging
        // the E grip down by 40 widens the box by 40 and moves its centre
        // down by 20, so the left edge (now at the top) stays.
        let mut tr = t(100.0, 100.0, 200.0, 100.0);
        tr.rotation = 90 * 60_000;
        let r = resize(tr, Handle::E, 0.0, 40.0, false);
        assert!(near(r.width, emu(240.0)) && near(r.height, emu(100.0)));
        let (cx, cy) = (px(r.x) + px(r.width) / 2.0, px(r.y) + px(r.height) / 2.0);
        assert!(
            (cx - 200.0).abs() < 0.01 && (cy - 170.0).abs() < 0.01,
            "{cx} {cy}"
        );
    }

    #[test]
    fn line_ends_move_alone() {
        let line = t(0.0, 0.0, 100.0, 50.0);
        let r = resize(line, Handle::End, -150.0, 0.0, false);
        // The start stays at (0, 0); the end is now at (-50, 50).
        assert_eq!((r.x, r.y), (emu(-50.0), 0));
        assert_eq!(
            (r.width, r.height, r.flip_h, r.flip_v),
            (emu(50.0), emu(50.0), true, false)
        );
    }

    #[test]
    fn rotation_follows_the_grip_and_snaps_with_shift() {
        let tr = t(0.0, 0.0, 100.0, 100.0);
        assert_eq!(rotation_towards(tr, Point::new(50.0, -100.0), false), 0);
        assert_eq!(
            rotation_towards(tr, Point::new(150.0, 50.0), false),
            90 * 60_000
        );
        assert_eq!(
            rotation_towards(tr, Point::new(50.0, 200.0), false),
            180 * 60_000
        );
        let r = rotation_towards(tr, Point::new(150.0, 40.0), true);
        assert_eq!(r, 90 * 60_000);
    }

    #[test]
    fn moving_boxes_snap_to_the_centre_and_to_edges() {
        let slide = (1280.0, 720.0);
        // A 100-wide box whose centre lands 3 px right of the slide's.
        let (dx, dy, guides) = snap(
            Rect::new(0.0, 0.0, 100.0, 50.0),
            593.0,
            300.0,
            &[],
            slide,
            5.0,
        );
        assert_eq!(dx, 590.0);
        assert_eq!(dy, 300.0);
        assert_eq!(
            guides,
            vec![(Point::new(640.0, 0.0), Point::new(640.0, 720.0))]
        );
        // Its top lines up with another box's top.
        let other = Rect::new(900.0, 202.0, 50.0, 50.0);
        let (_, dy, guides) = snap(
            Rect::new(0.0, 0.0, 100.0, 50.0),
            10.0,
            200.0,
            &[other],
            slide,
            5.0,
        );
        assert_eq!(dy, 202.0);
        assert_eq!(guides.len(), 1);
        // Too far: nothing snaps.
        let (dx, dy, guides) = snap(
            Rect::new(0.0, 0.0, 10.0, 10.0),
            100.0,
            100.0,
            &[],
            slide,
            5.0,
        );
        assert_eq!((dx, dy, guides.len()), (100.0, 100.0, 0));
    }

    #[test]
    fn a_pasted_title_looks_like_the_one_it_came_from() {
        use ed_model::slides::{TextLoc, TextPos};

        let mut e = SlideEditor::new(ed_text::FakeShaper, ed_pptx::blank().unwrap().0);
        let slide = e.presentation().slide_ids()[0];
        let title = e.presentation().slide(slide).unwrap().shapes[0].id;
        let look = |e: &SlideEditor<ed_text::FakeShaper>, id| {
            let (para, offset) = (0, 0);
            let loc = TextLoc::shape(slide, id);
            let p = e.presentation();
            let at = TextPos { loc, para, offset };
            let format = p.resolve_para(loc, &Default::default());
            let props = p.body_props(slide, id);
            (
                p.char_format(at).unwrap(),
                format,
                props,
                p.shape_fill(slide, id),
            )
        };
        let want = look(&e, title);
        assert!(want.0.size > 36, "{}", want.0.size);
        e.select_shapes(vec![title]);
        let copy = e.copy_shapes();
        e.paste_shapes(&copy).unwrap();
        let new = e.view().shapes[0];
        assert_ne!(new, title);
        let s = e.presentation().slide(slide).unwrap();
        assert_eq!(s.find_shape(new).unwrap().placeholder, None);
        assert_eq!(look(&e, new), want);
        // In a file as well.
        let (_, file) = ed_pptx::blank().unwrap();
        let again = ed_pptx::open(&file.save(e.presentation()).unwrap())
            .unwrap()
            .0;
        let slide = again.slide_ids()[0];
        let last = again.slide(slide).unwrap().shapes.last().unwrap().id;
        let loc = TextLoc::shape(slide, last);
        let (para, offset) = (0, 0);
        let got = again.char_format(TextPos { loc, para, offset }).unwrap();
        assert_eq!(got.size, want.0.size);
    }

    #[test]
    fn picture_headers_give_type_and_size() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend(640u32.to_be_bytes());
        png.extend(480u32.to_be_bytes());
        assert_eq!(picture_type(&png), Some(("image/png", "png")));
        assert_eq!(picture_size(&png), Some((640, 480)));
        let jpeg = [
            0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 0, 0, 0xFF, 0xC0, 0, 11, 8, 1, 44, 2, 88, 3, 0, 0, 0,
        ];
        assert_eq!(picture_size(&jpeg), Some((600, 300)));
        assert_eq!(picture_type(b"hello"), None);
        assert_eq!(picture_size(b"\x89PNG\r\n\x1a\n"), None);
    }
}
