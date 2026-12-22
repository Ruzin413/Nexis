//! A slide laid out: what it draws, in slide pixels (96 per inch), and
//! where its shapes and their text are, for hit tests and the caret.
//!
//! [`Renderer`] keeps one [`SlideScene`] per slide and lays a slide out
//! again only when its content (or, with fields, its number) changed.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;

use ed_model::doc::{Color as ModelColor, Inline, ThemeColor};
use ed_model::slides::{
    Background, Clock, Fill, FillDetail, LineEnds, Paint, PlaceholderKind, Presentation, Shadow,
    ShadowSetting, Shape, ShapeId, ShapeKind, SlideCell, SlideId, SlidePara, SlideTable, TextBody,
    TextLoc, Transform,
};
use ed_render::{Affine, Color, DisplayList, Item, PathCmd, Point, Rect, Scale};
use ed_text::Shaper;

use crate::Fonts;
use crate::chart;
use crate::fills;
use crate::form;
use crate::geom;
use crate::text::{self, Request, Source, TextBox, color, px};

const OPAQUE_FILL: Color = Color(0xE4E4E4FF);
const OPAQUE_EDGE: Color = Color(0xA6A6A6FF);
const OPAQUE_TEXT: Color = Color(0x555555FF);
const PROMPT_EDGE: Color = Color(0x9A9A9AFF);
/// PowerPoint's default table style, Medium Style 2 - Accent 1.
pub(crate) const MEDIUM_STYLE_2: &str = "{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}";

/// What a shape is, for handles and editing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoxKind {
    Shape,
    Line,
    Picture,
    Table,
    Opaque,
    /// Shapes grouped together; each is in [`SlideScene::inner`].
    Group,
}

/// A slide's own shape as laid out.
#[derive(Clone, Debug)]
pub struct ShapeBox {
    pub id: ShapeId,
    /// The box before rotation.
    pub frame: Rect,
    /// Clockwise.
    pub degrees: f32,
    pub flip_h: bool,
    pub flip_v: bool,
    pub kind: BoxKind,
    /// Where a line runs, before it is turned.
    pub line: Vec<Point>,
    /// The shape's own text.
    pub text: Option<TextBox>,
    /// Table cells' text, row by row.
    pub cells: Vec<TextBox>,
    /// A placeholder with no text yet.
    pub empty_placeholder: bool,
    /// The group of the slide this shape is in, if any.
    pub group: Option<ShapeId>,
}

/// How a shape is filled and drawn, as the model resolved it.
#[derive(Clone, Copy)]
struct Look<'a> {
    /// 0xRRGGBB; for a gradient or picture, what to use if it cannot be
    /// drawn.
    fill: Option<u32>,
    detail: Option<&'a FillDetail>,
    /// Colour, and width in slide pixels.
    outline: Option<(u32, f32)>,
    dash: Option<&'a str>,
    ends: LineEnds,
    shadow: Option<&'a Shadow>,
}

impl ShapeBox {
    fn new(id: ShapeId, t: Transform) -> Self {
        ShapeBox {
            id,
            frame: Rect::new(px(t.x), px(t.y), px(t.width), px(t.height)),
            degrees: t.rotation as f32 / 60_000.0,
            flip_h: t.flip_h,
            flip_v: t.flip_v,
            kind: BoxKind::Shape,
            line: Vec::new(),
            text: None,
            cells: Vec::new(),
            empty_placeholder: false,
            group: None,
        }
    }

    fn center(&self) -> Point {
        Point::new(
            self.frame.x + self.frame.w / 2.0,
            self.frame.y + self.frame.h / 2.0,
        )
    }

    /// From the unrotated box to the slide.
    pub fn affine(&self) -> Affine {
        Affine::rotation(self.center(), self.degrees, self.flip_h, self.flip_v)
    }

    /// The upright box around it as it is turned.
    pub fn bounds(&self) -> Rect {
        let (f, turn) = (self.frame, self.affine());
        let (r, b) = (f.x + f.w, f.y + f.h);
        let corners = [(f.x, f.y), (r, f.y), (r, b), (f.x, b)];
        let corners = corners.map(|(x, y)| turn.apply(Point::new(x, y)));
        let least = |v: [f32; 4]| v.into_iter().fold(f32::MAX, f32::min);
        let most = |v: [f32; 4]| v.into_iter().fold(f32::MIN, f32::max);
        let (xs, ys) = (corners.map(|p| p.x), corners.map(|p| p.y));
        let (x, y) = (least(xs), least(ys));
        Rect::new(x, y, most(xs) - x, most(ys) - y)
    }

    /// How far the text is turned: on its head in a shape that is mirrored
    /// upside down, as PowerPoint has it.
    fn text_degrees(&self) -> f32 {
        self.degrees + if self.flip_v { 180.0 } else { 0.0 }
    }

