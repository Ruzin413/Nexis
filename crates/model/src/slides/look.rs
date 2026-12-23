//! Gradient and picture fills, shadows, transitions, links and groups.

use std::sync::Arc;

use super::*;
use crate::doc::Link;

/// Fully opaque, in 1000ths of a percent.
pub const OPAQUE: u32 = 100_000;

/// The deepest nesting of groups the model holds.
pub const MAX_GROUP_DEPTH: usize = 16;

// ---------------------------------------------------------------------------
// Fills

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct GradientStop {
    /// 0 to 100,000 along the gradient.
    pub position: u32,
    pub color: Color,
    /// Opacity, 0 to [`OPAQUE`].
    pub alpha: u32,
}

impl GradientStop {
    pub fn new(position: u32, color: Color) -> Self {
        GradientStop {
            position,
            color,
            alpha: OPAQUE,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GradientShape {
    /// Along a line, clockwise from left-to-right in 60,000ths of a degree:
    /// 5,400,000 runs from top to bottom.
    Linear {
        angle: i32,
    },
    /// Circles, rectangles or the shape's own outline, growing from the
    /// centre.
    Circle,
    Rectangle,
    Outline,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Gradient {
    /// At least two.
    pub stops: Vec<GradientStop>,
    pub shape: GradientShape,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PictureFill {
    /// Key into [`Presentation::media`].
    pub media: String,
    pub crop: Crop,
    /// Repeated at its own size instead of stretched.
    pub tile: bool,
    /// Opacity, 0 to [`OPAQUE`].
    pub alpha: u32,
}

/// What a [`Fill::Other`] or [`Background::Other`] holds, when the model
/// knows it. It is kept beside the fill, which keeps the file's markup; a
/// fill made in the editor has no markup of its own.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum FillDetail {
    Gradient(Gradient),
    Picture(PictureFill),
}

impl FillDetail {
    /// A gradient between two colours.
    pub fn gradient(from: Color, to: Color, shape: GradientShape) -> Self {
        FillDetail::Gradient(Gradient {
            stops: vec![GradientStop::new(0, from), GradientStop::new(OPAQUE, to)],
            shape,
        })
    }

    /// A picture stretched over the area.
    pub fn picture(media: &str) -> Self {
        FillDetail::Picture(PictureFill {
            media: media.into(),
            crop: Crop::default(),
            tile: false,
            alpha: OPAQUE,
        })
    }

    /// What a [`Fill::Solid`] of this colour has beside it when one can see
    /// through it: a gradient that does not change.
    pub fn see_through(color: Color, alpha: u32) -> Self {
        let stop = |position| GradientStop {
            alpha,
            ..GradientStop::new(position, color.clone())
        };
        FillDetail::Gradient(Gradient {
            stops: vec![stop(0), stop(100_000)],
            shape: GradientShape::Linear { angle: 0 },
        })
    }

    /// The colour and opacity of [`FillDetail::see_through`].
    pub fn one_color(&self) -> Option<(&Color, u32)> {
        let FillDetail::Gradient(g) = self else {
            return None;
        };
        let first = g.stops.first()?;
        let same = |s: &GradientStop| s.color == first.color && s.alpha == first.alpha;
        g.stops
            .iter()
            .all(same)
            .then_some((&first.color, first.alpha))
    }

    pub fn media(&self) -> Option<&str> {
        match self {
            FillDetail::Picture(p) => Some(&p.media),
            FillDetail::Gradient(_) => None,
        }
    }

    pub(crate) fn check(&self) -> Result<(), SlideError> {
        let ok = match self {
            FillDetail::Gradient(g) => {
                g.stops.len() >= 2
                    && g.stops
                        .iter()
                        .all(|s| s.position <= 100_000 && s.alpha <= OPAQUE)
            }
            FillDetail::Picture(p) => p.alpha <= OPAQUE,
        };
        ok.then_some(()).ok_or(SlideError::BadFill)
    }
}

// ---------------------------------------------------------------------------
// Shadow

/// A shadow behind a shape.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Shadow {
    pub color: Color,
    /// Opacity, 0 to [`OPAQUE`].
    pub alpha: u32,
    pub blur: Emu,
    pub distance: Emu,
    /// Where it falls, clockwise from the right in 60,000ths of a degree.
    pub direction: i32,
}

impl Default for Shadow {
    /// PowerPoint's "Offset: Bottom Right".
    fn default() -> Self {
        Shadow {
            color: Color::Rgb(0),
            alpha: 40_000,
            blur: 50_800,
            distance: 38_100,
            direction: 2_700_000,
        }
    }
}

/// A shape's own shadow setting; a shape without one inherits.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ShadowSetting {
    Off,
    On(Shadow),
}

// ---------------------------------------------------------------------------
// Transitions

/// The way things move on the screen: `Up` comes in from the bottom.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MoveDirection {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TransitionKind {
    /// No effect; the slide can still advance by itself.
    None,
    Fade {
        through_black: bool,
    },
    Push(MoveDirection),
    Wipe(MoveDirection),
    /// Another effect, by its name in the file, with the whole markup.
    Other {
        name: String,
        raw: Arc<str>,
    },
}

/// How a slide appears, and when the show moves on from it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Transition {
    pub kind: TransitionKind,
    /// Milliseconds.
    pub duration: u32,
    /// Whether a click moves on.
    pub on_click: bool,
    /// Moves on by itself after this many milliseconds.
    pub after: Option<u32>,
    pub sound: Option<TransitionSound>,
}

