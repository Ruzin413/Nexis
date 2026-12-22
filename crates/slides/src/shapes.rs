//! Working with whole shapes: selecting, moving, resizing and turning,
//! deleting, copying, stacking order, new shapes and pictures, colours, and
//! guides that snap a moving shape to the slide's centre and other shapes.
//!
//! Geometry the window drags with is plain functions over [`Transform`]s,
//! in EMU, so it is tested without a window.

use ed_model::doc::{Align, CharFormat, Color, Emu, Media, ThemeColor};
use ed_model::slide_ops::SlideOp;
use ed_model::slides::{
    Autofit, BodyProps, Fill, Geometry, Outline, Picture, Shape, ShapeId, ShapeKind, SlideError,
    SlideParaFormat, TextAnchor, TextBody, TextLoc, Transform,
};
use ed_render::{Affine, Point, Rect};
use ed_text::Shaper;

use crate::editor::{SlideEditor, View};
use crate::table::{resized, table_ops};
use crate::text::{EMU_PER_PX, px};

/// Undo merge key for arrow-key nudges.
pub(crate) const NUDGE: u64 = 4;

/// A grip on a selected shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    N,
    S,
    E,
    W,
    NE,
    NW,
    SE,
    SW,
    Rotate,
    /// The ends of a line.
    Start,
    End,
}

/// Shapes the ribbon inserts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewShape {
    TextBox,
    Rect,
    RoundRect,
    Ellipse,
    Line,
}

/// Where a shape's grips are, slide pixels: the unturned box's edges and
/// corners turned with the shape, and the rotation grip above the top.
pub fn handles(
    frame: Rect,
    degrees: f32,
    flip_h: bool,
    flip_v: bool,
    line: bool,
) -> Vec<(Handle, Point)> {
    let c = Point::new(frame.x + frame.w / 2.0, frame.y + frame.h / 2.0);
    let turn = Affine::rotation(c, degrees, flip_h, flip_v);
    let (x0, y0, x1, y1) = (frame.x, frame.y, frame.x + frame.w, frame.y + frame.h);
    if line {
        return vec![
            (Handle::Start, turn.apply(Point::new(x0, y0))),
            (Handle::End, turn.apply(Point::new(x1, y1))),
        ];
    }
    let upright = Affine::rotation(c, degrees, false, false);
    vec![
        (Handle::NW, turn.apply(Point::new(x0, y0))),
        (Handle::N, turn.apply(Point::new(c.x, y0))),
        (Handle::NE, turn.apply(Point::new(x1, y0))),
        (Handle::E, turn.apply(Point::new(x1, c.y))),
        (Handle::SE, turn.apply(Point::new(x1, y1))),
        (Handle::S, turn.apply(Point::new(c.x, y1))),
        (Handle::SW, turn.apply(Point::new(x0, y1))),
        (Handle::W, turn.apply(Point::new(x0, c.y))),
        (Handle::Rotate, upright.apply(Point::new(c.x, y0 - 22.0))),
    ]
}

fn emu(v: f32) -> Emu {
    (v * EMU_PER_PX).round() as Emu
}