    /// From the unrotated text to the slide: text turns but is not
    /// mirrored.
    pub fn text_affine(&self) -> Affine {
        Affine::rotation(self.center(), self.text_degrees(), false, false)
    }

    /// Whether `p` (slide pixels) is on the shape, `tol` pixels around it
    /// counting for thin shapes.
    pub fn hit(&self, p: Point, tol: f32) -> bool {
        let Some(inv) = self.affine().invert() else {
            return false;
        };
        let q = inv.apply(p);
        let f = self.frame;
        if self.kind == BoxKind::Line {
            let mut pieces = self.line.windows(2);
            return pieces.any(|w| distance_to_segment(q, w[0], w[1]) <= tol);
        }
        Rect::new(f.x - tol, f.y - tol, f.w + 2.0 * tol, f.h + 2.0 * tol).contains(q)
    }

    /// The text at `loc`: the shape's own or a cell's.
    pub fn text_at(&self, loc: TextLoc) -> Option<&TextBox> {
        if loc.cell.is_none() {
            return self.text.as_ref();
        }
        self.cells.iter().find(|c| c.loc == Some(loc))
    }
}

fn distance_to_segment(p: Point, a: Point, b: Point) -> f32 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 {
        (((p.x - a.x) * dx + (p.y - a.y) * dy) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (cx, cy) = (a.x + t * dx, a.y + t * dy);
    ((p.x - cx).powi(2) + (p.y - cy).powi(2)).sqrt()
}

/// A slide laid out.
#[derive(Clone, Debug, Default)]
pub struct SlideScene {
    pub width: f32,
    pub height: f32,
    /// Everything the slide shows, back to front.
    pub items: Vec<Item>,
    /// Prompt text and dashed edges of empty placeholders, shown only while
    /// editing, by shape.
    pub prompts: Vec<(ShapeId, Vec<Item>)>,
    /// The slide's own shapes in drawing order.
    pub shapes: Vec<ShapeBox>,
    /// The shapes inside groups, in drawing order, placed on the slide.
    pub inner: Vec<ShapeBox>,
    /// Which of `items` draw each of the slide's own shapes, in order. What
    /// comes before the first is behind them all.
    pub parts: Vec<(ShapeId, Range<usize>)>,
}

impl SlideScene {
    /// The topmost shape at `p`; a group is there where one of its shapes
    /// is.
    pub fn shape_at(&self, p: Point, tol: f32) -> Option<&ShapeBox> {
        self.shapes.iter().rev().find(|s| self.is_at(s, p, tol))
    }

    fn is_at(&self, s: &ShapeBox, p: Point, tol: f32) -> bool {
        match s.kind {
            BoxKind::Group => self.inside_at(s.id, p, tol).is_some(),
            _ => s.hit(p, tol),
        }
    }

    /// Whether `p` is on this shape of the slide.
    pub(crate) fn covers(&self, s: &ShapeBox, p: Point) -> bool {
        self.is_at(s, p, 0.0)
    }

    /// The topmost shape at `p` of those in a group.
    pub fn inside_at(&self, group: ShapeId, p: Point, tol: f32) -> Option<&ShapeBox> {
        self.inner
            .iter()
            .rev()
            .find(|s| s.group == Some(group) && s.hit(p, tol))
    }

    /// A shape of the slide, also one inside a group.
    pub fn shape(&self, id: ShapeId) -> Option<&ShapeBox> {
        self.shapes.iter().chain(&self.inner).find(|s| s.id == id)
    }
}

/// Lays out slides and keeps the results.
pub struct Renderer<S: Shaper> {
    pub(crate) shaper: S,
    pub(crate) fonts: Fonts,
    charts: ed_chart::Cache,
    cache: HashMap<SlideId, (u64, Rc<SlideScene>)>,
    laid_out: u64,
    /// The text being typed in, which is not bent.
    pub(crate) straight: Option<TextLoc>,
}

impl<S: Shaper> Renderer<S> {
    pub fn new(shaper: S) -> Self {
        Renderer {
            shaper,
            fonts: Fonts::default(),
            charts: ed_chart::Cache::default(),
            cache: HashMap::new(),
            laid_out: 0,
            straight: None,
        }
    }

    pub fn shaper(&self) -> &S {
        &self.shaper
    }

    /// How many times a slide was laid out, for tests and measuring.
    pub fn laid_out(&self) -> u64 {
        self.laid_out
    }

    /// Forgets every slide: for a new presentation, whose ids may repeat
    /// the last one's.
    pub fn clear(&mut self) {
        self.cache.clear();
        self.charts.clear();
        self.fonts.clear();
    }

    /// Fonts a slide asked for that were drawn with a stand-in.
    pub fn substituted_fonts(&self) -> Vec<String> {
        self.fonts.substituted()
    }

    /// The slide laid out, from the cache when it has not changed.
    pub fn scene(&mut self, pres: &Presentation, slide: SlideId) -> Option<Rc<SlideScene>> {
        // The pages of the Slide Master view have their layout's id and no
        // number.
        let page = pres.slide(slide)?.layout.0 == slide.0;
        let number = if page {
            0
        } else {
            pres.slide_index(slide)? + 1
        };
        let mut key = content_key(pres, slide, number)?;
        if let Some(loc) = self.straight.filter(|l| l.slide == slide) {
            key ^= loc.shape.0.wrapping_add(1).rotate_left(32);
        }
        if let Some((k, scene)) = self.cache.get(&slide)
            && *k == key
        {
            return Some(scene.clone());
        }
        let scene = Rc::new(self.lay_out(pres, slide, number));
        self.laid_out += 1;
        if self.cache.len() > 4 * pres.slide_ids().len() + 16 {
            self.cache.retain(|id, _| pres.slide(*id).is_some());
        }
        self.cache.insert(slide, (key, scene.clone()));
        Some(scene)
    }

    /// The slide drawn with its top left at `origin`, `scale` window pixels
    /// per slide pixel; `prompts` adds what only the editing view shows,
    /// except on the shape `hide`, whose text is being edited.
    pub fn display_list(
        &mut self,
        pres: &Presentation,
        slide: SlideId,
        scale: f32,
        origin: Point,
        prompts: bool,
        hide: Option<ShapeId>,
    ) -> DisplayList {
        let Some(scene) = self.scene(pres, slide) else {
            return DisplayList::default();
        };
        let s = Scale {
            s: scale,
            dx: origin.x,
            dy: origin.y,
        };
        let mut items = s.items(&scene.items);
        if prompts {
            for (id, p) in &scene.prompts {
                if Some(*id) != hide {
                    items.extend(s.items(p));
                }
            }
        }
        DisplayList { items }
    }

    fn lay_out(&mut self, pres: &Presentation, slide: SlideId, number: usize) -> SlideScene {
        let mut scene = SlideScene {
            width: px(pres.size.width),
            height: px(pres.size.height),
            ..SlideScene::default()
        };
        let page = Rect::new(0.0, 0.0, scene.width, scene.height);
        scene.items.push(Item::Rect {
            rect: page,
            color: color(background_rgb(pres, slide)),
        });
        if let Some(d) = pres.background_detail(slide) {
            let path = geom::rect(page);
            fills::fill(pres, slide, d, &path, true, page, &mut scene.items);
        }
        let Some(s) = pres.slide(slide) else {
            return scene;
        };
        let layout = pres.layouts.get(&s.layout);
        let master = layout.and_then(|l| pres.masters.get(&l.master));
        // The master's and layout's own shapes, behind the slide's.
        let mut decorations: Vec<&Shape> = Vec::new();
        if let (Some(m), Some(l)) = (master, layout)
            && l.show_master_shapes
        {
            decorations.extend(m.shapes.iter().filter(|x| x.placeholder.is_none()));
        }
        if let Some(l) = layout {
            decorations.extend(l.shapes.iter().filter(|x| x.placeholder.is_none()));
        }
        for d in decorations {
            let Some(t) = d.transform else { continue };
            let mut placed = d.clone();
            placed.transform = Some(t);
            for d in placed.flattened() {
                let Some(t) = d.transform else { continue };
                let look = Look {
                    fill: decoration_fill(pres, slide, &d),
                    detail: d.fill_detail.as_ref(),
                    outline: decoration_outline(pres, slide, &d),
                    dash: d.outline.as_ref().and_then(|o| o.dash.as_deref()),
                    ends: d.outline.as_ref().map(|o| o.ends).unwrap_or_default(),
                    shadow: match &d.shadow {
                        Some(ShadowSetting::On(s)) => Some(s),
                        _ => None,
                    },
                };
                let source = Source::Decoration {
                    slide,
                    master,
                    shape: &d,
                };
                self.draw(pres, slide, number, &d, t, look, source, &mut scene);
            }
        }
        for shape in &s.shapes {
            let Some(t) = pres.shape_transform(slide, shape.id) else {
                continue;
            };
            let first = scene.items.len();
            if shape.group.is_none() {
                self.draw_own(pres, slide, number, shape, t, &mut scene);
                scene.parts.push((shape.id, first..scene.items.len()));
                continue;
            }
            let from = scene.shapes.len();
            for x in shape.flattened() {
                if let Some(t) = x.transform {
                    self.draw_own(pres, slide, number, &x, t, &mut scene);
                }
            }
            scene.parts.push((shape.id, first..scene.items.len()));
            for mut b in scene.shapes.split_off(from) {
                b.group = Some(shape.id);
                scene.inner.push(b);
            }
            scene.shapes.push(ShapeBox {
                kind: BoxKind::Group,
                ..ShapeBox::new(shape.id, t)
            });
        }
        scene
    }

    /// Draws a shape of the slide, or of a group on it, at `t`.
    fn draw_own(
        &mut self,
        pres: &Presentation,
        slide: SlideId,
        number: usize,
        shape: &Shape,
        t: Transform,
        scene: &mut SlideScene,
    ) {
        let chain = || own_and_inherited(pres, slide, shape);
        let fill = paint_rgb(
            pres,
            slide,
            pres.shape_fill(slide, shape.id),
            chain(),
            |x| x.fill.as_ref(),
        );
        let (line, width) = pres.shape_outline(slide, shape.id);
        let outline = paint_rgb(pres, slide, line, chain(), |x| {
            x.outline.as_ref()?.fill.as_ref()
        })
        .map(|c| (c, px(width).max(0.75)));
        let look = Look {
            fill,
            detail: pres.shape_fill_detail(slide, shape.id),
            outline,
            dash: chain()
                .into_iter()
                .find_map(|x| x.outline.as_ref()?.dash.as_deref()),
            ends: shape.outline.as_ref().map(|o| o.ends).unwrap_or_default(),
            shadow: pres.shape_shadow(slide, shape.id),
        };
        let source = Source::Slide(TextLoc::shape(slide, shape.id));
        self.draw(pres, slide, number, shape, t, look, source, scene);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw(
        &mut self,
        pres: &Presentation,
        slide: SlideId,
        number: usize,
        shape: &Shape,
        t: Transform,
        look: Look<'_>,
        source: Source<'_>,
        scene: &mut SlideScene,
    ) {
        let own = matches!(source, Source::Slide(_));
        let mut bx = ShapeBox::new(shape.id, t);
        let frame = bx.frame;
        let Look { fill, outline, .. } = look;
        // What casts the shadow: the filled outline, if there is one.
        let mut solid: Option<(Vec<PathCmd>, bool)> = None;
        let mut body: Vec<Item> = Vec::new();
        let mut words: Vec<Item> = Vec::new();
        let mut prompts: Vec<Item> = Vec::new();
        match &shape.kind {
            ShapeKind::Auto(a) => {
                let boxed = form::steps(&a.geometry, &shape.form).is_none();
                let parts = form::outlines(&a.geometry, &shape.form, frame);
                if form::is_line(a.geometry.preset_name()) {
                    bx.kind = BoxKind::Line;
                    bx.line = parts
                        .first()
                        .map_or(Vec::new(), |p| fills::flatten(&p.cmds));
                }
                let has_area = |p: &&ed_shapes::Outline| p.fill != ed_shapes::Fill::None;
                let is_line = !parts.iter().any(|p| has_area(&p));
                // A line with nothing set still shows.
                let plain = (is_line && own).then_some((0, 1.0));
                for part in &parts {
                    if let Some(c) = fill.filter(|_| has_area(&part)) {
                        let drawn = look.detail.is_some_and(|d| {
                            fills::fill(pres, slide, d, &part.cmds, boxed, frame, &mut body)
                        });
                        if drawn {
                            body.extend(form::veil(part));
                        } else if boxed {
                            body.push(Item::Rect {
                                rect: frame,
                                color: color(c),
                            });
                        } else {
                            body.push(Item::Path {
                                cmds: part.cmds.clone(),
                                color: color(form::shade(c, part.fill)),
                                stroke: None,
                            });
                        }
                    }
                    if part.stroke
                        && let Some((c, w)) = outline.or(plain)
                    {
                        form::line(&part.cmds, color(c), w, look.dash, look.ends, &mut body);
                    }
                }
                if fill.is_some() && !is_line {
                    let filled = parts.iter().filter(has_area);
                    solid = Some((filled.flat_map(|p| p.cmds.clone()).collect(), boxed));
                }
                let empty = a
                    .text
                    .as_ref()
                    .is_none_or(|t| t.paragraphs.iter().all(|p| p.text.is_empty()));
                let place = form::text_area(a, &shape.form, frame, bx.flip_h != bx.flip_v);
                if let Some(body_text) = &a.text {
                    let tb = text::lay_out(
                        &self.shaper,
                        &mut self.fonts,
                        pres,
                        &Request {
                            source,
                            body: body_text,
                            frame: place,
                            number,
                            color: None,
                            bold: false,
                        },
                    );
                    let props = source.body_props(pres);
                    let straight = own && self.straight == Some(TextLoc::shape(slide, shape.id));
                    if !straight && crate::fancy::is_fancy(&props, body_text) {
                        let to = &mut words;
                        crate::fancy::paint_fancy(
                            &self.shaper,
                            pres,
                            slide,
                            &props,
                            body_text,
                            &tb,
                            to,
                        );
                    } else {
                        text::paint(&self.shaper, &tb, &mut words);
                    }
                    bx.text = Some(tb);
                }
                if own && let Some(ph) = &shape.placeholder {
                    bx.empty_placeholder = empty;
                    if empty && let Some(prompt) = prompt_text(&ph.kind) {
                        let first = a.text.as_ref().and_then(|t| t.paragraphs.first());
                        let mut para = first.cloned().unwrap_or_default();
                        para.text = ed_model::doc::RichText::plain(prompt, para.end.clone());
                        let body_text = TextBody {
                            paragraphs: vec![para],
                            ..a.text.clone().unwrap_or_default()
                        };
                        let tb = text::lay_out(
                            &self.shaper,
                            &mut self.fonts,
                            pres,
                            &Request {
                                source,
                                body: &body_text,
                                frame: place,
                                number,
                                color: None,
                                bold: false,
                            },
                        );
                        text::paint(&self.shaper, &tb, &mut prompts);
                    }
                    if empty {
                        dashed(frame, &mut prompts);
                    }
                }
            }
            ShapeKind::Picture(p) => {
                bx.kind = BoxKind::Picture;
                if let Some(c) = fill {
                    body.push(Item::Rect {
                        rect: frame,
                        color: color(c),
                    });
                }
                body.push(Item::ClippedImage {
                    clip: frame,
                    image: geom::cropped(frame, p.crop),
                    media: p.media.clone(),
                });
                let edge = geom::rect(frame);
                if let Some((c, w)) = outline {
                    form::line(&edge, color(c), w, look.dash, look.ends, &mut body);
                }
                solid = Some((edge, true));
            }
            ShapeKind::Table(table) => {
                bx.kind = BoxKind::Table;
                let cells = self.draw_table(
                    pres, slide, number, shape.id, table, frame, own, &mut body, &mut words,
                );
                // Rows grow with their text, whatever the file says.
                if let Some(c) = cells.first() {
                    let (x, y) = (c.frame.x, c.frame.y);
                    let far = |f: &dyn Fn(Rect) -> f32| {
                        cells.iter().map(|c| f(c.frame)).fold(f32::MIN, f32::max)
                    };
                    bx.frame = Rect::new(x, y, far(&|r| r.x + r.w) - x, far(&|r| r.y + r.h) - y);
                }
                bx.cells = cells;
            }
            ShapeKind::Opaque(o) => {
                bx.kind = BoxKind::Opaque;
                let chart = shape.chart.as_ref().and_then(|part| {
                    let size = (frame.w, frame.h);
                    let theme = chart::theme(pres, slide);
                    self.charts.draw(&part.0, size, theme, &self.shaper)
                });
                if let Some(items) = &chart {
                    let to = Scale {
                        s: 1.0,
                        dx: frame.x,
                        dy: frame.y,
                    };
                    body.extend(to.items(items));
                } else {
                    body.push(Item::Rect {
                        rect: frame,
                        color: OPAQUE_FILL,
                    });
                    body.push(Item::Path {
                        cmds: geom::rect(frame),
                        color: OPAQUE_EDGE,
                        stroke: Some(1.0),
                    });
                    let size = 14.0f32.min(frame.h * 0.6).max(4.0);
                    let shaped = self.shaper.shape(&o.kind, size);
                    if !shaped.glyphs.is_empty() {
                        words.push(Item::Glyphs {
                            origin: Point::new(
                                frame.x + (frame.w - shaped.width).max(0.0) / 2.0,
                                frame.y + frame.h / 2.0 + size * 0.35,
                            ),
                            size,
                            color: OPAQUE_TEXT,
                            glyphs: shaped.glyphs,
                        });
                    }
                }
            }
        }
        let center = bx.center();
        let wrap = |items: Vec<Item>, flips: bool, center: Point| -> Vec<Item> {
            let degrees = if flips { bx.degrees } else { bx.text_degrees() };
            let mirrored = flips && (bx.flip_h || bx.flip_v);
            if items.is_empty() || !mirrored && degrees.rem_euclid(360.0) == 0.0 {
                return items;
            }
            vec![Item::Rotated {
                center,
                degrees,
                flip_h: flips && bx.flip_h,
                flip_v: flips && bx.flip_v,
                items,
            }]
        };
        if let Some(s) = look.shadow
            && !matches!(bx.kind, BoxKind::Table | BoxKind::Opaque)
        {
            // It falls the same way however the shape is turned.
            let (dx, dy) = fills::shadow_offset(s);
            let rgb = pres.rgb(slide, &s.color);
            let to = Scale { s: 1.0, dx, dy };
            let mut cast = |items: Vec<Item>, flips: bool| {
                let moved = to.items(&items);
                scene.items.extend(wrap(moved, flips, to.point(center)));
            };
            match &solid {
                Some((path, boxed)) => cast(fills::cast(s, rgb, path, frame, *boxed), true),
                None => {
                    cast(fills::cast_lines(s, rgb, &body), true);
                    cast(fills::cast_lines(s, rgb, &words), false);
                }
            }
        }
        scene.items.extend(wrap(body, true, center));
        scene.items.extend(wrap(words, false, center));
        if !prompts.is_empty() {
            scene.prompts.push((shape.id, wrap(prompts, false, center)));
        }
        if own {
            scene.shapes.push(bx);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_table(
        &mut self,
        pres: &Presentation,
        slide: SlideId,
        number: usize,
        shape: ShapeId,
        table: &SlideTable,
        frame: Rect,
        own: bool,
        back: &mut Vec<Item>,
        words: &mut Vec<Item>,
    ) -> Vec<TextBox> {
        let styled = table.style.as_deref() == Some(MEDIUM_STYLE_2);
        let header = table.options.iter().any(|o| o == "firstRow");
        let banded = table.options.iter().any(|o| o == "bandRow");
        let accent = |tint: Option<u8>| {
            pres.rgb(
                slide,
                &ModelColor::Theme {
                    color: ThemeColor::Accent1,
                    tint,
                    shade: None,
                },
            )
        };
        let mut xs = vec![frame.x];
        for w in &table.columns {
            xs.push(xs.last().copied().unwrap_or(0.0) + px(*w));
        }
        let cols = table.columns.len();
        let span_w = |c: usize, n: u32| xs[(c + n as usize).min(cols)] - xs[c];
        // A table on a layout resolves as if on the slide; such tables are
        // rare and their text takes the plain styles either way.
        let _ = own;
        let source = |r: usize, c: usize| Source::Slide(TextLoc::cell(slide, shape, r, c));
        let header_text = |r: usize| styled && header && r == 0;
        // Rows grow to fit their text.
        let mut heights: Vec<f32> = table.rows.iter().map(|r| px(r.height)).collect();
        for (r, row) in table.rows.iter().enumerate() {
            for (c, cell) in row.cells.iter().enumerate() {
                if cell.h_merge || cell.v_merge || cell.row_span > 1 {
                    continue;
                }
                let f = Rect::new(xs[c], 0.0, span_w(c, cell.grid_span), 0.0);
                let tb = self.cell_text(pres, number, source(r, c), cell, f, header_text(r));
                let need = tb.height + (tb.inner.y - tb.frame.y) * 2.0;
                heights[r] = heights[r].max(need);
            }
        }
        let mut ys = vec![frame.y];
        for h in &heights {
            ys.push(ys.last().copied().unwrap_or(0.0) + h);
        }
        let rows = table.rows.len();
        let mut boxes = Vec::new();
        for (r, row) in table.rows.iter().enumerate() {
            for (c, cell) in row.cells.iter().enumerate() {
                if cell.h_merge || cell.v_merge {
                    continue;
                }
                let h = ys[(r + cell.row_span as usize).min(rows)] - ys[r];
                let f = Rect::new(xs[c], ys[r], span_w(c, cell.grid_span), h);
                let fill = match &cell.fill {
                    Some(Fill::Solid(col)) => Some(pres.rgb(slide, col)),
                    Some(Fill::None) => None,
                    Some(Fill::Other(raw)) => markup_rgb(pres, slide, raw),
                    None if styled && header && r == 0 => Some(accent(None)),
                    None if styled => {
                        let body_row = r - usize::from(header);
                        Some(if banded && body_row % 2 == 0 {
                            accent(Some(102))
                        } else {
                            accent(Some(51))
                        })
                    }
                    None => None,
                };
                if let Some(col) = fill {
                    back.push(Item::Rect {
                        rect: f,
                        color: color(col),
                    });
                }
                let (edge, width) = if styled {
                    (0xFFFFFF, 1.33)
                } else {
                    (0x7F7F7F, 0.75)
                };
                back.push(Item::Path {
                    cmds: geom::rect(f),
                    color: color(edge),
                    stroke: Some(width),
                });
                let tb = self.cell_text(pres, number, source(r, c), cell, f, header_text(r));
                text::paint(&self.shaper, &tb, words);
                boxes.push(tb);
            }
        }
        boxes
    }

    #[allow(clippy::too_many_arguments)]
    fn cell_text(
        &mut self,
        pres: &Presentation,
        number: usize,
        source: Source<'_>,
        cell: &SlideCell,
        frame: Rect,
        header: bool,
    ) -> TextBox {
        text::lay_out(
            &self.shaper,
            &mut self.fonts,
            pres,
            &Request {
                source,
                body: &cell.text,
                frame,
                number,
                color: header.then_some(0xFFFFFF),
                bold: header,
            },
        )
    }
}

/// What PowerPoint shows in an empty placeholder while editing.
pub fn prompt_text(kind: &PlaceholderKind) -> Option<&'static str> {
    use PlaceholderKind::*;
    Some(match kind {
        Title | CenteredTitle => "Click to add title",
        Subtitle => "Click to add subtitle",
        Body | Object => "Click to add text",
        Picture => "Click to add picture",
        Table => "Click to add table",
        Chart => "Click to add chart",
        Date | Footer | SlideNumber | Header | SlideImage => return None,
        _ => "Click to add text",
    })
}

fn dashed(r: Rect, out: &mut Vec<Item>) {
    let (dash, gap) = (4.0, 3.0);
    let corners = [
        (Point::new(r.x, r.y), Point::new(r.x + r.w, r.y)),
        (Point::new(r.x + r.w, r.y), Point::new(r.x + r.w, r.y + r.h)),
        (Point::new(r.x + r.w, r.y + r.h), Point::new(r.x, r.y + r.h)),
        (Point::new(r.x, r.y + r.h), Point::new(r.x, r.y)),
    ];
    for (a, b) in corners {
        let len = ((b.x - a.x).powi(2) + (b.y - a.y).powi(2)).sqrt();
        if len <= 0.0 {
            continue;
        }
        let (ux, uy) = ((b.x - a.x) / len, (b.y - a.y) / len);
        let mut t = 0.0;
        while t < len {
            let e = (t + dash).min(len);
            out.push(Item::Line {
                from: Point::new(a.x + ux * t, a.y + uy * t),
                to: Point::new(a.x + ux * e, a.y + uy * e),
                width: 0.75,
                color: PROMPT_EDGE,
            });
            t += dash + gap;
        }
    }
}

/// A key that changes when anything drawn on the slide changes.
fn content_key(pres: &Presentation, slide: SlideId, number: usize) -> Option<u64> {
    let s = pres.slide(slide)?;
    let mut h = DefaultHasher::new();
    s.hash(&mut h);
    pres.pages_revision().hash(&mut h);
    pres.size.hash(&mut h);
    pres.colors(slide).hash(&mut h);
    if s.background == Background::Inherit {
        pres.background(slide).hash(&mut h);
        pres.background_detail(slide).hash(&mut h);
    }
    if has_fields(s.shapes.iter()) {
        number.hash(&mut h);
        // Dates in the text; those with a time move with the minute.
        let now = crate::headers::now();
        now.map(|n| Clock { second: 0, ..n }).hash(&mut h);
    }
    Some(h.finish())
}

fn has_fields<'a>(shapes: impl Iterator<Item = &'a Shape>) -> bool {
    let body_has = |t: &TextBody| {
        t.paragraphs.iter().any(|p: &SlidePara| {
            p.text
                .objects
                .iter()
                .any(|o| matches!(o, Inline::Opaque(_)))
        })
    };
    shapes.into_iter().any(|s| match &s.kind {
        _ if s.group.is_some() => {
            let mut found = false;
            for x in s.group.iter().flat_map(|g| &g.shapes) {
                found |= has_fields(std::iter::once(x));
            }
            found
        }
        ShapeKind::Auto(a) => a.text.as_ref().is_some_and(body_has),
        ShapeKind::Table(t) => t
            .rows
            .iter()
            .flat_map(|r| &r.cells)
            .any(|c| body_has(&c.text)),
        _ => false,
    })
}

fn own_and_inherited<'a>(
    pres: &'a Presentation,
    slide: SlideId,
    shape: &'a Shape,
) -> Vec<&'a Shape> {
    let mut v = vec![shape];
    v.extend(pres.inherited(slide, shape.id));
    v
}