/// What is heard when a slide comes.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TransitionSound {
    /// Nothing any more: the sound of a slide before ends.
    Stop,
    Play {
        /// The name of its file.
        name: String,
        /// Key into [`Presentation::media`].
        media: String,
        /// It starts over until another sound comes.
        repeat: bool,
    },
}

impl TransitionSound {
    pub fn media(&self) -> Option<&str> {
        match self {
            TransitionSound::Stop => None,
            TransitionSound::Play { media, .. } => Some(media),
        }
    }
}

impl Transition {
    pub fn new(kind: TransitionKind) -> Self {
        Transition {
            kind,
            duration: 700,
            on_click: true,
            after: None,
            sound: None,
        }
    }
}

// ---------------------------------------------------------------------------
// Links

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum LinkTarget {
    Url(String),
    /// A file, by its path as the user gave it.
    File(String),
    /// A slide; the link stays with it when slides move, and is left out of
    /// a saved file when the slide is deleted.
    Slide(SlideId),
    NextSlide,
    PreviousSlide,
    FirstSlide,
    LastSlide,
    EndShow,
    /// Anything else, such as a macro, as its markup.
    Other(Arc<str>),
}

/// The jumps a slide show knows, by their action in the file.
const JUMPS: [(&str, LinkTarget); 5] = [
    (
        "ppaction://hlinkshowjump?jump=nextslide",
        LinkTarget::NextSlide,
    ),
    (
        "ppaction://hlinkshowjump?jump=previousslide",
        LinkTarget::PreviousSlide,
    ),
    (
        "ppaction://hlinkshowjump?jump=firstslide",
        LinkTarget::FirstSlide,
    ),
    (
        "ppaction://hlinkshowjump?jump=lastslide",
        LinkTarget::LastSlide,
    ),
    ("ppaction://hlinkshowjump?jump=endshow", LinkTarget::EndShow),
];

const SLIDE_ANCHOR: &str = "slide:";

impl LinkTarget {
    /// The show jump an action names.
    pub fn from_action(action: &str) -> Option<LinkTarget> {
        JUMPS
            .iter()
            .find(|(a, _)| *a == action)
            .map(|(_, t)| t.clone())
    }

    /// The action of a show jump.
    pub fn action(&self) -> Option<&'static str> {
        JUMPS.iter().find(|(_, t)| t == self).map(|(a, _)| *a)
    }

    /// The link to put on text with [`crate::doc::CharProp::Link`]. `None`
    /// for what text cannot hold.
    pub fn text_link(&self) -> Option<Link> {
        let anchor = match self {
            LinkTarget::Url(u) => {
                return Some(Link {
                    url: Some(u.clone()),
                    ..Link::default()
                });
            }
            LinkTarget::Slide(id) => format!("{SLIDE_ANCHOR}{}", id.0),
            other => other.action()?.to_string(),
        };
        Some(Link {
            anchor: Some(anchor),
            ..Link::default()
        })
    }

    /// Where a link on text goes, if it is an address or in the show.
    pub fn of_text(link: &Link) -> Option<LinkTarget> {
        if let Some(u) = &link.url {
            return Some(LinkTarget::Url(u.clone()));
        }
        let a = link.anchor.as_deref()?;
        match a.strip_prefix(SLIDE_ANCHOR) {
            Some(n) => n.parse().ok().map(|n| LinkTarget::Slide(SlideId(n))),
            None => LinkTarget::from_action(a),
        }
    }
}

