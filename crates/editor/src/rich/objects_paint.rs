//! Drawing pictures, charts, shapes and the text in them.
//!
//! While text is painted, the objects in it are only collected, with their
//! place. They are drawn after it: their own text takes the place of what is
//! in [`Core`]'s fields.

use ed_model::doc::{BlockId, BoxId, Container, Inline, Place, Pos, Shape, Wrap};
use ed_render::shape::{turned_bounds, uncropped};
use ed_render::{Affine, Blend, Color, Item, Layer, Point, Rect, Scale, rect_path};
use ed_text::Shaper;

use super::core::Core;
use super::objects::{Float, box_area, extent, frame_in};
use super::objects_form::{draw_shape, dress};
use super::pages::Place as Editing;
use super::paint::Layers;

/// How much of an object shows while another part of the document is edited.
const FADED: f32 = 0.5;
/// Instead of a picture that cannot be drawn.
const EMPTY: Color = Color(0xE4E4E4FF);

/// What is over what: objects behind the text, in its lines, and on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Depth {
    Behind,
    Line,
    Front,
}

/// An object to draw.
#[derive(Clone, Debug)]
pub(crate) struct Drawn {
    pub at: Pos,
    /// Unturned, from the page's left and the viewport's top.
    pub frame: Rect,
    pub depth: Depth,
    pub faded: bool,
    /// Page number and page count for fields in it.
    pub shown: (usize, usize),
}

/// An object in view.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Seen {
    pub at: Pos,
    pub frame: Rect,
    pub degrees: f32,
    pub flip: [bool; 2],
    pub depth: Depth,
    /// It belongs to the part of the document that is edited.
    pub live: bool,
}

/// How something is turned clockwise by degrees, and mirrored.
pub(crate) type Turn = (f32, [bool; 2]);

/// An object with the things in a group, back to front, each with its
/// unturned frame and how it is turned.
pub(crate) fn each_drawn<'a>(
    object: &'a Inline,
    frame: Rect,
    (degrees, flip): Turn,
    f: &mut dyn FnMut(&'a Inline, Rect, Turn),
) {
    let group = match object {
        Inline::Shape(s) if s.group.is_some() => s,
        _ => return f(object, frame, (degrees, flip)),
    };
    for (part, frame, turn) in parts_drawn(group, frame, (degrees, flip)) {
        if !part.is_hidden() {
            each_drawn(part, frame, turn, f);
        }
    }
}

/// The parts of a group, back to front, each with its unturned frame and how
/// it is turned.
pub(crate) fn parts_drawn(
    group: &Shape,
    frame: Rect,
    (degrees, flip): Turn,
) -> Vec<(&Inline, Rect, Turn)> {
    let Some(g) = &group.group else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(g.parts.len());
    let most = frame.w.max(frame.h) * 1000.0;
    let center = Point::new(frame.x + frame.w / 2.0, frame.y + frame.h / 2.0);
    let turn = Affine::rotation(center, degrees, flip[0], flip[1]);
    for part in &g.parts {
        let Some((.., own, mirrored)) = extent(&part.object) else {
            continue;
        };
        let place = g.place(part, frame.w.into(), frame.h.into());
        let [x, y, w, h] = place.map(|v| (v as f32).clamp(-most, most));
        let at = turn.apply(Point::new(frame.x + x + w / 2.0, frame.y + y + h / 2.0));
        let inner = Rect::new(at.x - w / 2.0, at.y - h / 2.0, w, h);
        // In a mirror things turn the other way.
        let own = if flip[0] != flip[1] { -own } else { own };
        let flip = [flip[0] != mirrored[0], flip[1] != mirrored[1]];
        out.push((&part.object, inner, (own + degrees, flip)));
    }
    out
}