/// The colour of a fill as the model resolved it; gradients, pictures and
/// patterns show as their first colour.
fn paint_rgb<'a>(
    pres: &Presentation,
    slide: SlideId,
    paint: Paint,
    chain: Vec<&'a Shape>,
    pick: impl Fn(&'a Shape) -> Option<&'a Fill>,
) -> Option<u32> {
    match paint {
        Paint::None => None,
        Paint::Solid(c) => Some(c),
        Paint::Other => Some(
            chain
                .into_iter()
                .find_map(|s| match pick(s) {
                    Some(Fill::Other(raw)) => markup_rgb(pres, slide, raw),
                    _ => None,
                })
                .unwrap_or(0xD9D9D9),
        ),
    }
}

fn decoration_fill(pres: &Presentation, slide: SlideId, s: &Shape) -> Option<u32> {
    match &s.fill {
        Some(Fill::None) => None,
        Some(Fill::Solid(c)) => Some(pres.rgb(slide, c)),
        Some(Fill::Other(raw)) => Some(markup_rgb(pres, slide, raw).unwrap_or(0xD9D9D9)),
        None => match &s.style {
            Some(st) if st.fill_ref > 0 => st.fill_color.as_ref().map(|c| pres.rgb(slide, c)),
            _ => None,
        },
    }
}