/// `t` after dragging `handle` by `(dx, dy)` slide pixels. The opposite
/// side or corner stays where it is, even on a turned shape; `keep_ratio`
/// (Shift) keeps the proportions at corners.
pub fn resize(t: Transform, handle: Handle, dx: f32, dy: f32, keep_ratio: bool) -> Transform {
    let (x, y, w, h) = (px(t.x), px(t.y), px(t.width), px(t.height));
    if matches!(handle, Handle::Start | Handle::End) {
        return move_line_end(t, handle, dx, dy);
    }
    // The drag in the shape's own unturned, unmirrored axes.
    let a = -(t.rotation as f32 / 60_000.0).to_radians();
    let (sin, cos) = a.sin_cos();
    let mut lx = dx * cos - dy * sin;
    let mut ly = dx * sin + dy * cos;
    if t.flip_h {
        lx = -lx;
    }
    if t.flip_v {
        ly = -ly;
    }
    // Box edges relative to the centre.
    let (mut l, mut r, mut tp, mut b) = (-w / 2.0, w / 2.0, -h / 2.0, h / 2.0);
    use Handle::*;
    match handle {
        W | NW | SW => l += lx,
        E | NE | SE => r += lx,
        _ => {}
    }
    match handle {
        N | NW | NE => tp += ly,
        S | SW | SE => b += ly,
        _ => {}
    }
    let corner = matches!(handle, NW | NE | SW | SE);
    if keep_ratio && corner && w > 0.0 && h > 0.0 {
        let s = ((r - l) / w).abs().max(((b - tp) / h).abs());
        let (nw, nh) = (w * s, h * s);
        match handle {
            NW | SW => l = r - nw.copysign(r - l),
            _ => r = l + nw.copysign(r - l),
        }
        match handle {
            NW | NE => tp = b - nh.copysign(b - tp),
            _ => b = tp + nh.copysign(b - tp),
        }
    }
    let (nl, nr) = (l.min(r), l.max(r));
    let (nt, nb) = (tp.min(b), tp.max(b));
    // The new centre, back in slide axes.
    let (mut cx, mut cy) = ((nl + nr) / 2.0, (nt + nb) / 2.0);
    if t.flip_h {
        cx = -cx;
    }
    if t.flip_v {
        cy = -cy;
    }
    let a = (t.rotation as f32 / 60_000.0).to_radians();
    let (sin, cos) = a.sin_cos();
    let (sx, sy) = (cx * cos - cy * sin, cx * sin + cy * cos);
    let (center_x, center_y) = (x + w / 2.0 + sx, y + h / 2.0 + sy);
    let (nw, nh) = (nr - nl, nb - nt);
    Transform {
        x: emu(center_x - nw / 2.0),
        y: emu(center_y - nh / 2.0),
        width: emu(nw).max(0),
        height: emu(nh).max(0),
        // Dragging an edge past the other mirrors the shape.
        flip_h: t.flip_h ^ (r < l),
        flip_v: t.flip_v ^ (b < tp),
        ..t
    }
}

/// A line with one end dragged.
fn move_line_end(t: Transform, handle: Handle, dx: f32, dy: f32) -> Transform {
    let (x0, y0, x1, y1) = (
        px(t.x),
        px(t.y),
        px(t.x) + px(t.width),
        px(t.y) + px(t.height),
    );
    // The line runs between opposite corners, which the flips choose.
    let (mut sx, mut ex) = if t.flip_h { (x1, x0) } else { (x0, x1) };
    let (mut sy, mut ey) = if t.flip_v { (y1, y0) } else { (y0, y1) };
    if handle == Handle::Start {
        sx += dx;
        sy += dy;
    } else {
        ex += dx;
        ey += dy;
    }
    Transform {
        x: emu(sx.min(ex)),
        y: emu(sy.min(ey)),
        width: emu((ex - sx).abs()),
        height: emu((ey - sy).abs()),
        rotation: 0,
        flip_h: ex < sx,
        flip_v: ey < sy,
    }
}

/// The rotation that points the rotation grip of `t` at `p` (slide
/// pixels), in 60,000ths of a degree; `snap` (Shift) rounds to 15°.
pub fn rotation_towards(t: Transform, p: Point, snap: bool) -> i32 {
    let c = Point::new(px(t.x) + px(t.width) / 2.0, px(t.y) + px(t.height) / 2.0);
    // Straight up is 0°, clockwise.
    let mut deg = (p.x - c.x).atan2(c.y - p.y).to_degrees();
    if snap {
        deg = (deg / 15.0).round() * 15.0;
    }
    (deg.rem_euclid(360.0) * 60_000.0).round() as i32 % 21_600_000
}

/// Where a box moving by `(dx, dy)` snaps: to the slide's centre lines and
/// to other boxes' edges and centres, when within `tol`. Returns the
/// adjusted move and the guide lines to draw, slide pixels.
pub fn snap(
    moving: Rect,
    dx: f32,
    dy: f32,
    others: &[Rect],
    slide: (f32, f32),
    tol: f32,
) -> (f32, f32, Vec<(Point, Point)>) {
    let m = Rect::new(moving.x + dx, moving.y + dy, moving.w, moving.h);
    let xs_moving = [m.x, m.x + m.w / 2.0, m.x + m.w];
    let ys_moving = [m.y, m.y + m.h / 2.0, m.y + m.h];
    let mut xs = vec![slide.0 / 2.0];
    let mut ys = vec![slide.1 / 2.0];
    for o in others {
        xs.extend([o.x, o.x + o.w / 2.0, o.x + o.w]);
        ys.extend([o.y, o.y + o.h / 2.0, o.y + o.h]);
    }
    let best = |mine: &[f32; 3], lines: &[f32]| -> Option<(f32, f32)> {
        let mut found: Option<(f32, f32)> = None;
        for &a in mine {
            for &l in lines {
                let d = l - a;
                if d.abs() <= tol && found.is_none_or(|(fd, _)| d.abs() < fd.abs()) {
                    found = Some((d, l));
                }
            }
        }
        found
    };
    let mut guides = Vec::new();
    let (mut ox, mut oy) = (dx, dy);
    if let Some((d, l)) = best(&xs_moving, &xs) {
        ox += d;
        guides.push((Point::new(l, 0.0), Point::new(l, slide.1)));
    }
    if let Some((d, l)) = best(&ys_moving, &ys) {
        oy += d;
        guides.push((Point::new(0.0, l), Point::new(slide.0, l)));
    }
    (ox, oy, guides)
}