/// The shape with the text of box `id` in an object, as it is drawn.
pub(crate) fn drawn_box(
    object: &Inline,
    frame: Rect,
    turn: Turn,
    id: BoxId,
) -> Option<(&Shape, Rect, Turn)> {
    let mut found = None;
    each_drawn(object, frame, turn, &mut |o, frame, turn| {
        if let Inline::Shape(s) = o
            && s.text == Some(id)
        {
            found = Some((s, frame, turn));
        }
    });
    found
}

/// How the text in a shape is turned: it is never mirrored, but stands on
/// its head in one that does, as in Word.
pub(crate) fn text_turn((degrees, flip): Turn) -> f32 {
    match flip[1] {
        true => degrees + 180.0,
        false => degrees,
    }
}

pub(crate) fn rgb(c: u32) -> Color {
    Color(c << 8 | 0xFF)
}

impl<S: Shaper> Core<S> {
    /// Whether the rest of the document is shown faint: while a header,
    /// footer or note is edited, but not for a text box.
    pub(crate) fn fades(&self) -> bool {
        let in_box = |e: &super::pages::Editing| matches!(e.place, Editing::Box(_));
        !self.printing && self.editing.is_some_and(|e| !in_box(&e))
    }

    /// The object in the line that has `room`.
    pub(crate) fn drawn_in_line(&self, at: Pos, room: Rect, view_top: f64) -> Option<Drawn> {
        let trial = self.objects.trial.as_ref().filter(|t| t.at == at);
        let dragged = trial.and_then(|t| t.frame);
        let frame = match dragged {
            Some((x, y, w, h)) => Rect::new(x, (y - view_top) as f32, w, h),
            None => frame_in(self.object(at)?, room),
        };
        Some(Drawn {
            at,
            frame,
            depth: Depth::Line,
            faded: false,
            shown: self.shown.unwrap_or((1, 1)),
        })
    }

    /// The objects of the flow in the fields that float on `page`.
    pub(crate) fn collect_floats(&self, page: usize, view_top: f64, out: &mut Layers) {
        let bottom = view_top + f64::from(self.view_height);
        let number = match self.story {
            Container::Header(_) => self.page_number(page),
            _ => self.strip_number(page),
        };
        for f in self.floats_on(page) {
            let Some((_, _, degrees, _)) = self.object(f.at).and_then(extent) else {
                continue;
            };
            let frame = place_in_view(&f, view_top);
            let b = turned_bounds(frame, degrees);
            // Lines and shadows reach a little further.
            if f64::from(b.y - 50.0) + view_top > bottom || b.y + b.h + 50.0 < 0.0 {
                continue;
            }
            out.objects.push(Drawn {
                at: f.at,
                frame,
                depth: match f.wrap {
                    Wrap::Behind => Depth::Behind,
                    _ => Depth::Front,
                },
                faded: false,
                shown: (number, self.pages_total()),
            });
        }
    }

    /// Draws the objects collected in `out`.
    pub(crate) fn paint_objects(&mut self, view_top: f64, out: &mut Layers) {
        self.objects.seen.clear();
        self.objects.seen_boxes.clear();
        let mut objects = std::mem::take(&mut out.objects);
        objects.sort_by_key(|o| o.depth);
        for o in objects {
            let object = self.object(o.at).filter(|o| !o.is_hidden());
            let Some(object) = object.cloned() else {
                continue;
            };
            let (_, _, degrees, flip) = extent(&object).unwrap_or_default();
            let mut items = Vec::new();
            let mut boxes = Vec::new();
            each_drawn(
                &object,
                o.frame,
                (degrees, flip),
                &mut |part, frame, turn| {
                    items.append(&mut self.draw_object(part, frame, turn, view_top, o.shown));
                    if let Inline::Shape(Shape { text: Some(id), .. }) = part {
                        boxes.push((*id, frame, turn));
                    }
                },
            );
            if o.faded {
                items = vec![Item::Layer(Layer {
                    clip: None,
                    alpha: FADED,
                    blend: Blend::default(),
                    items,
                })];
            }
            match o.depth {
                Depth::Behind => out.behind.append(&mut items),
                Depth::Line | Depth::Front => out.over.append(&mut items),
            }
            if !self.printing {
                let seen = Seen {
                    at: o.at,
                    frame: o.frame,
                    degrees,
                    flip,
                    depth: o.depth,
                    live: !o.faded && self.is_live(o.at.block),
                };
                let boxes = boxes.into_iter().map(|(id, frame, turn)| {
                    let degrees = text_turn(turn);
                    let flip = [false; 2];
                    let seen = seen.clone();
                    (
                        id,
                        Seen {
                            frame,
                            degrees,
                            flip,
                            ..seen
                        },
                    )
                });
                self.objects.seen_boxes.extend(boxes);
                self.objects.seen.push(seen);
            }
        }
    }

