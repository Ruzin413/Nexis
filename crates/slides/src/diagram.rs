//! Diagrams on a slide: a list drawn as one group of ordinary shapes. The
//! list and the kind of diagram are read back from the group itself, by the
//! names of its shapes and their text. So the list is right as well after
//! somebody typed into the shapes, here or in PowerPoint.

use std::cell::RefCell;
use std::collections::HashMap;

use ed_model::doc::{Align, CharFormat, Color, Emu, Opaque, RichText, ThemeColor};
use ed_model::slide_ops::SlideOp;
use ed_model::slides::{
    Autofit, BodyProps, Bullet, Fill, FillDetail, Geometry, Group, Outline, Presentation, Shape,
    ShapeId, ShapeKind, SlideError, SlideId, SlidePara, SlideParaFormat, TextAnchor, TextBody,
    Transform,
};
use ed_render::Rect;
use ed_shapes::{Diagram, DiagramShape, Entry, Paint, diagram};
use ed_text::Shaper;

use crate::editor::View;
use crate::text::{Request, Source, lay_out, px};
use crate::{EMU_PER_PX, Fonts, SlideEditor};

/// Undo merge key for typing in the list.
const LIST: u64 = 0x_D1_A6_4A;
/// What the name of the group starts with; the kind follows.
const NAME: &str = "Diagram: ";
/// At the end of the name when every branch has a colour of its own.
const MANY_COLORS: &str = ", many colors";
/// An empty box as large as the whole diagram. Without it the group would
/// be as large as its shapes, and change its size with every edit.
const AREA: &str = "Area";
/// Of light text on a fill; below this dark text is easier to read.
const CONTRAST: f32 = 3.0;
/// The size at which text is measured, in pixels.
const MEASURED: f32 = 100.0;
/// No diagram is readable with more; the rest of a long text stays out.
pub const MOST_ENTRIES: usize = 200;

/// What a diagram shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiagramList {
    pub kind: Diagram,
    pub entries: Vec<Entry>,
    pub many_colors: bool,
}

impl DiagramList {
    /// The list as one types it: a line for each entry, with a tab for each
    /// level.
    pub fn to_text(&self) -> String {
        let line = |e: &Entry| "\t".repeat(e.level.into()) + &e.text;
        let lines: Vec<String> = self.entries.iter().map(line).collect();
        lines.join("\n")
    }

    pub fn entries_of(text: &str) -> Vec<Entry> {
        let entry = |line: &str| {
            let text = line.trim_start_matches('\t');
            Entry {
                text: text.trim_end().replace('\t', " "),
                level: (line.len() - text.len()).min(8) as u8,
            }
        };
        text.split('\n').take(MOST_ENTRIES).map(entry).collect()
    }

    fn name(&self) -> String {
        let colors = if self.many_colors { MANY_COLORS } else { "" };
        format!("{NAME}{}{colors}", self.kind.label())
    }

    /// What a screen reader says.
    fn description(&self) -> String {
        let texts = self.entries.iter().map(|e| e.text.trim());
        let texts: Vec<&str> = texts.filter(|t| !t.is_empty()).collect();
        format!("{}: {}", self.kind.label(), texts.join(", "))
    }

    /// The list in a group that was made here.
    pub fn of(shape: &Shape) -> Option<DiagramList> {
        let group = shape.group.as_ref()?;
        let name = shape.name.strip_prefix(NAME)?;
        let (name, many_colors) = match name.strip_suffix(MANY_COLORS) {
            Some(n) => (n, true),
            None => (name, false),
        };
        let kind = Diagram::all().find(|d| d.label() == name)?;
        let mut found: Vec<(usize, Vec<Entry>)> = Vec::new();
        for s in &group.shapes {
            let (Some((number, level)), Some(body)) = (item_of(&s.name), s.text()) else {
                continue;
            };
            let first = body.paragraphs[0].format.level.unwrap_or(0);
            let entry = |p: &SlidePara| Entry {
                text: p.text.text.clone(),
                level: (level + p.format.level.unwrap_or(0))
                    .saturating_sub(first)
                    .min(8),
            };
            found.push((number, body.paragraphs.iter().map(entry).collect()));
        }
        found.sort_by_key(|f| f.0);
        let mut entries: Vec<Entry> = found.into_iter().flat_map(|f| f.1).collect();
        entries.truncate(MOST_ENTRIES);
        Some(DiagramList {
            kind,
            entries,
            many_colors,
        })
    }
}