/// PowerPoint's look for a new shape: accent 1 with a darker edge.
fn styled(mut s: Shape) -> Shape {
    let accent = |shade| Color::Theme {
        color: ThemeColor::Accent1,
        tint: None,
        shade,
    };
    s.fill = Some(Fill::Solid(accent(None)));
    s.outline = Some(Outline {
        width: Some(12_700),
        fill: Some(Fill::Solid(accent(Some(128)))),
        dash: None,
    });
    s
}

/// Text centred in white, as in a new PowerPoint shape.
fn shape_text() -> TextBody {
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

/// Bytes of a picture file and its MIME type, from its first bytes.
pub fn picture_type(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    Some(if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        ("image/png", "png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        ("image/jpeg", "jpeg")
    } else if bytes.starts_with(b"GIF8") {
        ("image/gif", "gif")
    } else if bytes.starts_with(b"BM") {
        ("image/bmp", "bmp")
    } else {
        return None;
    })
}

/// Width and height in pixels of a PNG, JPEG, GIF or BMP, from its header.
pub fn picture_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let be32 = |i: usize| Some(u32::from_be_bytes(bytes.get(i..i + 4)?.try_into().ok()?));
    let be16 = |i: usize| Some(u16::from_be_bytes(bytes.get(i..i + 2)?.try_into().ok()?) as u32);
    let le16 = |i: usize| Some(u16::from_le_bytes(bytes.get(i..i + 2)?.try_into().ok()?) as u32);
    let le32 = |i: usize| Some(i32::from_le_bytes(bytes.get(i..i + 4)?.try_into().ok()?));
    match picture_type(bytes)?.1 {
        "png" => Some((be32(16)?, be32(20)?)),
        "gif" => Some((le16(6)?, le16(8)?)),
        "bmp" => Some((le32(18)?.unsigned_abs(), le32(22)?.unsigned_abs())),
        _ => {
            // JPEG: walk the markers to a start-of-frame.
            let mut i = 2;
            while i + 9 < bytes.len() {
                if bytes[i] != 0xFF {
                    return None;
                }
                let marker = bytes[i + 1];
                let len = be16(i + 2)? as usize;
                if matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
                    return Some((be16(i + 7)?, be16(i + 5)?));
                }
                i += 2 + len;
            }
            None
        }
    }
}

impl<S: Shaper> SlideEditor<S> {
    pub fn selected_shapes(&self) -> &[ShapeId] {
        &self.deck.view.shapes
    }

    /// Selects these shapes and stops editing text.
    pub fn select_shapes(&mut self, ids: Vec<ShapeId>) {
        self.deck.view.shapes = ids;
        self.deck.view.text = None;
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
            .map(|s| s.shapes.iter().map(|x| x.id).collect())
            .unwrap_or_default();
        self.select_shapes(ids);
    }

    /// Where a shape of the current slide is, inherited or its own.
    pub fn transform_of(&self, id: ShapeId) -> Option<Transform> {
        self.deck.pres.placed_transform(self.deck.view.slide?, id)
    }

    fn keep_selection(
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
        let Some(slide) = self.deck.view.slide else {
            return Err(SlideError::NoSlide(ed_model::slides::SlideId(0)));
        };
        let id = self.deck.pres.new_shape_id();
        // A box drawn up or to the left: a line points that way.
        let line = kind == NewShape::Line;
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
                    dash: None,
                });
                s.name = format!("Straight Connector {}", id.0);
                s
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
            "Insert shape",
            None,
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
                if self.deck.view.shapes.contains(&s.id) {
                    let mut s = s.clone();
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
    use super::*;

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