    /// Whether a click can go to an object in this paragraph.
    fn is_live(&self, block: BlockId) -> bool {
        let story = self.doc.story(block);
        match self.editing.map(|e| e.place) {
            None | Some(Editing::Box(_)) => story == Some(Container::Body),
            Some(Editing::Header(h)) => story == Some(Container::Header(h)),
            Some(Editing::Note(n)) => story == Some(Container::Note(n)),
        }
    }

    fn draw_object(
        &mut self,
        object: &Inline,
        frame: Rect,
        (degrees, flip): Turn,
        view_top: f64,
        shown: (usize, usize),
    ) -> Vec<Item> {
        let mut items = Vec::new();
        let mut upright = Vec::new();
        match object {
            Inline::Image(i) => {
                let media = self.doc.media.get(&i.media);
                if media.is_some_and(|m| m.is_chart()) {
                    items = self.draw_chart(&i.media, frame);
                } else if i.crop == Default::default() {
                    items.push(Item::Image {
                        rect: frame,
                        media: i.media.clone(),
                    });
                } else {
                    let c = [i.crop.left, i.crop.top, i.crop.right, i.crop.bottom];
                    items.push(Item::ClippedImage {
                        clip: frame,
                        image: uncropped(frame, c.map(|v| v as f32 / 100_000.0)),
                        media: i.media.clone(),
                    });
                }
                items = dress(&self.doc, i, frame, (degrees, flip), items);
            }
            Inline::Shape(s) => {
                draw_shape(&self.doc, s, frame, (degrees, flip), &mut items);
                upright = self.draw_text(s, frame, flip, view_top, shown);
            }
            _ => {}
        }
        let center = Point::new(frame.x + frame.w / 2.0, frame.y + frame.h / 2.0);
        let turned =
            |items: Vec<Item>, (degrees, flip): Turn| match degrees == 0.0 && flip == [false; 2] {
                true => items,
                false => vec![Item::Rotated {
                    center,
                    degrees,
                    flip_h: flip[0],
                    flip_v: flip[1],
                    items,
                }],
            };
        let mut out = turned(items, (degrees, flip));
        if !upright.is_empty() {
            out.extend(turned(upright, (text_turn((degrees, flip)), [false; 2])));
        }
        out
    }

    fn draw_chart(&mut self, media: &str, frame: Rect) -> Vec<Item> {
        let theme = self.chart_theme();
        let Some(part) = self.doc.media.get(media).map(|m| m.bytes.clone()) else {
            return Vec::new();
        };
        let size = (frame.w, frame.h);
        match self.objects.charts.draw(&part, size, theme, &self.shaper) {
            Some(items) => {
                let to = Scale {
                    s: 1.0,
                    dx: frame.x,
                    dy: frame.y,
                };
                to.items(&items)
            }
            None => vec![Item::Rect {
                rect: frame,
                color: EMPTY,
            }],
        }
    }

    /// The colours of the document's theme for charts.
    pub(crate) fn chart_theme(&self) -> ed_chart::Theme {
        let [d1, l1, d2, l2, a1, a2, a3, a4, a5, a6, link, visited] =
            self.doc.theme.colors.map(rgb);
        ed_chart::Theme {
            dark1: d1,
            light1: l1,
            dark2: d2,
            light2: l2,
            accents: [a1, a2, a3, a4, a5, a6],
            link,
            followed_link: visited,
        }
    }