/// A click on a shape in the slide show.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ShapeLink {
    pub target: LinkTarget,
    pub tooltip: Option<String>,
}

impl ShapeLink {
    pub fn new(target: LinkTarget) -> Self {
        ShapeLink {
            target,
            tooltip: None,
        }
    }

    /// Whether a file can hold the address and the tooltip.
    pub fn check(&self) -> Result<(), SlideError> {
        let url = match &self.target {
            LinkTarget::Url(u) | LinkTarget::File(u) if u.trim().is_empty() => {
                return Err(SlideError::BadLink);
            }
            LinkTarget::Url(u) | LinkTarget::File(u) => u.as_str(),
            _ => "",
        };
        let tip = self.tooltip.as_deref().unwrap_or("");
        match url.chars().chain(tip.chars()).any(|c| !allowed_char(c)) {
            true => Err(SlideError::BadLink),
            false => Ok(()),
        }
    }
}

// ---------------------------------------------------------------------------
// Groups

/// The shapes in a group, back to front. Their transforms are in the
/// group's own space, where `x`, `y`, `width` and `height` is the area that
/// fills the group's box.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Group {
    pub x: Emu,
    pub y: Emu,
    pub width: Emu,
    pub height: Emu,
    pub shapes: Vec<Shape>,
}

const FULL_TURN: i32 = 21_600_000;
/// Far beyond any slide; keeps results of damaged files in range.
const FAR: f64 = 1e12;

fn near(v: f64) -> Emu {
    v.round().clamp(-FAR, FAR) as Emu
}

/// Whether a rotation is nearer to lying on its side than to upright.
fn on_side(rotation: i32) -> bool {
    let r = rotation.rem_euclid(FULL_TURN / 2);
    (2_700_000..8_100_000).contains(&r)
}

impl Transform {
    /// The upright box around the shape as it shows, rotation included.
    pub fn bounds(&self) -> Transform {
        let r = self.rotation.rem_euclid(FULL_TURN / 2);
        if r == 0 {
            return Transform::new(self.x, self.y, self.width, self.height);
        }
        let (w, h) = (self.width as f64, self.height as f64);
        let (bw, bh) = if r == FULL_TURN / 4 {
            (h, w)
        } else {
            let (s, c) = (f64::from(r) / 60_000.0).to_radians().sin_cos();
            (w * c.abs() + h * s.abs(), w * s.abs() + h * c.abs())
        };
        Transform::new(
            near(self.x as f64 + (w - bw) / 2.0),
            near(self.y as f64 + (h - bh) / 2.0),
            near(bw),
            near(bh),
        )
    }

    /// Where `child`, in the space of `group`, shows outside a group whose
    /// own transform is `self`.
    pub fn map_child(&self, group: &Group, child: &Transform) -> Transform {
        let scale = |to: Emu, from: Emu| {
            if from <= 0 || from == to {
                1.0
            } else {
                to as f64 / from as f64
            }
        };
        let (sx, sy) = (
            scale(self.width, group.width),
            scale(self.height, group.height),
        );
        // A shape lying on its side is stretched along its own other axis.
        let (kw, kh) = if on_side(child.rotation) {
            (sy, sx)
        } else {
            (sx, sy)
        };
        let (cw, ch) = (child.width as f64, child.height as f64);
        let (w, h) = (cw * kw, ch * kh);
        // The child's centre from the group's.
        let mut dx =
            (child.x as f64 + cw / 2.0 - group.x as f64) * sx - group.width as f64 * sx / 2.0;
        let mut dy =
            (child.y as f64 + ch / 2.0 - group.y as f64) * sy - group.height as f64 * sy / 2.0;
        let mut rotation = i64::from(child.rotation);
        if self.flip_h {
            dx = -dx;
            rotation = -rotation;
        }
        if self.flip_v {
            dy = -dy;
            rotation = -rotation;
        }
        let turn = self.rotation.rem_euclid(FULL_TURN);
        let (s, c) = match turn {
            0 => (0.0, 1.0),
            5_400_000 => (1.0, 0.0),
            10_800_000 => (0.0, -1.0),
            16_200_000 => (-1.0, 0.0),
            t => (f64::from(t) / 60_000.0).to_radians().sin_cos(),
        };
        let cx = self.x as f64 + self.width as f64 / 2.0 + dx * c - dy * s;
        let cy = self.y as f64 + self.height as f64 / 2.0 + dx * s + dy * c;
        Transform {
            x: near(cx - w / 2.0),
            y: near(cy - h / 2.0),
            width: near(w),
            height: near(h),
            rotation: (rotation + i64::from(turn)).rem_euclid(i64::from(FULL_TURN)) as i32,
            flip_h: child.flip_h != self.flip_h,
            flip_v: child.flip_v != self.flip_v,
        }
    }
}