fn decoration_outline(pres: &Presentation, slide: SlideId, s: &Shape) -> Option<(u32, f32)> {
    let width = s
        .outline
        .as_ref()
        .and_then(|o| o.width)
        .map_or(0.75, |w| px(w).max(0.75));
    let c = match s.outline.as_ref().and_then(|o| o.fill.as_ref()) {
        Some(Fill::None) => None,
        Some(Fill::Solid(c)) => Some(pres.rgb(slide, c)),
        Some(Fill::Other(raw)) => markup_rgb(pres, slide, raw),
        None => match &s.style {
            Some(st) if st.line_ref > 0 => st.line_color.as_ref().map(|c| pres.rgb(slide, c)),
            _ => None,
        },
    };
    c.map(|c| (c, width))
}

/// 0xRRGGBB of what shows behind a slide: white unless something sets it.
pub fn background_rgb(pres: &Presentation, slide: SlideId) -> u32 {
    match pres.background(slide) {
        Background::Solid(c) => pres.rgb(slide, &c),
        Background::Other(raw) => markup_rgb(pres, slide, &raw).unwrap_or(0xFFFFFF),
        Background::Inherit => 0xFFFFFF,
    }
}

fn markup_rgb(pres: &Presentation, slide: SlideId, raw: &str) -> Option<u32> {
    markup_color(raw).map(|c| pres.rgb(slide, &c))
}

