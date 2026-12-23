//! Arranging the selected object with a button: its place on the page, what
//! it lies on, turning, mirroring, its colours; another picture in its
//! place, and pictures as they were at first.

use std::sync::Arc;

use ed_model::doc::{
    Align, Block, Color, Container, Crop, DocError, FromX, FromY, Image, Inline, Media, Place,
    Placement, Pos, Shape, ShapeFill, ShapeLine, Wrap,
};
use ed_model::doc_ops::DocOp;
use ed_text::Shaper;

use super::DocEditor;
use super::core::Core;
use super::objects::extent;
use super::objects_edit::{ObjectSort, is_line, set_placement};
use crate::frame::emu as units;
use crate::picture::{picture_size, picture_type};

/// Where an object goes among those that overlap it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Forward,
    Backward,
    ToFront,
    ToBack,
}

/// Where an object goes between the margins of its page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Center,
    Right,
    Top,
    Middle,
    Bottom,
}

/// Room between orders, so that one fits between two others.
const STEP: u32 = 1024;

impl<S: Shaper> Core<S> {
    /// Every object that is not in the line, the lowest first. Those of the
    /// headers lie below the others whatever they say, so they are left out
    /// unless one is being edited.
    fn stack(&self) -> Vec<(Pos, u32)> {
        let headers = matches!(self.story, Container::Header(_));
        let stories = self.doc.stories().into_iter();
        let stories = stories.filter(|s| matches!(s, Container::Header(_)) == headers);
        let blocks = stories.flat_map(|s| self.doc.blocks_within(s));
        let mut out: Vec<(Pos, u32)> = blocks
            .filter_map(|b| match self.doc.block(b) {
                Some(Block::Paragraph(p)) => Some((b, p)),
                _ => None,
            })
            .flat_map(|(b, p)| {
                let objects = p.text.objects_at();
                objects.filter_map(move |(at, o)| Some((Pos::new(b, at), o.placement()?.order)))
            })
            .collect();
        out.sort_by_key(|o| o.1);
        out
    }

    fn overlap(&mut self, a: Pos, b: Pos) -> bool {
        let (Some(a), Some(b)) = (self.object_frame(a), self.object_frame(b)) else {
            return false;
        };
        a.0 < b.0 + b.2
            && b.0 < a.0 + a.2
            && a.1 < b.1 + f64::from(b.3)
            && b.1 < a.1 + f64::from(a.3)
    }

    fn with_order(&self, at: Pos, order: u32) -> Result<Vec<DocOp>, DocError> {
        let Some(mut object) = self.doc.object_at(at).cloned() else {
            return Err(DocError::NoObject(at));
        };
        let p = object.placement().map(|p| Placement { order, ..p });
        set_placement(&mut object, p);
        self.doc.replace_object(at, object)
    }
}

/// `order` with the one at `i` in another place, and what is above given new
/// numbers where there is no room for it.
fn moved(stack: &[(Pos, u32)], i: usize, to: usize) -> Vec<(Pos, u32)> {
    let mut left = stack.to_vec();
    let mut one = left.remove(i);
    let to = to.min(left.len());
    let below = to.checked_sub(1).map(|b| left[b].1);
    let above = left.get(to).map(|a| a.1);
    one.1 = match (below, above) {
        (Some(b), None) => b.saturating_add(STEP),
        (None, Some(a)) => a / 2,
        (Some(b), Some(a)) => b + (a.saturating_sub(b)) / 2,
        (None, None) => one.1,
    };
    left.insert(to, one);
    for k in 1..left.len() {
        if left[k].1 <= left[k - 1].1 {
            left[k].1 = left[k - 1].1.saturating_add(STEP);
        }
    }
    // Only those that have another number now.
    let was = |p: Pos| stack.iter().find(|s| s.0 == p).map(|s| s.1);
    left.retain(|(p, order)| was(*p) != Some(*order));
    left
}

impl<S: Shaper> DocEditor<S> {
    /// Puts the selected object over or under others. A step passes the
    /// next one that overlaps it, so every click shows.
    pub fn order_object(&mut self, order: Order) -> bool {
        self.core.settle();
        let Some(at) = self.core.chosen_object() else {
            return false;
        };
        let stack = self.core.stack();
        let Some(i) = stack.iter().position(|s| s.0 == at) else {
            return false;
        };
        let to = match order {
            Order::ToFront => stack.len() - 1,
            Order::ToBack => 0,
            Order::Forward => {
                let next = (i + 1..stack.len()).find(|j| self.core.overlap(at, stack[*j].0));
                next.unwrap_or((i + 1).min(stack.len() - 1))
            }
            Order::Backward => {
                let next = (0..i).rev().find(|j| self.core.overlap(at, stack[*j].0));
                next.unwrap_or(i.saturating_sub(1))
            }
        };
        if to == i {
            return false;
        }
        let mut ops = Vec::new();
        for (p, order) in moved(&stack, i, to) {
            match self.core.with_order(p, order) {
                Ok(more) => ops.extend(more),
                Err(_) => return false,
            }
        }
        let label = match order {
            Order::Forward | Order::ToFront => "Bring forward",
            Order::Backward | Order::ToBack => "Send backward",
        };
        self.change(label, ops, at)
    }