impl Transform {
    /// The opposite of [`Transform::map_child`]: the place in the space of
    /// `group` of a shape that shows at `placed`.
    pub fn unmap_child(&self, group: &Group, placed: &Transform) -> Transform {
        let scale = |to: Emu, from: Emu| {
            if from <= 0 || to <= 0 || from == to {
                1.0
            } else {
                to as f64 / from as f64
            }
        };
        let (sx, sy) = (
            scale(self.width, group.width),
            scale(self.height, group.height),
        );
        let turn = self.rotation.rem_euclid(FULL_TURN);
        let mut rotation = i64::from(placed.rotation) - i64::from(turn);
        let (s, c) = (f64::from(turn) / 60_000.0).to_radians().sin_cos();
        let cx =
            placed.x as f64 + placed.width as f64 / 2.0 - (self.x as f64 + self.width as f64 / 2.0);
        let cy = placed.y as f64 + placed.height as f64 / 2.0
            - (self.y as f64 + self.height as f64 / 2.0);
        let mut dx = cx * c + cy * s;
        let mut dy = cy * c - cx * s;
        if self.flip_h {
            dx = -dx;
            rotation = -rotation;
        }
        if self.flip_v {
            dy = -dy;
            rotation = -rotation;
        }
        let rotation = rotation.rem_euclid(i64::from(FULL_TURN)) as i32;
        let (kw, kh) = if on_side(rotation) {
            (sy, sx)
        } else {
            (sx, sy)
        };
        let (w, h) = (placed.width as f64 / kw, placed.height as f64 / kh);
        let mx = group.x as f64 + group.width as f64 / 2.0 + dx / sx;
        let my = group.y as f64 + group.height as f64 / 2.0 + dy / sy;
        Transform {
            x: near(mx - w / 2.0),
            y: near(my - h / 2.0),
            width: near(w),
            height: near(h),
            rotation,
            flip_h: placed.flip_h != self.flip_h,
            flip_v: placed.flip_v != self.flip_v,
        }
    }
}

impl Shape {
    /// The shapes of a group placed on the slide, as after ungrouping; a
    /// group inside stays a group. `None` for anything but a group.
    pub fn ungrouped(&self) -> Option<Vec<Shape>> {
        let (group, t) = (self.group.as_deref()?, self.transform?);
        let place = |s: &Shape| Shape {
            transform: s.transform.map(|c| t.map_child(group, &c)),
            ..s.clone()
        };
        Some(group.shapes.iter().map(place).collect())
    }

    /// The shapes to draw: the shape itself, or all that a group holds at
    /// any depth and does not hide, placed on the slide.
    pub fn flattened(&self) -> Vec<Shape> {
        match self.ungrouped() {
            Some(shapes) => {
                let shown = shapes.iter().filter(|s| !s.hidden);
                shown.flat_map(Shape::flattened).collect()
            }
            None => vec![self.clone()],
        }
    }

    /// Calls `f` with the shape and everything inside it.
    pub fn visit<'a>(&'a self, f: &mut dyn FnMut(&'a Shape)) {
        f(self);
        for s in self.group.iter().flat_map(|g| &g.shapes) {
            s.visit(f);
        }
    }

    pub fn visit_mut(&mut self, f: &mut dyn FnMut(&mut Shape)) {
        f(self);
        for s in self.group.iter_mut().flat_map(|g| &mut g.shapes) {
            s.visit_mut(f);
        }
    }