    /// The text of a shape.
    fn draw_text(
        &mut self,
        s: &Shape,
        frame: Rect,
        flip: [bool; 2],
        view_top: f64,
        shown: (usize, usize),
    ) -> Vec<Item> {
        let Some(id) = s.text else {
            return Vec::new();
        };
        let edited = self.story == Container::Box(id);
        if let Some(warp) = s.warp.as_ref().filter(|_| !edited)
            && let Some(items) = self.draw_bent(s, warp, frame, flip, shown)
        {
            return items;
        }
        let area = box_area(s, frame, flip);
        let mut layers = Layers::default();
        let paint = |c: &mut Self, layers: &mut Layers| {
            let tall = c.heights.total() as f32;
            let top = area.y + text_offset(s.text_place, area.h, tall);
            c.anchor = super::pages::Anchor::Top(view_top + f64::from(top));
            // A turned box may be in view where its upright one is not.
            let view = std::mem::replace(&mut c.view_height, f32::INFINITY);
            c.paint_flow(0, view_top, edited, layers);
            c.view_height = view;
            tall
        };
        let tall = if edited {
            let sheet = &mut self.parts[0].sheet;
            if sheet.column != area.w {
                self.sheets_rev += 1;
            }
            let sheet = &mut self.parts[0].sheet;
            (sheet.left, sheet.column) = (area.x, area.w);
            (0..self.items.len()).for_each(|i| self.ensure_item(i));
            paint(self, &mut layers)
        } else {
            let place = (area.x, view_top + f64::from(area.y), area.w);
            self.in_box(id, place, s, |c| {
                if c.items.iter().any(|i| i.shown.is_some()) {
                    c.shown = Some(shown);
                }
                paint(c, &mut layers)
            })
        };
        let items = layers.into_items();
        if tall <= area.h + 0.5 || edited || items.is_empty() {
            return items;
        }
        // Text that has no room is not shown, as in Word.
        let clip = Rect::new(frame.x, area.y, frame.w, area.h.max(1.0));
        vec![Item::Layer(Layer {
            clip: Some(rect_path(clip)),
            alpha: 1.0,
            blend: Blend::default(),
            items,
        })]
    }

    /// Where the box being edited is, for finding places in its text: its
    /// frame in view and how its text is turned.
    pub(crate) fn edited_box(&self) -> Option<&Seen> {
        let Some(Editing::Box(id)) = self.editing.map(|e| e.place) else {
            return None;
        };
        let mut boxes = self.objects.seen_boxes.iter();
        boxes.find(|b| b.0 == id).map(|b| &b.1)
    }
}

fn place_in_view(f: &Float, view_top: f64) -> Rect {
    Rect::new(f.x, (f.y - view_top) as f32, f.w, f.h)
}

/// How far below the top of its area text starts.
pub(crate) fn text_offset(place: Place, area: f32, text: f32) -> f32 {
    let free = (area - text).max(0.0);
    match place {
        Place::Center => free / 2.0,
        Place::End => free,
        _ => 0.0,
    }
}

impl Seen {
    /// A point of the page as if the object was not turned or mirrored.
    pub fn upright(&self, p: Point) -> Point {
        let f = &self.frame;
        let center = Point::new(f.x + f.w / 2.0, f.y + f.h / 2.0);
        let turn = Affine::rotation(center, self.degrees, self.flip[0], self.flip[1]);
        turn.invert().map_or(p, |t| t.apply(p))
    }

    /// Whether a point is on the object or within `slack` of it.
    pub fn holds(&self, p: Point, slack: f32) -> bool {
        let f = &self.frame;
        let p = self.upright(p);
        Rect::new(
            f.x - slack,
            f.y - slack,
            f.w + 2.0 * slack,
            f.h + 2.0 * slack,
        )
        .contains(p)
    }
}