/// The first colour named in fill markup: a gradient's first stop, a
/// background reference's colour.
pub fn markup_color(raw: &str) -> Option<ModelColor> {
    let mut best: Option<(usize, ModelColor)> = None;
    let mut consider = |at: Option<usize>, c: Option<ModelColor>| {
        if let (Some(at), Some(c)) = (at, c)
            && best.as_ref().is_none_or(|(b, _)| at < *b)
        {
            best = Some((at, c));
        }
    };
    let value = |from: usize, attr: &str| -> Option<String> {
        let rest = raw.get(from..)?;
        let end = rest.find('>')?;
        let tag = &rest[..end];
        let start = tag.find(&format!("{attr}=\""))? + attr.len() + 2;
        let len = tag[start..].find('"')?;
        Some(tag[start..start + len].to_string())
    };
    let srgb = raw.find("srgbClr");
    consider(
        srgb,
        srgb.and_then(|at| value(at, "val"))
            .and_then(|v| u32::from_str_radix(&v, 16).ok())
            .map(ModelColor::Rgb),
    );
    let sys = raw.find("sysClr");
    consider(
        sys,
        sys.and_then(|at| value(at, "lastClr"))
            .and_then(|v| u32::from_str_radix(&v, 16).ok())
            .map(ModelColor::Rgb),
    );
    let scheme = raw.find("schemeClr");
    consider(
        scheme,
        scheme
            .and_then(|at| value(at, "val"))
            .and_then(|v| scheme_color(&v))
            .map(|color| ModelColor::Theme {
                color,
                tint: None,
                shade: None,
            }),
    );
    let preset = raw.find("prstClr");
    consider(
        preset,
        preset
            .and_then(|at| value(at, "val"))
            .and_then(|v| match v.as_str() {
                "black" => Some(0x000000),
                "white" => Some(0xFFFFFF),
                "red" => Some(0xFF0000),
                "blue" => Some(0x0000FF),
                "green" => Some(0x008000),
                "yellow" => Some(0xFFFF00),
                "gray" | "grey" => Some(0x808080),
                _ => None,
            })
            .map(ModelColor::Rgb),
    );
    best.map(|(_, c)| c)
}

fn scheme_color(name: &str) -> Option<ThemeColor> {
    use ThemeColor::*;
    Some(match name {
        "bg1" => Background1,
        "tx1" => Text1,
        "bg2" => Background2,
        "tx2" => Text2,
        "dk1" => Dark1,
        "lt1" => Light1,
        "dk2" => Dark2,
        "lt2" => Light2,
        "accent1" => Accent1,
        "accent2" => Accent2,
        "accent3" => Accent3,
        "accent4" => Accent4,
        "accent5" => Accent5,
        "accent6" => Accent6,
        "hlink" => Hyperlink,
        "folHlink" => FollowedHyperlink,
        _ => return None,
    })
}