    pub(crate) fn find(&self, id: ShapeId) -> Option<&Shape> {
        if self.id == id {
            return Some(self);
        }
        self.group.as_ref()?.shapes.iter().find_map(|s| s.find(id))
    }

    pub(crate) fn find_mut(&mut self, id: ShapeId) -> Option<&mut Shape> {
        if self.id == id {
            return Some(self);
        }
        self.group
            .as_mut()?
            .shapes
            .iter_mut()
            .find_map(|s| s.find_mut(id))
    }

    /// How many groups deep the shape is; 0 for anything but a group.
    pub(crate) fn depth(&self) -> usize {
        self.group.as_ref().map_or(0, |g| {
            1 + g.shapes.iter().map(Shape::depth).max().unwrap_or(0)
        })
    }

    /// The media the shape and everything in it use.
    pub fn media(&self) -> Vec<&str> {
        let mut out = Vec::new();
        self.visit(&mut |s| {
            if let ShapeKind::Picture(p) = &s.kind {
                out.push(p.media.as_str());
                out.extend(p.clip.as_deref().and_then(Clip::media));
            }
            out.extend(s.fill_detail.as_ref().and_then(FillDetail::media));
        });
        out
    }
}

impl Slide {
    /// A shape by its id, also inside groups.
    pub fn find_shape(&self, id: ShapeId) -> Option<&Shape> {
        self.shapes.iter().find_map(|s| s.find(id))
    }

    /// The shape of the slide itself that `id` is or is inside of.
    pub fn outermost(&self, id: ShapeId) -> Option<&Shape> {
        self.shapes.iter().find(|s| s.find(id).is_some())
    }

    /// The media the slide's shapes, background and transition use.
    pub fn media(&self) -> Vec<&str> {
        let own = self.background_detail.as_ref().and_then(FillDetail::media);
        let sound = self.transition.as_ref().and_then(|t| t.sound.as_ref());
        own.into_iter()
            .chain(sound.and_then(TransitionSound::media))
            .chain(self.shapes.iter().flat_map(Shape::media))
            .collect()
    }
}

impl Presentation {
    /// Gives a copied shape, and everything in it, ids of its own.
    pub fn renew_shape_ids(&mut self, shape: &mut Shape) {
        shape.visit_mut(&mut |s| s.id = self.new_shape_id());
    }

    /// Where a shape shows on the slide, also when it is inside a group.
    pub fn placed_transform(&self, slide: SlideId, shape: ShapeId) -> Option<Transform> {
        fn within(at: &Shape, id: ShapeId, placed: Transform) -> Option<Transform> {
            if at.id == id {
                return Some(placed);
            }
            let group = at.group.as_deref()?;
            group
                .shapes
                .iter()
                .find_map(|s| within(s, id, placed.map_child(group, &s.transform?)))
        }
        let top = self.slide(slide)?.outermost(shape)?;
        within(top, shape, self.shape_transform(slide, top.id)?)
    }

    /// The gradient or picture of the background that shows (see
    /// [`Presentation::background`]).
    pub fn background_detail(&self, slide: SlideId) -> Option<&FillDetail> {
        let s = self.slide(slide)?;
        if s.background != Background::Inherit {
            return s.background_detail.as_ref();
        }
        let layout = self.layouts.get(&s.layout)?;
        if layout.background != Background::Inherit {
            return self.layout_backgrounds.get(&s.layout);
        }
        self.masters.get(&layout.master)?.background_detail.as_ref()
    }

    /// The gradient or picture of the fill that shows (see
    /// [`Presentation::shape_fill`]).
    pub fn shape_fill_detail(&self, slide: SlideId, shape: ShapeId) -> Option<&FillDetail> {
        std::iter::once(self.shape(slide, shape)?)
            .chain(self.inherited(slide, shape))
            .find(|s| s.fill.is_some())?
            .fill_detail
            .as_ref()
    }

    /// The shadow that shows: the shape's, else its placeholder's.
    pub fn shape_shadow(&self, slide: SlideId, shape: ShapeId) -> Option<&Shadow> {
        let setting = std::iter::once(self.shape(slide, shape)?)
            .chain(self.inherited(slide, shape))
            .find_map(|s| s.shadow.as_ref())?;
        match setting {
            ShadowSetting::On(s) => Some(s),
            ShadowSetting::Off => None,
        }
    }
}