    /// Aligns the selected object with the margins, or several with each
    /// other. One in the line is
    /// aligned with its paragraph.
    pub fn align_object(&mut self, side: Side) -> bool {
        if let Some(done) = self.align_many(side) {
            return done;
        }
        let Some(placement) = self.selected_object().map(Inline::placement) else {
            return false;
        };
        if placement.is_none() {
            let align = match side {
                Side::Left => Align::Left,
                Side::Center => Align::Center,
                Side::Right => Align::Right,
                _ => return false,
            };
            self.set_align(align);
            return true;
        }
        self.change_object("Align", |o| {
            let p = o.placement().map(|p| aligned(p, side));
            set_placement(o, p);
        })
    }

    /// Puts the selected object at one of the nine places between the
    /// margins, with text around it.
    pub fn position_object(&mut self, across: Side, down: Side) -> bool {
        let order = self.core.next_order();
        self.change_object("Position", |o| {
            let p = o.placement().unwrap_or(Placement {
                order,
                ..Placement::default()
            });
            let p = aligned(aligned(p, across), down);
            let wrap = match p.wrap {
                Wrap::Front | Wrap::Behind | Wrap::TopAndBottom => Wrap::Square,
                w => w,
            };
            set_placement(o, Some(Placement { wrap, ..p }));
        })
    }

    /// Turns the selected object clockwise by degrees. A chart cannot be
    /// turned or mirrored: its file has no place for that.
    pub fn turn_object(&mut self, degrees: i32) -> bool {
        const FULL: i32 = 360 * 60_000;
        if matches!(
            self.object_sort(),
            Some(ObjectSort::Chart | ObjectSort::Special)
        ) {
            return false;
        }
        self.change_object("Rotate", |o| match o {
            Inline::Image(i) => i.rotation = (i.rotation + degrees * 60_000).rem_euclid(FULL),
            Inline::Shape(s) => s.rotation = (s.rotation + degrees * 60_000).rem_euclid(FULL),
            _ => {}
        })
    }

    /// Mirrors the selected object as it is seen: a turned one is turned
    /// the other way then.
    pub fn flip_object(&mut self, across: bool) -> bool {
        const FULL: i32 = 360 * 60_000;
        if matches!(
            self.object_sort(),
            Some(ObjectSort::Chart | ObjectSort::Special)
        ) {
            return false;
        }
        self.change_object("Flip", |o| {
            let (turn, flip) = match o {
                Inline::Image(i) => (&mut i.rotation, &mut i.flip),
                Inline::Shape(s) => (&mut s.rotation, &mut s.flip),
                _ => return,
            };
            let side = usize::from(!across);
            flip[side] = !flip[side];
            *turn = (-*turn).rem_euclid(FULL);
        })
    }

    /// Moves the selected object a little, with the arrow keys.
    pub fn nudge_object(&mut self, dx: f32, dy: f32) -> bool {
        self.core.settle();
        if let Some(done) = self.nudge_many(dx, dy) {
            return done;
        }
        let Some(at) = self.core.chosen_object() else {
            return false;
        };
        if self
            .core
            .object(at)
            .and_then(Inline::placement)
            .is_none_or(|_| !self.grab_object())
        {
            return false;
        }
        self.drag_object(super::Drag::Move { dx, dy });
        self.drop_object("Move")
    }

    /// Changes the selected shape, or every shape in the selected group.
    pub(super) fn change_shapes(&mut self, label: &'static str, f: impl Fn(&mut Shape)) -> bool {
        self.change_object(label, |o| {
            let Inline::Shape(s) = o else {
                return;
            };
            if s.group.is_none() {
                return f(s);
            }
            s.each_part_mut(&mut |o| match o {
                Inline::Shape(s) if s.group.is_none() => f(s),
                _ => {}
            });
        })
    }

    /// The fill of the selected shape; `None` for none.
    pub fn fill_object(&mut self, color: Option<Color>) -> bool {
        self.change_shapes("Shape fill", |s| {
            if !is_line(s) {
                s.fill = color.clone().map_or(ShapeFill::None, ShapeFill::Solid);
            }
        })
    }

    /// The outline of the selected shape: a colour, `None` for no outline.
    pub fn outline_object(&mut self, color: Option<Color>) -> bool {
        self.change_shapes("Shape outline", |s| {
            let was = s.line.take();
            s.line = color.clone().map(|color| ShapeLine {
                color,
                ..was.unwrap_or(ShapeLine {
                    width: 12_700,
                    ..ShapeLine::default()
                })
            });
        })
    }