fn item_name(entry: usize, level: u8) -> String {
    match level {
        0 => format!("Item {}", entry + 1),
        l => format!("Item {}, level {}", entry + 1, l + 1),
    }
}

/// The number of the first entry in a shape, and its level.
fn item_of(name: &str) -> Option<(usize, u8)> {
    let name = name.strip_prefix("Item ")?;
    let (number, level) = match name.split_once(", level ") {
        Some((n, l)) => (n, l.parse::<u8>().ok()?.checked_sub(1)?),
        None => (name, 0),
    };
    Some((number.parse().ok()?, level.min(8)))
}

fn emu(v: f32) -> Emu {
    (v * EMU_PER_PX).round() as Emu
}

fn theme(color: ThemeColor, tint: Option<u8>) -> Color {
    Color::Theme {
        color,
        tint,
        shade: None,
    }
}

/// How bright a colour is for the eye, 0 to 1.
fn light(rgb: u32) -> f32 {
    let part = |shift: u32| {
        let v = ((rgb >> shift) & 0xFF) as f32 / 255.0;
        match v <= 0.04045 {
            true => v / 12.92,
            false => ((v + 0.055) / 1.055).powf(2.4),
        }
    };
    0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0)
}

fn contrast(a: u32, b: u32) -> f32 {
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The first of the two colours that can be read on `fill`, or else the
/// better one.
fn readable(pres: &Presentation, slide: SlideId, fill: u32, wanted: [ThemeColor; 2]) -> ThemeColor {
    let on = |c: ThemeColor| contrast(pres.rgb(slide, &theme(c, None)), fill);
    if on(wanted[0]) >= CONTRAST || on(wanted[0]) >= on(wanted[1]) {
        wanted[0]
    } else {
        wanted[1]
    }
}

/// How a text wraps, worked out from the widths of its words: a diagram
/// asks for many sizes, and all of them follow from one.
struct Words {
    widths: Vec<f32>,
    space: f32,
    line: f32,
}

impl Words {
    fn fit(&self, size: f32, width: f32) -> (f32, f32) {
        let k = size / MEASURED;
        let (mut lines, mut x, mut widest) = (1, 0.0f32, 0.0f32);
        for w in &self.widths {
            let w = w * k;
            let next = if x > 0.0 { x + self.space * k + w } else { w };
            x = if x > 0.0 && next > width {
                lines += 1;
                w
            } else {
                next
            };
            widest = widest.max(x);
        }
        // A little room for rounding, and for other programs.
        (widest * 1.02, lines as f32 * self.line * k)
    }
}

/// Text in one size without a box around it, as large as it gets.
fn unwrapped(text: &str) -> Shape {
    let mut s = Shape::text_box(ShapeId(0), Transform::default(), "");
    if let ShapeKind::Auto(a) = &mut s.kind {
        a.text = Some(TextBody {
            props: BodyProps {
                wrap: Some(false),
                autofit: Some(Autofit::None),
                inset_left: Some(0),
                inset_right: Some(0),
                inset_top: Some(0),
                inset_bottom: Some(0),
                ..BodyProps::default()
            },
            paragraphs: vec![para(text, MEASURED, ThemeColor::Text1)],
            ..TextBody::default()
        });
    }
    s
}

fn para(text: &str, size: f32, color: ThemeColor) -> SlidePara {
    // Pixels to half points.
    let half = Some(((size * 1.5).round() as u32).max(2));
    let chars = CharFormat {
        size: half,
        color: Some(theme(color, None)),
        ..CharFormat::default()
    };
    SlidePara {
        text: RichText::plain(text, chars.clone()),
        end: chars,
        format: SlideParaFormat {
            align: Some(Align::Center),
            margin_left: Some(0),
            indent: Some(0),
            bullet: Some(Bullet::None),
            ..SlideParaFormat::default()
        },
    }
}

/// The group's shapes, back to front, in a frame of this size.
fn draw<S: Shaper>(
    pres: &Presentation,
    slide: SlideId,
    list: &DiagramList,
    [width, height]: [f32; 2],
    shaper: &S,
    fonts: &mut Fonts,
) -> Vec<Shape> {
    let master = pres
        .slide(slide)
        .and_then(|s| pres.layouts.get(&s.layout))
        .and_then(|l| pres.masters.get(&l.master));
    let words: RefCell<HashMap<String, Words>> = RefCell::default();
    let fonts = RefCell::new(fonts);
    let size_of = |text: &str| -> [f32; 2] {
        let shape = unwrapped(text);
        let source = Source::Decoration {
            slide,
            master,
            shape: &shape,
        };
        let Some(body) = shape.text() else {
            return [0.0, 0.0];
        };
        let request = Request {
            source,
            body,
            frame: Rect::default(),
            number: 1,
            color: None,
            bold: false,
            italic: false,
            turn: None,
            scale: None,
        };
        let b = lay_out(shaper, &mut fonts.borrow_mut(), pres, &request);
        [
            b.paras.first().map_or(0.0, |p| p.layout.shaped.width),
            b.height,
        ]
    };
    let measure = |text: &str, size: f32, width: f32| -> (f32, f32) {
        let mut words = words.borrow_mut();
        if !words.contains_key(text) {
            let [whole, line] = size_of(text);
            let widths: Vec<f32> = text.split_whitespace().map(|w| size_of(w)[0]).collect();
            let gaps = widths.len().saturating_sub(1).max(1) as f32;
            let space = ((whole - widths.iter().sum::<f32>()) / gaps).max(0.0);
            let new = Words {
                widths,
                space,
                line,
            };
            words.insert(text.to_owned(), new);
        }
        words[text].fit(size, width)
    };
    let frame = Rect::new(0.0, 0.0, width, height);
    let mut out = vec![area(width, height)];
    let mut plain = 0;
    for s in diagram(list.kind, &list.entries, frame, &measure) {
        let mut shape = one(pres, slide, list, &s);
        shape.name = match s.entries.first() {
            Some(e) => item_name(*e, list.entries[*e].level),
            None => {
                plain += 1;
                let what = match s.paint {
                    Paint::Arrow => "Arrow",
                    Paint::Line => "Line",
                    _ => "Shape",
                };
                format!("{what} {plain}")
            }
        };
        out.push(shape);
    }
    out
}

fn area(width: f32, height: f32) -> Shape {
    let t = Transform::new(0, 0, emu(width), emu(height));
    let mut s = Shape::geometry(ShapeId(0), t, Geometry::Rect);
    s.name = AREA.into();
    s.fill = Some(Fill::None);
    s.outline = Some(no_line());
    s
}

fn no_line() -> Outline {
    Outline {
        fill: Some(Fill::None),
        ..Outline::default()
    }
}

fn line(color: Color, width: Emu) -> Outline {
    Outline {
        width: Some(width),
        fill: Some(Fill::Solid(color)),
        ..Outline::default()
    }
}

fn one(pres: &Presentation, slide: SlideId, list: &DiagramList, s: &DiagramShape) -> Shape {
    use ThemeColor::*;
    let f = s.frame;
    let t = Transform {
        rotation: (s.turn * 60_000.0).round() as i32,
        flip_v: s.flip_v,
        ..Transform::new(emu(f.x), emu(f.y), emu(f.w), emu(f.h))
    };
    let mut out = Shape::geometry(ShapeId(0), t, Geometry::from_preset(s.preset));
    out.form.adjusts = s.adjusts.clone();
    let tone = if list.many_colors { s.tone % 6 } else { 0 };
    let accent = [Accent1, Accent2, Accent3, Accent4, Accent5, Accent6][tone];
    let rgb = |c: &Color| pres.rgb(slide, c);
    let own = theme(accent, None);
    let on_accent = readable(pres, slide, rgb(&own), [Light1, Dark1]);
    let (fill, outline, text) = match s.paint {
        Paint::Strong => (Some(own), line(theme(Background1, None), 12_700), on_accent),
        Paint::Light => {
            let fill = theme(accent, Some(64));
            let text = readable(pres, slide, rgb(&fill), [Dark1, Light1]);
            (Some(fill), no_line(), text)
        }
        Paint::Clear => {
            out.fill_detail = Some(FillDetail::see_through(own.clone(), 50_000));
            (Some(own), line(theme(Background1, None), 12_700), Text1)
        }
        Paint::Framed => (Some(theme(Background1, None)), line(own, 19_050), Text1),
        Paint::Arrow => (Some(theme(accent, Some(153))), no_line(), Text1),
        Paint::Line => (None, line(own, 19_050), Text1),
        Paint::Bare => (None, no_line(), Text1),
        Paint::Over => (None, no_line(), on_accent),
    };
    let lines = s.paint == Paint::Line;
    out.fill = match fill {
        Some(c) => Some(Fill::Solid(c)),
        None if lines => None,
        None => Some(Fill::None),
    };
    out.outline = Some(outline);
    if let (ShapeKind::Auto(a), Some(first)) = (&mut out.kind, s.entries.first()) {
        let base = list.entries[*first].level;
        let paragraphs = s.entries.iter().map(|i| {
            let e = &list.entries[*i];
            let mut p = para(&e.text, s.size, text);
            let deep = e.level.saturating_sub(base);
            p.format.level = (deep > 0).then_some(deep);
            if s.is_list {
                p.format.align = Some(Align::Left);
                p.format.margin_left = Some(emu(s.size * (0.8 + 0.7 * f32::from(deep))));
                p.format.indent = Some(emu(s.size * -0.8));
                p.format.bullet = Some(Bullet::Char("•".into()));
            }
            p
        });
        let side = Some(emu(s.size * 0.35));
        let above = Some(emu(s.size * 0.2));
        a.text = Some(TextBody {
            props: BodyProps {
                anchor: Some(match s.is_list {
                    true => TextAnchor::Top,
                    false => TextAnchor::Middle,
                }),
                inset_left: side,
                inset_right: side,
                inset_top: above,
                inset_bottom: above,
                wrap: Some(true),
                autofit: Some(Autofit::Shrink {
                    font_scale: None,
                    line_reduction: None,
                }),
                ..BodyProps::default()
            },
            paragraphs: paragraphs.collect(),
            ..TextBody::default()
        });
    }
    out
}

/// Colours somebody gave to a shape of the diagram stay when it is drawn
/// anew: where `old` is not as it was `drawn`, `new` gets what it has.
fn keep_look(old: &Shape, drawn: &Shape, new: &mut Shape) {
    if (&old.fill, &old.fill_detail) != (&drawn.fill, &drawn.fill_detail) {
        new.fill = old.fill.clone();
        new.fill_detail = old.fill_detail.clone();
    }
    let line = |s: &Shape| s.outline.as_ref().map(|o| (o.fill.clone(), o.width));
    if line(old) != line(drawn) {
        new.outline = old.outline.clone();
    }
    if old.shadow != drawn.shadow {
        new.shadow = old.shadow.clone();
    }
}

impl<S: Shaper> SlideEditor<S> {
    /// The diagram that is selected, itself or a shape in it.
    pub fn diagram(&self) -> Option<(ShapeId, DiagramList)> {
        let [id] = self.deck.view.shapes[..] else {
            return None;
        };
        let slide = self.deck.pres.slide(self.deck.view.slide?)?;
        let holds = |s: &&Shape| {
            let inside = s.group.iter().flat_map(|g| &g.shapes);
            s.id == id || inside.into_iter().any(|x| x.id == id)
        };
        let shape = slide.shapes.iter().find(holds)?;
        Some((shape.id, DiagramList::of(shape)?))
    }

    /// The list a new diagram would show: the text of the selected shape.
    pub fn diagram_source(&self) -> Option<Vec<Entry>> {
        let [id] = self.deck.view.shapes[..] else {
            return None;
        };
        let shape = self.deck.pres.slide(self.deck.view.slide?)?.shape(id)?;
        let entry = |p: &SlidePara| Entry {
            text: p.text.text.clone(),
            level: p.format.level.unwrap_or(0),
        };
        let mut entries: Vec<Entry> = shape.text()?.paragraphs.iter().map(entry).collect();
        entries.retain(|e| !e.text.trim().is_empty());
        entries.truncate(MOST_ENTRIES);
        (!entries.is_empty()).then_some(entries)
    }

    /// A new diagram in the middle of the slide, selected.
    pub fn insert_diagram(&mut self, kind: Diagram) -> Result<ShapeId, SlideError> {
        let (w, h) = self.slide_size();
        let (width, height) = (w * 0.7, h * 0.62);
        let at = Rect::new((w - width) / 2.0, h * 0.27, width, height);
        let text = "First point\nSecond point\nThird point";
        self.put_diagram(kind, DiagramList::entries_of(text), at, None)
    }

    /// Turns the text of the selected shape into a diagram in its place.
    pub fn text_to_diagram(&mut self, kind: Diagram) -> Result<ShapeId, SlideError> {
        let slide = self.deck.view.slide.unwrap_or(SlideId(0));
        let id = self.deck.view.shapes.first().copied();
        let id = id.unwrap_or(ShapeId(0));
        let entries = self.diagram_source();
        let entries = entries.ok_or(SlideError::NotEditable(id))?;
        let t = self.deck.pres.shape_transform(slide, id);
        let b = t.ok_or(SlideError::NoShape(slide, id))?.bounds();
        let at = Rect::new(px(b.x), px(b.y), px(b.width), px(b.height));
        self.put_diagram(kind, entries, at, Some(id))
    }

    fn put_diagram(
        &mut self,
        kind: Diagram,
        entries: Vec<Entry>,
        at: Rect,
        instead: Option<ShapeId>,
    ) -> Result<ShapeId, SlideError> {
        let slide = self.deck.view.slide.unwrap_or(SlideId(0));
        let shapes = self.deck.pres.slide(slide);
        let shapes = &shapes.ok_or(SlideError::NoSlide(slide))?.shapes;
        let index = shapes
            .iter()
            .position(|s| Some(s.id) == instead)
            .unwrap_or(shapes.len());
        let id = self.deck.pres.new_shape_id();
        let list = DiagramList {
            kind,
            entries,
            many_colors: false,
        };
        let t = Transform::new(emu(at.x), emu(at.y), emu(at.w), emu(at.h));
        let group = self.diagram_group(slide, id, t, &list, None);
        self.history.end_merge();
        self.replace_diagram("Insert diagram", None, slide, instead, (index, group))?;
        Ok(id)
    }

    /// Draws the diagram `id` anew, for this list. What was typed in one go
    /// is one undo step.
    pub fn set_diagram(
        &mut self,
        id: ShapeId,
        list: &DiagramList,
        typing: bool,
    ) -> Result<(), SlideError> {
        let slide = self.deck.view.slide.unwrap_or(SlideId(0));
        let s = self.deck.pres.slide(slide);
        let shapes = &s.ok_or(SlideError::NoSlide(slide))?.shapes;
        let index = shapes.iter().position(|s| s.id == id);
        let index = index.ok_or(SlideError::NoShape(slide, id))?;
        let old = shapes[index].clone();
        let was = DiagramList::of(&old).ok_or(SlideError::NotEditable(id))?;
        if was == *list {
            return Ok(());
        }
        let t = old.transform.ok_or(SlideError::NotEditable(id))?;
        let group = self.diagram_group(slide, id, t, list, Some((&old, &was)));
        if !typing {
            self.history.end_merge();
        }
        let key = typing.then_some(LIST);
        self.replace_diagram("Diagram", key, slide, Some(id), (index, group))
    }

    fn replace_diagram(
        &mut self,
        label: &str,
        key: Option<u64>,
        slide: SlideId,
        old: Option<ShapeId>,
        new: (usize, Shape),
    ) -> Result<(), SlideError> {
        let id = new.1.id;
        let op = SlideOp::ReplaceShapes {
            slide,
            remove: old.into_iter().collect(),
            insert: vec![new],
        };
        let r = self.edit(label, key, vec![op], |_, v| View {
            shapes: vec![id],
            text: None,
            ..v.clone()
        });
        self.composition = None;
        self.pending.clear();
        self.goal_x = None;
        if key.is_none() {
            self.history.end_merge();
        }
        r
    }

    /// The group for a list. `old` is the diagram it replaces, and its list.
    fn diagram_group(
        &mut self,
        slide: SlideId,
        id: ShapeId,
        t: Transform,
        list: &DiagramList,
        old: Option<(&Shape, &DiagramList)>,
    ) -> Shape {
        let size = [px(t.width).max(1.0), px(t.height).max(1.0)];
        let mut fonts = Fonts::default();
        let mut paint = |list: &DiagramList| {
            let shaper = self.renderer.shaper();
            draw(&self.deck.pres, slide, list, size, shaper, &mut fonts)
        };
        let mut shapes = paint(list);
        if let Some((group, was)) = old
            && let Some(before) = &group.group
        {
            let drawn = paint(was);
            let find = |all: &[Shape], name: &str| all.iter().position(|s| s.name == name);
            for s in &mut shapes {
                let Some(o) = find(&before.shapes, &s.name) else {
                    continue;
                };
                s.id = before.shapes[o].id;
                if let Some(d) = find(&drawn, &s.name) {
                    keep_look(&before.shapes[o], &drawn[d], s);
                }
            }
        }
        for s in &mut shapes {
            if s.id == ShapeId(0) {
                s.id = self.deck.pres.new_shape_id();
            }
        }
        let kind = ShapeKind::Opaque(Opaque {
            kind: "group".into(),
            text: String::new(),
            raw: "".into(),
        });
        let mut out = match old {
            Some((group, _)) => group.clone(),
            None => Shape::new(id, "", kind),
        };
        let own_words = old.is_some_and(|(g, was)| g.description != was.description());
        if !own_words {
            out.description = list.description();
        }
        out.name = list.name();
        out.transform = Some(t);
        if let ShapeKind::Opaque(o) = &mut out.kind {
            let paras = shapes.iter().filter_map(Shape::text);
            let paras = paras.flat_map(|b| &b.paragraphs);
            let texts = paras.map(|p| p.text.text.as_str());
            let texts: Vec<&str> = texts.filter(|t| !t.is_empty()).collect();
            o.text = texts.join(" ");
        }
        out.group = Some(Box::new(Group {
            x: 0,
            y: 0,
            width: emu(size[0]),
            height: emu(size[1]),
            shapes,
        }));
        out
    }
}

#[cfg(test)]
#[path = "diagram_tests.rs"]
mod tests;