    /// How thick the outline of the selected shape is.
    pub fn outline_width(&mut self, width: i64) -> bool {
        self.change_shapes("Outline weight", |s| {
            let line = s.line.get_or_insert_default();
            (line.width, line.themed) = (width, None);
        })
    }

    /// Another form for the selected shape, with everything else as it is.
    pub fn reshape_object(&mut self, form: &str) -> bool {
        self.change_shapes("Change shape", |s| {
            s.form = form.to_string();
            s.adjusts.clear();
            s.custom = None;
        })
    }

    /// What the selected object shows, in words, for people who cannot see
    /// it.
    pub fn describe_object(&mut self, text: &str) -> bool {
        let text = ed_model::doc::clean_text(text);
        self.change_object("Alternative text", |o| match o {
            Inline::Image(i) => i.description = text,
            Inline::Shape(s) => s.description = text,
            _ => {}
        })
    }

    /// Another picture in the place of the selected one, as wide as it.
    /// `false` when the file is not a picture.
    pub fn replace_picture(&mut self, bytes: Vec<u8>, name: &str) -> bool {
        let Some(at) = self.core.chosen_object() else {
            return false;
        };
        let Some(Inline::Image(old)) = self.core.doc.object_at(at).cloned() else {
            return false;
        };
        let Some((kind, ending)) = picture_type(&bytes) else {
            return false;
        };
        let (w, h) = picture_size(&bytes).unwrap_or((4, 3));
        let height = old.width as f64 * f64::from(h.max(1)) / f64::from(w.max(1));
        let key = self.core.doc.new_media_key(ending, 0);
        let new = Image {
            media: key.clone(),
            height: (height as i64).max(1),
            crop: Crop::default(),
            description: name.to_string(),
            ..old
        };
        let mut ops = vec![DocOp::SetMedia {
            key,
            media: Some(Media {
                content_type: kind.into(),
                bytes: Arc::from(bytes),
            }),
        }];
        match self.core.doc.replace_object(at, Inline::Image(new)) {
            Ok(more) => ops.extend(more),
            Err(_) => return false,
        }
        self.change("Change picture", ops, at)
    }

    /// The selected picture uncropped, upright and in its own size, if that
    /// fits between the margins.
    pub fn reset_picture(&mut self) -> bool {
        let Some(Inline::Image(i)) = self.selected_object() else {
            return false;
        };
        let media = self.core.doc.media.get(&i.media);
        let Some((w, h)) = media.and_then(|m| picture_size(&m.bytes)) else {
            return false;
        };
        let room = self.core.sheet(0).column;
        let s = (room / w.max(1) as f32).min(1.0);
        self.change_object("Reset picture", |o| {
            if let Inline::Image(i) = o {
                i.width = units(w as f32 * s).max(1);
                i.height = units(h as f32 * s).max(1);
                (i.crop, i.rotation, i.flip) = (Crop::default(), 0, [false; 2]);
            }
        })
    }

    /// Width and height of the selected object in points.
    pub fn object_size(&self) -> Option<(f32, f32)> {
        let (w, h, ..) = extent(self.selected_object()?)?;
        Some((w * 0.75, h * 0.75))
    }

    /// Another width or height in points. With `keep_ratio`, and one of them
    /// `None`, the other follows.
    pub fn resize_object(
        &mut self,
        width: Option<f32>,
        height: Option<f32>,
        keep_ratio: bool,
    ) -> bool {
        const POINT: f64 = 12_700.0;
        let to = |points: f32| ((f64::from(points) * POINT).round() as i64).clamp(1, 20_116_800);
        self.change_object("Size", |o| {
            let (w, h) = match o {
                Inline::Image(i) => (&mut i.width, &mut i.height),
                Inline::Shape(s) => {
                    s.grow &= height.is_none() && !keep_ratio;
                    (&mut s.width, &mut s.height)
                }
                _ => return,
            };
            let ratio = *h as f64 / (*w).max(1) as f64;
            let new = (width.map(to), height.map(to));
            (*w, *h) = match (new, keep_ratio) {
                ((Some(a), None), true) => (a, ((a as f64 * ratio) as i64).max(1)),
                ((None, Some(b)), true) => (((b as f64 / ratio.max(1e-6)) as i64).max(1), b),
                ((a, b), _) => (a.unwrap_or(*w), b.unwrap_or(*h)),
            };
        })
    }
}

fn aligned(p: Placement, side: Side) -> Placement {
    let across = |x| Placement {
        from_x: FromX::Margin,
        x,
        ..p
    };
    let down = |y| Placement {
        from_y: FromY::Margin,
        y,
        ..p
    };
    match side {
        Side::Left => across(Place::Start),
        Side::Center => across(Place::Center),
        Side::Right => across(Place::End),
        Side::Top => down(Place::Start),
        Side::Middle => down(Place::Center),
        Side::Bottom => down(Place::End),
    }
}
