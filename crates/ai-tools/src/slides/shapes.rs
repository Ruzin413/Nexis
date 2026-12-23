//! Shapes, tables and pictures on a slide, and the look and order of slides.
//!
//! The model does not give measures. It names an area on a grid of 12
//! columns and 12 rows inside the margins, or none; what it places is
//! checked against everything that stands there already.

use std::collections::BTreeSet;
use std::ops::Range;

use ed_model::doc::{Align, CharProp, Color, RichText, ThemeColor};
use ed_model::history::Document;
use ed_model::slide_ops::SlideOp;
use ed_model::slides::{
    Autofit, BodyProps, Fill, Geometry, MoveDirection, Outline, Picture, PlaceholderKind, Shape,
    ShapeId, ShapeKind, SlideCell, SlideId, SlideParaProp, SlideRow, SlideTable, TextAnchor,
    TextBody, TextLoc, Transform, Transition, TransitionKind,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::draw::{COLOR_HELP, ink};
use super::pages::{box_json, is_scenery, read_box};
use super::{LayoutArg, MAX_LAYOUTS, NewPara, SlideTools, place_name, with_paragraphs};
use crate::args::plain;
use crate::cell_format::{is_sign, parse_color};
use crate::rewrite::{fresh_ids, occurrences, short};
use crate::tools::object;
use crate::word::{AlignArg, FormatTextArgs, MAX_CHANGES, changes};

type Emu = i64;

const GRID: i64 = 12;
const EMU_PER_POINT: f64 = 12_700.0;
const MAX_SHAPES: usize = 40;
const MAX_ROWS: usize = 20;
const MAX_COLUMNS: usize = 12;
/// PowerPoint's "Medium Style 2 - Accent 1", its standard for new tables.
const TABLE_STYLE: &str = "{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}";
/// The inner margins of a shape's text, left and right, top and bottom.
const INSET: (f64, f64) = (14.4, 7.2);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AddShapesArgs {
    slide: u64,
    shapes: Vec<NewShape>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewShape {
    kind: Kind,
    #[serde(default)]
    paragraphs: Vec<NewPara>,
    #[serde(default)]
    rows: Vec<Vec<Value>>,
    #[serde(default)]
    picture: Option<String>,
    #[serde(default)]
    area: Option<AreaArg>,
    #[serde(rename = "box")]
    at: Option<Vec<f64>>,
    #[serde(default)]
    fill_color: Option<String>,
    #[serde(default)]
    line_color: Option<String>,
    #[serde(default)]
    font_color: Option<String>,
    #[serde(default)]
    size: Option<f64>,
    #[serde(default)]
    bold: Option<bool>,
    #[serde(default)]
    align: Option<AlignArg>,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Text,
    Rectangle,
    Rounded,
    Ellipse,
    ArrowRight,
    ArrowDown,
    Chevron,
    Line,
    Table,
    Picture,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AreaArg {
    columns: String,
    rows: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ChangeShapesArgs {
    changes: Vec<ShapeChange>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ShapeChange {
    slide: u64,
    shape: u64,
    #[serde(default)]
    area: Option<AreaArg>,
    #[serde(rename = "box")]
    at: Option<Vec<f64>>,
    #[serde(default)]
    fill_color: Option<String>,
    #[serde(default)]
    line_color: Option<String>,
    #[serde(default)]
    table_rows: Option<Vec<Vec<Value>>>,
    #[serde(default)]
    delete: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FormatShapesArgs {
    changes: Vec<FormatShape>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FormatShape {
    slide: u64,
    shape: u64,
    find: Option<String>,
    bold: Option<bool>,
    italic: Option<bool>,
    underline: Option<bool>,
    size: Option<f64>,
    font: Option<String>,
    color: Option<String>,
    align: Option<AlignArg>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct EditSlidesArgs {
    #[serde(default)]
    slides: Vec<u64>,
    layout: Option<LayoutArg>,
    transition: Option<TransitionArg>,
    hidden: Option<bool>,
    notes: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum TransitionArg {
    None,
    Fade,
    Push,
    Wipe,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct MoveSlidesArgs {
    slides: Vec<u64>,
    after: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ThemeArgs {
    dark: Option<String>,
    light: Option<String>,
    dark2: Option<String>,
    light2: Option<String>,
    #[serde(default)]
    accents: Vec<String>,
    heading_font: Option<String>,
    body_font: Option<String>,
}

/// Cells of the grid, bounds inclusive, from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Area {
    left: i64,
    top: i64,
    right: i64,
    bottom: i64,
}

impl Area {
    fn json(&self) -> Value {
        let ends = |a: i64, b: i64| format!("{}-{}", a + 1, b + 1);
        json!({"columns": ends(self.left, self.right), "rows": ends(self.top, self.bottom)})
    }

    fn words(&self) -> String {
        format!(
            "columns {}-{} and rows {}-{}",
            self.left + 1,
            self.right + 1,
            self.top + 1,
            self.bottom + 1
        )
    }
}

impl AreaArg {
    fn read(&self) -> Result<Area, String> {
        let ends = |text: &str, what: &str| {
            let parts = text.split(['-', ':', '\u{2013}']).map(str::trim);
            let ends: Vec<i64> = parts.filter_map(|p| p.parse().ok()).collect();
            let (a, b) = match ends.as_slice() {
                [a] => (*a, *a),
                [a, b] => (*a, *b),
                _ => (0, 0),
            };
            if a < 1 || b > GRID || a > b {
                return Err(format!(
                    "{what} is '{text}'; it must be from 1 to {GRID}, such as 1-6."
                ));
            }
            Ok((a - 1, b - 1))
        };
        let (left, right) = ends(&self.columns, "columns")?;
        let (top, bottom) = ends(&self.rows, "rows")?;
        Ok(Area {
            left,
            top,
            right,
            bottom,
        })
    }
}

/// The grid of one slide size.
#[derive(Clone, Copy)]
struct Grid {
    width: Emu,
    height: Emu,
}

impl Grid {
    fn margins(&self) -> (Emu, Emu) {
        (self.width / 25, self.height / 25)
    }

    fn rect(&self, a: Area) -> Transform {
        let (mx, my) = self.margins();
        let (w, h) = (self.width - 2 * mx, self.height - 2 * my);
        // Half of the space between two neighbours.
        let gap = self.width / 200;
        let (x, y) = (mx + w * a.left / GRID, my + h * a.top / GRID);
        let (x2, y2) = (
            mx + w * (a.right + 1) / GRID,
            my + h * (a.bottom + 1) / GRID,
        );
        Transform::new(x + gap, y + gap, x2 - x - 2 * gap, y2 - y - 2 * gap)
    }

    /// The cells a shape stands on; one that only touches a cell's edge does
    /// not count. `None` for a shape off the grid.
    fn cells(&self, t: &Transform) -> Option<Area> {
        let (mx, my) = self.margins();
        let (w, h) = (self.width - 2 * mx, self.height - 2 * my);
        let slack = self.width / 100;
        let first = |v: Emu, margin: Emu, all: Emu| ((v + slack - margin) * GRID).div_euclid(all);
        let (x2, y2) = (
            t.x.saturating_add(t.width).saturating_sub(2 * slack),
            t.y.saturating_add(t.height).saturating_sub(2 * slack),
        );
        let area = Area {
            left: first(t.x, mx, w).max(0),
            top: first(t.y, my, h).max(0),
            right: first(x2, mx, w).min(GRID - 1),
            bottom: first(y2, my, h).min(GRID - 1),
        };
        (area.left <= area.right && area.top <= area.bottom).then_some(area)
    }
}

fn overlap(a: &Transform, b: &Transform, slack: Emu) -> bool {
    let apart = |a: Emu, al: Emu, b: Emu, bl: Emu| {
        a.saturating_add(al) <= b.saturating_add(slack)
            || b.saturating_add(bl) <= a.saturating_add(slack)
    };
    !apart(a.x, a.width, b.x, b.width) && !apart(a.y, a.height, b.y, b.height)
}

/// The box around a rotated shape.
fn outer(t: &Transform) -> Transform {
    if t.rotation == 0 {
        return *t;
    }
    let angle = (f64::from(t.rotation) / 60_000.0).to_radians();
    let (sin, cos) = (angle.sin().abs(), angle.cos().abs());
    let (w, h) = (t.width as f64, t.height as f64);
    let (width, height) = ((w * cos + h * sin) as Emu, (w * sin + h * cos) as Emu);
    Transform::new(
        t.x + (t.width - width) / 2,
        t.y + (t.height - height) / 2,
        width,
        height,
    )
}

/// The largest area with none of the taken cells.
fn largest_free(taken: &[[bool; GRID as usize]; GRID as usize]) -> Option<Area> {
    let mut best: Option<(i64, Area)> = None;
    let mut heights = [0i64; GRID as usize];
    for (row, cells) in (0..).zip(taken) {
        for (h, taken) in heights.iter_mut().zip(cells) {
            *h = if *taken { 0 } else { *h + 1 };
        }
        for left in 0..GRID {
            let mut height = i64::MAX;
            for right in left..GRID {
                height = height.min(heights[right as usize]);
                let size = height * (right - left + 1);
                if size > best.map_or(0, |b| b.0) {
                    let area = Area {
                        left,
                        top: row + 1 - height,
                        right,
                        bottom: row,
                    };
                    best = Some((size, area));
                }
            }
        }
    }
    best.map(|b| b.1)
}

/// `count` areas of the same size beside each other, in rows of at most 4.
fn split(area: Area, count: usize) -> Option<Vec<Area>> {
    let count = count as i64;
    let across = match count {
        1..=4 => count,
        _ => (count + 1).div_euclid(2).min(4),
    };
    let down = (count + across - 1) / across;
    let (w, h) = (area.right - area.left + 1, area.bottom - area.top + 1);
    if w / across < 2 && across > 1 || h / down < 2 {
        return None;
    }
    let areas = (0..count).map(|i| {
        let (c, r) = (i % across, i / across);
        Area {
            left: area.left + w * c / across,
            right: area.left + w * (c + 1) / across - 1,
            top: area.top + h * r / down,
            bottom: area.top + h * (r + 1) / down - 1,
        }
    });
    Some(areas.collect())
}

/// Lines a text takes, letters being half as wide as they are high.
fn lines(text: &str, size: f64, width: f64) -> f64 {
    let letters = text.chars().filter(|c| !is_sign(*c)).count() as f64;
    (letters * size * 0.5 / width.max(1.0)).ceil().max(1.0)
}

/// Height of a line, with room for the signs above and below Devanagari.
const LINE: f64 = 1.25;

/// The largest usual size at which `fits` holds.
fn fitting(from: f64, fits: impl Fn(f64) -> bool) -> Option<f64> {
    let sizes = [44.0, 36.0, 32.0, 28.0, 24.0, 20.0, 18.0, 16.0, 14.0, 12.0];
    sizes.into_iter().filter(|s| *s <= from).find(|s| fits(*s))
}

pub(super) fn theme_color(color: ThemeColor) -> Color {
    Color::Theme {
        color,
        tint: None,
        shade: None,
    }
}

/// A colour that is seen in full; `None` removes it.
fn slide_color(text: &str) -> Result<Option<Color>, String> {
    Ok(ink(text)?.color)
}

/// A theme colour by name, or any other.
pub(super) fn plain_color(text: &str) -> Result<Option<Color>, String> {
    use ThemeColor as T;
    let named = match plain(text.trim()).as_str() {
        "accent1" => T::Accent1,
        "accent2" => T::Accent2,
        "accent3" => T::Accent3,
        "accent4" => T::Accent4,
        "accent5" => T::Accent5,
        "accent6" => T::Accent6,
        "dark" | "dark1" => T::Text1,
        "light" | "light1" => T::Background1,
        "dark2" => T::Text2,
        "light2" => T::Background2,
        _ => {
            let other = parse_color(text);
            let other = other.map_err(|_| format!("'{text}' is not a color. {COLOR_HELP}"))?;
            return Ok(other.map(Color::Rgb));
        }
    };
    Ok(Some(theme_color(named)))
}

fn fill_of(text: &str) -> Result<Fill, String> {
    Ok(slide_color(text)?.map_or(Fill::None, Fill::Solid))
}

/// Brightness as the eye sees it, 0 to 1.
pub(super) fn brightness(rgb: u32) -> f64 {
    let part = |shift: u32| f64::from((rgb >> shift) & 0xFF) / 255.0;
    0.299 * part(16) + 0.587 * part(8) + 0.114 * part(0)
}

fn cell_text(value: &Value) -> Result<String, String> {
    match value {
        Value::Null => Ok(String::new()),
        Value::String(t) => super::slide_text(t),
        Value::Number(n) => Ok(n.to_string()),
        Value::Bool(b) => Ok(b.to_string()),
        _ => Err("A table cell takes text or a number.".into()),
    }
}

fn set_size(body: &mut TextBody, size: f64) {
    let half = Some((size * 2.0).round() as u32);
    for p in &mut body.paragraphs {
        let props = [CharProp::Size(half), CharProp::SizeCs(half)];
        format_paragraph(p, &props);
    }
}

fn format_paragraph(p: &mut ed_model::slides::SlidePara, props: &[CharProp]) {
    let len = p.text.len();
    format_range(&mut p.text, 0..len, props);
    props.iter().for_each(|prop| p.end.apply(prop));
}

fn format_range(text: &mut RichText, range: Range<usize>, props: &[CharProp]) {
    let mut out = text.slice(0..range.start);
    let mut changed = text.slice(range.clone());
    for span in &mut changed.spans {
        props.iter().for_each(|prop| span.format.apply(prop));
    }
    out.append(changed);
    out.append(text.slice(range.end..text.len()));
    out.normalize();
    *text = out;
}

impl SlideTools<'_> {
    fn grid(&self) -> Grid {
        Grid {
            width: self.scratch.size.width,
            height: self.scratch.size.height,
        }
    }

    /// The box of a shape that takes up room on the slide. Lines, empty
    /// places, drawings and pictures behind the whole slide take none.
    fn room_taken(&self, slide: SlideId, shape: &Shape) -> Option<Transform> {
        let line = matches!(&shape.kind, ShapeKind::Auto(a) if a.connector);
        if line || is_free_place(shape) || is_scenery(shape) {
            return None;
        }
        let t = outer(&self.scratch.shape_transform(slide, shape.id)?);
        let size = self.scratch.size;
        let whole = |a: Emu, b: Emu| a as f64 >= b as f64 * 0.9;
        (!(whole(t.width, size.width) && whole(t.height, size.height))).then_some(t)
    }

    /// Where a shape stands on the grid, for the model.
    pub(super) fn area_json(&self, slide: SlideId, shape: ShapeId) -> Option<Value> {
        let t = self.scratch.shape_transform(slide, shape)?;
        Some(self.grid().cells(&outer(&t))?.json())
    }

    pub(super) fn add_shapes(&mut self, args: AddShapesArgs) -> Result<Value, String> {
        let (slide_id, number) = self.slide_number(args.slide)?;
        let count = args.shapes.len();
        if count == 0 || count > MAX_SHAPES {
            return Err(format!("Give 1 to {MAX_SHAPES} shapes."));
        }
        let grid = self.grid();
        let slack = grid.width / 200;
        let slide = self
            .scratch
            .slide(slide_id)
            .ok_or("There is no such slide.")?;
        // What is there, and then what this call adds.
        let mut there: Vec<(Transform, String)> = slide
            .shapes
            .iter()
            .filter_map(|s| {
                let name = format!("the {} with id {}", what(s), s.id.0);
                Some((self.room_taken(slide_id, s)?, name))
            })
            .collect();
        let mut boxes: Vec<Option<Transform>> = Vec::new();
        for (i, new) in args.shapes.iter().enumerate() {
            // A box says exactly where, also on top of something: text on a
            // card, a number in a circle.
            if let Some(at) = &new.at {
                boxes.push(Some(read_box(&self.scratch, at)?));
                continue;
            }
            let area = new.area.as_ref().map(AreaArg::read).transpose()?;
            if new.kind == Kind::Line {
                if area.is_none() {
                    return Err("A line needs an area to say where it goes.".into());
                }
            } else if let Some(area) = area {
                let t = grid.rect(area);
                if let Some((_, name)) = there.iter().find(|(old, _)| overlap(&t, old, slack)) {
                    return Err(format!(
                        "Shape {} would cover {name}. {}",
                        i + 1,
                        free_words(&grid, &there)
                    ));
                }
                there.push((t, format!("shape {} of this call", i + 1)));
            }
            boxes.push(area.map(|a| grid.rect(a)));
        }
        // Those without a place share what the others leave.
        for (t, new) in boxes.iter().zip(&args.shapes) {
            if let (Some(t), Some(_)) = (t, &new.at) {
                there.push((*t, "a shape of this call".into()));
            }
        }
        let open = boxes.iter().filter(|a| a.is_none()).count();
        if open > 0 {
            let free = free_area(&grid, &there);
            let mut parts = free
                .and_then(|free| split(free, open))
                .ok_or_else(|| {
                    format!(
                        "There is no room for {open} more on this slide. {} Put them on a new slide, or make room with change_shapes.",
                        free_words(&grid, &there)
                    )
                })?
                .into_iter();
            for t in boxes.iter_mut().filter(|t| t.is_none()) {
                *t = parts.next().map(|a| grid.rect(a));
            }
        }

        // An empty place under a new shape would show its prompt.
        let covered: Vec<ShapeId> = slide
            .shapes
            .iter()
            .filter(|s| is_free_place(s))
            .filter(|s| {
                let t = self.scratch.shape_transform(slide_id, s.id);
                let mut new = boxes.iter().flatten();
                t.is_some_and(|t| new.any(|n| overlap(n, &t, slack)))
            })
            .map(|s| s.id)
            .collect();
        let start = slide.shapes.len() - covered.len();
        let mut shapes = Vec::new();
        for (i, (new, t)) in args.shapes.iter().zip(&boxes).enumerate() {
            let t = t.ok_or("There is no room for this shape.")?;
            let shape = self.new_shape(slide_id, new, t).map_err(|e| match count {
                1 => e,
                _ => format!("Shape {}: {e} Nothing was proposed.", i + 1),
            })?;
            shapes.push((shape, t));
        }
        let first = fresh_ids(self.scratch.new_shape_id().0);
        let mut ops: Vec<SlideOp> = covered
            .into_iter()
            .map(|shape| SlideOp::DeleteShape {
                slide: slide_id,
                shape,
            })
            .collect();
        let mut made = Vec::new();
        for (i, (mut shape, t)) in shapes.into_iter().enumerate() {
            shape.id = ShapeId(first + i as u64);
            shape.name = format!("{} {}", shape.name, i + 1);
            let mut about = json!({"shape": shape.id.0, "kind": what(&shape), "box": box_json(&self.scratch, &t)});
            if let Some(area) = grid.cells(&t).filter(|_| args.shapes[i].at.is_none()) {
                about["area"] = area.json();
            }
            made.push(about);
            ops.push(SlideOp::InsertShape {
                slide: slide_id,
                index: start + i,
                shape: Box::new(shape),
            });
        }
        let label = match made.as_slice() {
            [one] => format!(
                "Add {} to slide {number}",
                one["kind"].as_str().unwrap_or("shape")
            ),
            all => format!("Add {} shapes to slide {number}", all.len()),
        };
        self.propose(label, ops, vec![slide_id], json!({"shapes": made}))
    }

    /// A shape for `t`, whose text fits in it; its id is set later.
    fn new_shape(&self, slide: SlideId, new: &NewShape, t: Transform) -> Result<Shape, String> {
        let id = ShapeId(0);
        if new.kind != Kind::Table && !new.rows.is_empty() {
            return Err("rows is only for a table.".into());
        }
        let size = new.size;
        if size.is_some_and(|s| !(8.0..=200.0).contains(&s)) {
            return Err("size is in points, from 8 to 200.".into());
        }
        let points = |v: Emu| v as f64 / EMU_PER_POINT;
        let room = (points(t.width) - INSET.0, points(t.height) - INSET.1);
        let geometry = match new.kind {
            Kind::Table => return self.new_table(new, t),
            Kind::Picture => return self.new_picture(new, t),
            Kind::Line => {
                // As long as the area, in its middle.
                let flat = t.width >= t.height;
                let t = match flat {
                    true => Transform::new(t.x, t.y + t.height / 2, t.width, 0),
                    false => Transform::new(t.x + t.width / 2, t.y, 0, t.height),
                };
                let mut line = Shape::geometry(id, t, Geometry::Line);
                let color = new.line_color.as_deref().or(new.fill_color.as_deref());
                line.outline = Some(Outline {
                    width: Some(19_050),
                    fill: Some(fill_of(color.unwrap_or("accent1"))?),
                    ..Outline::default()
                });
                return Ok(line);
            }
            Kind::Text | Kind::Rectangle => Geometry::Rect,
            Kind::Rounded => Geometry::RoundRect,
            Kind::Ellipse => Geometry::Ellipse,
            Kind::ArrowRight => Geometry::Preset("rightArrow".into()),
            Kind::ArrowDown => Geometry::Preset("downArrow".into()),
            Kind::Chevron => Geometry::Preset("chevron".into()),
        };
        // The part of the shape that is wide enough for text.
        let usable = match new.kind {
            Kind::Ellipse => (0.7, 0.7),
            Kind::ArrowRight | Kind::Chevron => (0.7, 0.5),
            Kind::ArrowDown => (0.5, 0.7),
            _ => (1.0, 1.0),
        };
        let room = (room.0 * usable.0, room.1 * usable.1);
        let is_text = new.kind == Kind::Text;
        if is_text && new.paragraphs.is_empty() {
            return Err("A text box needs paragraphs.".into());
        }
        let mut shape = Shape::geometry(id, t, geometry);
        shape.name = if is_text { "TextBox" } else { "Shape" }.into();
        let fill = match (&new.fill_color, is_text) {
            (Some(c), _) => Some(fill_of(c)?),
            (None, true) => None,
            (None, false) => Some(Fill::Solid(theme_color(ThemeColor::Accent1))),
        };
        let ink = match (&new.font_color, &fill) {
            (Some(c), _) => slide_color(c)?,
            // Light words on a dark shape, and the other way round.
            (None, Some(Fill::Solid(c))) => {
                let dark = brightness(self.scratch.rgb(slide, c)) < 0.6;
                Some(theme_color(match dark {
                    true => ThemeColor::Background1,
                    false => ThemeColor::Text1,
                }))
            }
            _ => None,
        };
        shape.fill = fill;
        shape.outline = match &new.line_color {
            Some(c) => Some(Outline {
                width: Some(12_700),
                fill: Some(fill_of(c)?),
                ..Outline::default()
            }),
            None if is_text => None,
            None => Some(Outline {
                fill: Some(Fill::None),
                ..Outline::default()
            }),
        };
        let mut body = with_paragraphs(&TextBody::default(), &new.paragraphs)?;
        let align = match (new.align, is_text) {
            (Some(a), _) => Some(a.model()),
            (None, true) => None,
            (None, false) => Some(Align::Center),
        };
        let mut props = Vec::new();
        if let Some(c) = ink {
            props.push(CharProp::Color(Some(c)));
        }
        if let Some(b) = new.bold {
            props.extend([CharProp::Bold(Some(b)), CharProp::BoldCs(Some(b))]);
        }
        for p in &mut body.paragraphs {
            p.format.align = align.clone();
            format_paragraph(p, &props);
        }
        let texts: Vec<&str> = body
            .paragraphs
            .iter()
            .map(|p| p.text.text.as_str())
            .collect();
        let fits = |size: f64| {
            let all: f64 = texts
                .iter()
                .flat_map(|t| t.split('\n'))
                .map(|t| lines(t, size, room.0))
                .sum();
            all * size * LINE <= room.1
        };
        let size = match size {
            Some(s) if fits(s) => s,
            Some(s) => {
                return Err(format!(
                    "The text does not fit in this area at {s} points. Make the area larger, the text shorter or the size smaller."
                ));
            }
            None => fitting(18.0, fits).ok_or(
                "The text does not fit in this area, even at 12 points. Make the area larger or the text shorter.",
            )?,
        };
        set_size(&mut body, size);
        body.props = BodyProps {
            wrap: Some(true),
            anchor: Some(if is_text {
                TextAnchor::Top
            } else {
                TextAnchor::Middle
            }),
            autofit: Some(Autofit::None),
            ..BodyProps::default()
        };
        if let ShapeKind::Auto(a) = &mut shape.kind {
            a.text = Some(body);
            a.text_box = is_text;
        }
        Ok(shape)
    }

    fn new_table(&self, new: &NewShape, t: Transform) -> Result<Shape, String> {
        if !new.paragraphs.is_empty() {
            return Err("A table takes its texts in rows, not in paragraphs.".into());
        }
        let mut table = SlideTable {
            style: Some(TABLE_STYLE.into()),
            options: vec!["firstRow".into(), "bandRow".into()],
            ..SlideTable::default()
        };
        fill_table(&mut table, &new.rows, t.width, t.height, new.size)?;
        let height = table.rows.iter().map(|r| r.height).sum();
        let mut shape = Shape::new(ShapeId(0), "Table", ShapeKind::Table(table));
        shape.transform = Some(Transform::new(t.x, t.y, t.width, height));
        Ok(shape)
    }

    /// A picture of the file, as large as fits in the middle of `t`.
    fn new_picture(&self, new: &NewShape, t: Transform) -> Result<Shape, String> {
        let known = |id: &Option<String>| {
            let wanted = id.as_deref()?.trim();
            self.scratch.media.keys().find(|k| *k == wanted).cloned()
        };
        let Some(media) = known(&new.picture) else {
            let all: Vec<&String> = self.scratch.media.keys().take(MAX_LAYOUTS).collect();
            return Err(match all.as_slice() {
                [] => "The presentation holds no pictures yet, and new ones cannot be made here. The user can insert one.".into(),
                _ => format!(
                    "picture must be one of the pictures in the presentation: {}.",
                    all.iter().map(|k| k.as_str()).collect::<Vec<_>>().join(", ")
                ),
            });
        };
        let t = match self.picture_shape(&media) {
            // Keeps its proportions.
            Some((w, h)) if w > 0 && h > 0 => {
                let scale = (t.width as f64 / w as f64).min(t.height as f64 / h as f64);
                let (w, h) = ((w as f64 * scale) as Emu, (h as f64 * scale) as Emu);
                Transform::new(t.x + (t.width - w) / 2, t.y + (t.height - h) / 2, w, h)
            }
            _ => t,
        };
        let picture = Picture {
            media,
            crop: Default::default(),
            clip: None,
        };
        let mut shape = Shape::new(ShapeId(0), "Picture", ShapeKind::Picture(picture));
        shape.transform = Some(t);
        Ok(shape)
    }

    /// The size a picture has where it is used already, uncropped; else as
    /// its PNG header states it.
    fn picture_shape(&self, media: &str) -> Option<(Emu, Emu)> {
        let slides = self.scratch.slide_ids().iter();
        let shapes = slides
            .filter_map(|id| self.scratch.slide(*id))
            .flat_map(|s| &s.shapes);
        let used = shapes
            .filter(|s| match &s.kind {
                ShapeKind::Picture(p) => p.media == media && p.crop == Default::default(),
                _ => false,
            })
            .find_map(|s| s.transform)
            .map(|t| (t.width, t.height));
        used.or_else(|| {
            let bytes = &self.scratch.media.get(media)?.bytes;
            let header = bytes.get(..24)?;
            let side = |at: usize| {
                let b = header.get(at..at + 4)?;
                Some(Emu::from(u32::from_be_bytes([b[0], b[1], b[2], b[3]])))
            };
            header.starts_with(b"\x89PNG\r\n\x1a\n").then_some(())?;
            Some((side(16)?, side(20)?))
        })
    }

    pub(super) fn change_shapes(&mut self, args: ChangeShapesArgs) -> Result<Value, String> {
        self.each(args.changes, Self::change_shape)
    }

    fn shape_at(&self, slide: u64, shape: u64) -> Result<(SlideId, usize, &Shape), String> {
        let (slide, number) = self.slide_number(slide)?;
        let shape = self.scratch.shape(slide, ShapeId(shape)).ok_or_else(|| {
            format!("Slide {number} has no shape with id {shape}. Use the ids from read_slide.")
        })?;
        Ok((slide, number, shape))
    }

    fn change_shape(&mut self, args: ShapeChange) -> Result<Value, String> {
        let (slide, number, shape) = self.shape_at(args.slide, args.shape)?;
        let id = shape.id;
        let name = what(shape);
        let mut did = Vec::new();
        let mut ops = Vec::new();
        if args.delete {
            let others = args.area.is_some()
                || args.at.is_some()
                || args.fill_color.is_some()
                || args.line_color.is_some()
                || args.table_rows.is_some();
            if others {
                return Err("delete stands alone; leave the other changes out.".into());
            }
            let label = format!("Delete {name} on slide {number}");
            return self.propose(
                label,
                vec![SlideOp::DeleteShape { slide, shape: id }],
                vec![slide],
                json!({}),
            );
        }
        let mut place = self.scratch.shape_transform(slide, id);
        if let Some(area) = &args.area {
            let area = area.read()?;
            let grid = self.grid();
            let t = grid.rect(area);
            let all = self
                .scratch
                .slide(slide)
                .into_iter()
                .flat_map(|s| &s.shapes);
            let there: Vec<(Transform, String)> = all
                .filter(|s| s.id != id)
                .filter_map(|s| {
                    let name = format!("the {} with id {}", what(s), s.id.0);
                    Some((self.room_taken(slide, s)?, name))
                })
                .collect();
            let slack = grid.width / 200;
            if let Some((_, other)) = there.iter().find(|(old, _)| overlap(&t, old, slack)) {
                return Err(format!(
                    "In {} it would cover {other}. {}",
                    area.words(),
                    free_words(&grid, &there)
                ));
            }
            let t = match (&shape.kind, place) {
                // A picture keeps its proportions.
                (ShapeKind::Picture(_), Some(old)) if old.width > 0 && old.height > 0 => {
                    let scale = (t.width as f64 / old.width as f64)
                        .min(t.height as f64 / old.height as f64);
                    let w = (old.width as f64 * scale) as Emu;
                    let h = (old.height as f64 * scale) as Emu;
                    Transform::new(t.x + (t.width - w) / 2, t.y + (t.height - h) / 2, w, h)
                }
                _ => t,
            };
            let old = place.unwrap_or_default();
            let t = Transform {
                rotation: old.rotation,
                flip_h: old.flip_h,
                flip_v: old.flip_v,
                ..t
            };
            place = Some(t);
            ops.push(SlideOp::SetTransform {
                slide,
                shape: id,
                transform: Some(t),
            });
            did.push(format!("move to {}", area.words()));
        }
        if let Some(at) = &args.at {
            if args.area.is_some() {
                return Err("Give area or box, not both.".into());
            }
            let old = place.unwrap_or_default();
            let t = Transform {
                rotation: old.rotation,
                flip_h: old.flip_h,
                flip_v: old.flip_v,
                ..read_box(&self.scratch, at)?
            };
            place = Some(t);
            ops.push(SlideOp::SetTransform {
                slide,
                shape: id,
                transform: Some(t),
            });
            did.push("move".into());
        }
        let moved = args.area.is_some() || args.at.is_some();
        match (&shape.kind, &args.table_rows) {
            (ShapeKind::Table(old), rows) if rows.is_some() || moved => {
                let t = place.ok_or("This table has no place on the slide.")?;
                let merged = |c: &SlideCell| c.grid_span > 1 || c.row_span > 1;
                if old.rows.iter().flat_map(|r| &r.cells).any(merged) {
                    return Err("This table has merged cells, so its rows cannot be changed here. Use set_text for single cells.".into());
                }
                let mut table = old.clone();
                let height = match moved {
                    false => {
                        // Down to the margin at most.
                        let grid = self.grid();
                        (grid.height - grid.margins().1 - t.y).max(t.height)
                    }
                    true => t.height,
                };
                match rows {
                    Some(rows) => {
                        fill_table(&mut table, rows, t.width, height, None)?;
                        did.push(format!("{} rows", rows.len()));
                    }
                    None => scale_table(&mut table, t.width, t.height),
                }
                let height = table.rows.iter().map(|r| r.height).sum();
                ops.retain(|op| !matches!(op, SlideOp::SetTransform { .. }));
                ops.push(SlideOp::SetTransform {
                    slide,
                    shape: id,
                    transform: Some(Transform { height, ..t }),
                });
                ops.push(SlideOp::SetTable {
                    slide,
                    shape: id,
                    table: Box::new(table),
                });
            }
            (_, Some(_)) => return Err("This shape is not a table.".into()),
            _ => {}
        }
        if let Some(color) = &args.fill_color {
            if matches!(shape.kind, ShapeKind::Table(_) | ShapeKind::Opaque(_)) {
                return Err("The fill of this shape cannot be changed.".into());
            }
            ops.push(SlideOp::SetFill {
                slide,
                shape: id,
                fill: Some(fill_of(color)?),
            });
            did.push(format!("fill {}", short(color, 20)));
        }
        if let Some(color) = &args.line_color {
            if matches!(shape.kind, ShapeKind::Table(_) | ShapeKind::Opaque(_)) {
                return Err("The outline of this shape cannot be changed.".into());
            }
            ops.push(SlideOp::SetOutline {
                slide,
                shape: id,
                outline: Some(Outline {
                    fill: Some(fill_of(color)?),
                    width: Some(12_700),
                    ..shape.outline.clone().unwrap_or_default()
                }),
            });
            did.push(format!("outline {}", short(color, 20)));
        }
        if ops.is_empty() {
            return Err(
                "Give at least one change: area, box, fill_color, line_color, table_rows or delete."
                    .into(),
            );
        }
        let label = format!("Change {name} on slide {number}: {}", did.join(", "));
        self.propose(label, ops, vec![slide], json!({}))
    }

    pub(super) fn format_shapes(&mut self, args: FormatShapesArgs) -> Result<Value, String> {
        self.each(args.changes, Self::format_shape)
    }

    fn format_shape(&mut self, args: FormatShape) -> Result<Value, String> {
        let (slide, number, shape) = self.shape_at(args.slide, args.shape)?;
        let color = args.color.as_deref().map(slide_color).transpose()?;
        let format = FormatTextArgs {
            blocks: Vec::new(),
            find: None,
            bold: args.bold,
            italic: args.italic,
            underline: args.underline,
            strike: None,
            size: args.size,
            font: args.font.clone(),
            color: None,
            highlight: None,
        };
        let (mut props, mut did) = match format.is_empty() {
            true => (Vec::new(), Vec::new()),
            false => format.props()?,
        };
        if let (Some(c), Some(text)) = (color, &args.color) {
            props.push(CharProp::Color(Some(c.unwrap_or(Color::Auto))));
            did.push(format!("color {}", short(text, 20)));
        }
        if props.is_empty() && args.align.is_none() {
            return Err("Give at least one thing to change, such as bold, size or align.".into());
        }
        let locs: Vec<(TextLoc, &TextBody)> = super::bodies(shape)
            .into_iter()
            .map(|(cell, body)| match cell {
                Some((r, c)) => (TextLoc::cell(slide, shape.id, r, c), body),
                None => (TextLoc::shape(slide, shape.id), body),
            })
            .collect();
        let mut ops = Vec::new();
        let mut found = 0;
        for (loc, body) in locs {
            let mut new = body.clone();
            for p in &mut new.paragraphs {
                let ranges = match &args.find {
                    Some(find) => occurrences(&p.text.text, find),
                    None => std::iter::once(0..p.text.len()).collect(),
                };
                found += ranges.len();
                if ranges.is_empty() {
                    continue;
                }
                for r in ranges {
                    format_range(&mut p.text, r, &props);
                }
                if args.find.is_none() {
                    props.iter().for_each(|prop| p.end.apply(prop));
                }
                if let Some(a) = args.align {
                    p.format.apply(&SlideParaProp::Align(Some(a.model())));
                }
            }
            if new != *body {
                ops.push(SlideOp::SetText {
                    loc,
                    body: Some(Box::new(new)),
                });
            }
        }
        if found == 0 {
            return Err(match &args.find {
                Some(find) => format!(
                    "\u{201c}{}\u{201d} was not found in this shape. Copy the words exactly.",
                    short(find, 60)
                ),
                None => "This shape has no text to format.".into(),
            });
        }
        if ops.is_empty() {
            return Err("The text already looks so. Nothing was proposed.".into());
        }
        if args.align.is_some() {
            did.push("alignment".into());
        }
        let label = format!(
            "Format {} on slide {number}: {}",
            what(shape),
            did.join(", ")
        );
        self.propose(label, ops, vec![slide], json!({}))
    }

    pub(super) fn edit_slides(&mut self, args: EditSlidesArgs) -> Result<Value, String> {
        let slides: Vec<(SlideId, usize)> = match args.slides.as_slice() {
            [] => (1..)
                .zip(self.scratch.slide_ids())
                .map(|(n, id)| (*id, n))
                .collect(),
            ids => ids
                .iter()
                .map(|id| self.slide_number(*id))
                .collect::<Result<_, _>>()?,
        };
        if args.notes.is_some() && slides.len() != 1 {
            return Err(
                "notes go to one slide: name it in slides. Call this tool once for each slide."
                    .into(),
            );
        }
        let notes = args.notes.as_deref().map(super::slide_text).transpose()?;
        let mut did = Vec::new();
        let layout = args.layout.as_ref().map(|l| self.layout(l)).transpose()?;
        if layout.is_some() {
            did.push("layout");
        }
        if args.transition.is_some() {
            did.push("transition");
        }
        match args.hidden {
            Some(true) => did.push("hidden"),
            Some(false) => did.push("shown"),
            None => {}
        }
        if notes.is_some() {
            did.push("notes");
        }
        if did.is_empty() {
            return Err(
                "Give at least one change: layout, transition, hidden or notes. set_background changes the background.".into(),
            );
        }
        let mut ops = Vec::new();
        // Places a layout adds get ids far from those the user makes.
        let mut copy = self.scratch.clone();
        if layout.is_some() {
            let next = copy.new_shape_id().0;
            copy.keep_ids_below(fresh_ids(next));
        }
        for (id, _) in &slides {
            let slide = *id;
            if let Some(layout) = layout {
                let refused = |e| format!("The layout cannot be used: {e}.");
                for op in copy.layout_ops(slide, layout).map_err(refused)? {
                    copy.apply(&op).map_err(refused)?;
                    ops.push(op);
                }
            }
            if let Some(t) = args.transition {
                let kind = match t {
                    TransitionArg::None => None,
                    TransitionArg::Fade => Some(TransitionKind::Fade {
                        through_black: false,
                    }),
                    TransitionArg::Push => Some(TransitionKind::Push(MoveDirection::Left)),
                    TransitionArg::Wipe => Some(TransitionKind::Wipe(MoveDirection::Left)),
                };
                ops.push(SlideOp::SetTransition {
                    slide,
                    transition: kind.map(Transition::new),
                });
            }
            if let Some(hidden) = args.hidden {
                ops.push(SlideOp::SetHidden { slide, hidden });
            }
            if let Some(notes) = &notes {
                ops.push(SlideOp::SetNotes {
                    slide,
                    notes: Some(notes.clone()).filter(|n| !n.trim().is_empty()),
                });
            }
        }
        let on = match slides.as_slice() {
            [(_, number)] => format!("slide {number}"),
            all if args.slides.is_empty() => format!("all {} slides", all.len()),
            all => format!("{} slides", all.len()),
        };
        let ids = slides.into_iter().map(|(id, _)| id).collect();
        self.propose(
            format!("Change {on}: {}", did.join(", ")),
            ops,
            ids,
            json!({}),
        )
    }

    pub(super) fn move_slides(&mut self, args: MoveSlidesArgs) -> Result<Value, String> {
        let moving: Vec<SlideId> = args
            .slides
            .iter()
            .map(|id| self.slide_number(*id).map(|(id, _)| id))
            .collect::<Result<_, _>>()?;
        let different: BTreeSet<SlideId> = moving.iter().copied().collect();
        if moving.is_empty() || different.len() != moving.len() {
            return Err("slides must name each slide to move once.".into());
        }
        if args.after != 0 {
            self.slide_number(args.after)?;
            if different.contains(&SlideId(args.after)) {
                return Err("after must be a slide that stays where it is, or 0.".into());
            }
        }
        // Worked out on a copy, as each move shifts the others.
        let mut copy = self.scratch.clone();
        let mut ops = Vec::new();
        let mut last = SlideId(args.after);
        for id in moving {
            let from = copy.slide_index(id).unwrap_or(0);
            let index = match copy.slide_index(last) {
                None => 0,
                Some(i) if from <= i => i,
                Some(i) => i + 1,
            };
            if index != from {
                let op = copy
                    .move_slide_op(id, index)
                    .map_err(|e| format!("The slide cannot be moved: {e}."))?;
                copy.apply(&op)
                    .map_err(|e| format!("The slide cannot be moved: {e}."))?;
                ops.push(op);
            }
            last = id;
        }
        if ops.is_empty() {
            return Err("The slides already are in this order. Nothing was proposed.".into());
        }
        let label = match args.slides.len() {
            1 => "Move a slide".to_owned(),
            n => format!("Move {n} slides"),
        };
        let order: Vec<u64> = copy.slide_ids().iter().map(|id| id.0).collect();
        self.propose(label, ops, Vec::new(), json!({"slides_in_order": order}))
    }

    pub(super) fn set_theme(&mut self, args: ThemeArgs) -> Result<Value, String> {
        if args.accents.len() > 6 {
            return Err("There are 6 accent colors; give at most 6.".into());
        }
        let mut colors: Vec<(usize, u32)> = Vec::new();
        let main = [&args.dark, &args.light, &args.dark2, &args.light2];
        let given = (0..)
            .zip(main)
            .filter_map(|(slot, c)| Some((slot, c.as_ref()?)));
        for (slot, text) in given.chain((4..).zip(&args.accents)) {
            let color =
                parse_color(text)?.ok_or("A theme color cannot be none. Give it as #RRGGBB.")?;
            colors.push((slot, color));
        }
        let font = |name: &Option<String>| match name.as_deref().map(str::trim) {
            Some(n)
                if n.is_empty() || n.chars().count() > 31 || n.chars().any(char::is_control) =>
            {
                Err("A font must be a font name, such as Calibri.".to_owned())
            }
            other => Ok(other.map(str::to_owned)),
        };
        let (heading, body) = (font(&args.heading_font)?, font(&args.body_font)?);
        let mut ops = Vec::new();
        for (id, master) in &self.scratch.masters {
            let mut theme = master.theme.clone();
            for (slot, color) in &colors {
                theme.colors[*slot] = *color;
            }
            if let Some(f) = &heading {
                theme.major.latin.clone_from(f);
            }
            if let Some(f) = &body {
                theme.minor.latin.clone_from(f);
            }
            if theme == master.theme {
                continue;
            }
            // Words that are too pale to read are worse than the old look.
            let (dark, light) = (brightness(theme.colors[0]), brightness(theme.colors[1]));
            if !colors.is_empty() && (dark - light).abs() < 0.4 {
                return Err(
                    "dark and light are too alike to read text in one on the other. Choose a darker and a lighter color."
                        .into(),
                );
            }
            if !colors.is_empty() {
                theme.color_name = "Custom".into();
            }
            if heading.is_some() || body.is_some() {
                theme.font_name = "Custom".into();
            }
            ops.push(SlideOp::SetTheme {
                master: *id,
                theme: Box::new(theme),
            });
        }
        if ops.is_empty() {
            return Err("Give at least one new color or font for the theme.".into());
        }
        let mut did = Vec::new();
        if !colors.is_empty() {
            did.push("colors");
        }
        if heading.is_some() || body.is_some() {
            did.push("fonts");
        }
        let label = format!("Change the {} of the theme", did.join(" and "));
        let note =
            json!({"note": "All slides follow, except where a color or font was set by hand."});
        self.propose(label, ops, Vec::new(), note)
    }
}

/// An empty place of the layout, which a new shape may take. The title stays.
fn is_free_place(shape: &Shape) -> bool {
    let empty = shape.text().is_none_or(|t| t.to_plain().trim().is_empty());
    let place = shape
        .placeholder
        .as_ref()
        .is_some_and(|p| !p.kind.is_footer() && p.kind.master_kind() != PlaceholderKind::Title);
    place && empty && matches!(shape.kind, ShapeKind::Auto(_))
}

/// A shape in words.
fn what(shape: &Shape) -> &'static str {
    match (&shape.kind, place_name(shape)) {
        (ShapeKind::Table(_), _) => "table",
        (ShapeKind::Picture(_), _) => "picture",
        (_, Some(place)) => place,
        (ShapeKind::Auto(a), _) if a.connector => "line",
        (ShapeKind::Auto(a), _) if a.text_box => "text box",
        (ShapeKind::Auto(_), _) => "shape",
        (ShapeKind::Opaque(_), _) => "object",
    }
}

fn free_area(grid: &Grid, there: &[(Transform, String)]) -> Option<Area> {
    let mut taken = [[false; GRID as usize]; GRID as usize];
    for area in there.iter().filter_map(|(t, _)| grid.cells(t)) {
        for row in &mut taken[area.top as usize..=area.bottom as usize] {
            row[area.left as usize..=area.right as usize].fill(true);
        }
    }
    largest_free(&taken)
}

fn free_words(grid: &Grid, there: &[(Transform, String)]) -> String {
    match free_area(grid, there) {
        Some(a) => format!("The largest free area is {}.", a.words()),
        None => "The slide is full.".into(),
    }
}

/// Gives a table these texts, at a size at which they fit the height. Cells
/// keep their look; new ones take that of the row above.
fn fill_table(
    table: &mut SlideTable,
    rows: &[Vec<Value>],
    width: Emu,
    height: Emu,
    size: Option<f64>,
) -> Result<(), String> {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    if columns == 0 || rows.len() > MAX_ROWS || columns > MAX_COLUMNS {
        return Err(format!(
            "A table on a slide has 1 to {MAX_ROWS} rows and 1 to {MAX_COLUMNS} columns. Put more on another slide."
        ));
    }
    let texts: Vec<Vec<String>> = rows
        .iter()
        .map(|row| {
            let mut cells: Vec<String> = row.iter().map(cell_text).collect::<Result<_, _>>()?;
            cells.resize(columns, String::new());
            Ok(cells)
        })
        .collect::<Result<_, String>>()?;
    // Wider columns for longer texts, none less than half of the average.
    let longest = |c: usize| {
        let lens = texts
            .iter()
            .map(|r| r[c].chars().filter(|x| !is_sign(*x)).count());
        lens.max().unwrap_or(0).clamp(4, 40) as f64
    };
    let weights: Vec<f64> = (0..columns).map(longest).collect();
    let average = weights.iter().sum::<f64>() / columns as f64;
    let weights: Vec<f64> = weights.into_iter().map(|w| w.max(average / 2.0)).collect();
    let all: f64 = weights.iter().sum();
    let mut widths: Vec<Emu> = weights
        .iter()
        .map(|w| (width as f64 * w / all) as Emu)
        .collect();
    if let Some(last) = widths.last_mut() {
        *last += width
            - weights
                .iter()
                .map(|w| (width as f64 * w / all) as Emu)
                .sum::<Emu>();
    }
    let row_height = |row: &[String], size: f64| {
        let most = row
            .iter()
            .zip(&widths)
            .map(|(t, w)| lines(t, size, *w as f64 / EMU_PER_POINT - INSET.0))
            .fold(1.0, f64::max);
        ((most * size * LINE + INSET.1) * EMU_PER_POINT) as Emu
    };
    let fits = |size: f64| texts.iter().map(|r| row_height(r, size)).sum::<Emu>() <= height;
    let size = match size {
        Some(s) if fits(s) => s,
        Some(s) => {
            return Err(format!(
                "The table does not fit in this area at {s} points. Use a smaller size, a larger area or fewer rows."
            ));
        }
        None => fitting(18.0, fits).ok_or(
            "The table does not fit in this area, even at 12 points. Use a larger area, fewer rows or shorter texts.",
        )?,
    };
    // Rows a little higher than their text, if there is room.
    let used: Emu = texts.iter().map(|r| row_height(r, size)).sum();
    let extra = ((height - used) / texts.len() as Emu).clamp(0, 120_000);
    let mut made: Vec<SlideRow> = Vec::with_capacity(texts.len());
    for (r, row) in texts.iter().enumerate() {
        let cells = row
            .iter()
            .enumerate()
            .map(|(c, text)| {
                let same = table.cell(r, c);
                let above = made.last().and_then(|row| row.cells.get(c));
                let mut cell = same
                    .or(above.filter(|_| r > 1))
                    .cloned()
                    .unwrap_or_else(|| SlideCell::new(""));
                let para = [NewPara::Text(text.clone())];
                cell.text = with_paragraphs(&cell.text, &para)?;
                set_size(&mut cell.text, size);
                Ok(cell)
            })
            .collect::<Result<_, String>>()?;
        made.push(SlideRow {
            height: row_height(row, size) + extra,
            cells,
        });
    }
    table.columns = widths;
    table.rows = made;
    Ok(())
}

fn scale_table(table: &mut SlideTable, width: Emu, height: Emu) {
    let by = |new: Emu, old: Emu| new as f64 / old.max(1) as f64;
    let wide = by(width, table.columns.iter().sum());
    // Rows are never made lower than their text may need.
    let high = by(height, table.rows.iter().map(|r| r.height).sum()).max(1.0);
    for c in &mut table.columns {
        *c = (*c as f64 * wide) as Emu;
    }
    for r in &mut table.rows {
        r.height = (r.height as f64 * high) as Emu;
    }
}

/// Names, descriptions and schemas of the tools here.
pub(super) fn schemas() -> Vec<(&'static str, String, Value)> {
    let text = |d: &str| json!({"type": "string", "description": d});
    let slide = json!({"type": "integer", "description": "Id of the slide."});
    let shape = json!({"type": "integer", "description": "Id of the shape."});
    let color = text("As in draw.");
    let place = json!({
        "type": "array",
        "items": {"type": "number"},
        "description": "Instead of area: [left, top, width, height] in the units of draw; may lie on other shapes.",
    });
    let align = json!({"type": "string", "enum": ["left", "center", "right", "justify"]});
    let area = json!({
        "type": "object",
        "description": "Place on a grid of 12 columns and 12 rows inside the margins; a title usually takes rows 1-2.",
        "properties": {"columns": text("Such as 1-6."), "rows": text("Such as 3-12.")},
        "required": ["columns", "rows"],
        "additionalProperties": false,
    });
    let rows = json!({
        "type": "array",
        "description": "Of a table: rows of texts, the header first.",
        "items": {"type": "array", "items": {"type": ["string", "number", "null"]}},
    });
    let paragraphs = json!({
        "type": "array",
        "description": "Text, one entry per paragraph.",
        "items": object(json!({"text": {"type": "string"}, "level": {"type": "integer"}}), &["text"]),
    });
    let kinds = [
        "text",
        "rectangle",
        "rounded",
        "ellipse",
        "arrow_right",
        "arrow_down",
        "chevron",
        "line",
        "table",
        "picture",
    ];
    vec![
        (
            "add_shapes",
            "Put text boxes, shapes, tables and pictures of the presentation on a slide. Without a place they share the free space evenly. Text gets the largest size that fits.".into(),
            object(
                json!({
                    "slide": slide,
                    "shapes": {"type": "array", "items": object(
                        json!({
                            "kind": {"type": "string", "enum": kinds},
                            "paragraphs": paragraphs,
                            "rows": rows,
                            "picture": text("Name of a picture, from get_outline."),
                            "area": area,
                            "box": place,
                            "fill_color": color,
                            "line_color": color,
                            "font_color": color,
                            "size": {"type": "number", "description": "Font size in points."},
                            "bold": {"type": "boolean"},
                            "align": align,
                        }),
                        &["kind"],
                    )},
                }),
                &["slide", "shapes"],
            ),
        ),
        (
            "change_shapes",
            "Move, resize, recolor or delete shapes, or give a table new rows.".into(),
            changes(
                json!({
                    "slide": slide,
                    "shape": shape,
                    "area": area,
                    "box": place,
                    "fill_color": color,
                    "line_color": color,
                    "table_rows": rows,
                    "delete": {"type": "boolean"},
                }),
                &["slide", "shape"],
            ),
        ),
        (
            "format_text",
            "Format all the text of shapes and tables, or some words in them.".into(),
            changes(
                json!({
                    "slide": slide,
                    "shape": shape,
                    "find": text("Only these words. Default: all of the text."),
                    "bold": {"type": "boolean"},
                    "italic": {"type": "boolean"},
                    "underline": {"type": "boolean"},
                    "size": {"type": "number", "description": "In points."},
                    "font": {"type": "string"},
                    "color": color,
                    "align": align,
                }),
                &["slide", "shape"],
            ),
        ),
        (
            "edit_slides",
            "Give slides another layout, a transition, notes, or hide them.".into(),
            object(
                json!({
                    "slides": {"type": "array", "items": {"type": "integer"}, "description": "Ids. Default: all slides."},
                    "layout": {"type": ["string", "integer"], "description": "Name of the layout; the text is kept."},
                    "transition": {"type": "string", "enum": ["none", "fade", "push", "wipe"]},
                    "hidden": {"type": "boolean", "description": "Left out of the show."},
                    "notes": text("Speaker notes, for one slide."),
                }),
                &[],
            ),
        ),
        (
            "move_slides",
            "Move slides, in the order given.".into(),
            object(
                json!({
                    "slides": {"type": "array", "items": {"type": "integer"}, "description": "Ids."},
                    "after": {"type": "integer", "description": "Id of the slide they follow; 0 for the start."},
                }),
                &["slides", "after"],
            ),
        ),
        (
            "set_theme",
            "Change the colors and fonts of the whole presentation at once.".into(),
            object(
                json!({
                    "dark": text("Text on light backgrounds, #RRGGBB."),
                    "light": text("Light backgrounds, #RRGGBB."),
                    "dark2": text("#RRGGBB."),
                    "light2": text("#RRGGBB."),
                    "accents": {"type": "array", "items": {"type": "string"}, "description": "Up to 6 colors, #RRGGBB."},
                    "heading_font": {"type": "string"},
                    "body_font": {"type": "string"},
                }),
                &[],
            ),
        ),
    ]
}

/// The most changes one call takes, for the descriptions.
const _: () = assert!(MAX_CHANGES >= MAX_SHAPES);

#[cfg(test)]
mod tests {
    use super::*;

    fn area(left: i64, top: i64, right: i64, bottom: i64) -> Area {
        Area {
            left,
            top,
            right,
            bottom,
        }
    }

    const WIDE: Grid = Grid {
        width: 12_192_000,
        height: 6_858_000,
    };

    #[test]
    fn a_shape_on_the_grid_reads_back_as_its_area() {
        for a in [
            area(0, 0, 11, 11),
            area(0, 2, 5, 11),
            area(6, 2, 11, 7),
            area(3, 3, 3, 3),
        ] {
            let t = WIDE.rect(a);
            assert_eq!(WIDE.cells(&t), Some(a));
            assert!(t.x >= 487_680 && t.x + t.width <= 12_192_000 - 487_680);
            assert!(t.y >= 274_320 && t.y + t.height <= 6_858_000 - 274_320);
        }
        let off = Transform::new(-2_000_000, 0, 1_000_000, 1_000_000);
        assert_eq!(WIDE.cells(&off), None);
        let sent = |c: &str, r: &str| {
            let (columns, rows) = (c.to_owned(), r.to_owned());
            AreaArg { columns, rows }.read()
        };
        assert_eq!(sent("1-6", "3:12"), Ok(area(0, 2, 5, 11)));
        assert_eq!(sent("4", "4"), Ok(area(3, 3, 3, 3)));
        assert!(sent("0-6", "1-2").is_err() && sent("1-13", "1-2").is_err());
        assert!(sent("6-1", "1-2").is_err() && sent("left", "1-2").is_err());
    }

    #[test]
    fn neighbours_do_not_overlap() {
        let slack = WIDE.width / 200;
        let (left, right) = (WIDE.rect(area(0, 2, 5, 11)), WIDE.rect(area(6, 2, 11, 11)));
        assert!(!overlap(&left, &right, slack));
        assert!(overlap(&left, &WIDE.rect(area(5, 5, 8, 8)), slack));
        // Turned by a quarter, a wide shape is a high one.
        let wide = Transform {
            rotation: 5_400_000,
            ..Transform::new(0, 0, 400, 200)
        };
        assert_eq!(outer(&wide), Transform::new(100, -100, 200, 400));
    }

    #[test]
    fn free_space_is_found_and_shared() {
        let mut taken = [[false; 12]; 12];
        assert_eq!(largest_free(&taken), Some(area(0, 0, 11, 11)));
        taken[0].fill(true);
        taken[1].fill(true);
        for row in &mut taken[2..12] {
            row[..5].fill(true);
        }
        assert_eq!(largest_free(&taken), Some(area(5, 2, 11, 11)));
        assert_eq!(
            split(area(0, 2, 11, 11), 3),
            Some(vec![
                area(0, 2, 3, 11),
                area(4, 2, 7, 11),
                area(8, 2, 11, 11)
            ])
        );
        let six = split(area(0, 2, 11, 11), 6).unwrap();
        assert_eq!((six[0], six[5]), (area(0, 2, 3, 6), area(8, 7, 11, 11)));
        assert_eq!(split(area(0, 0, 2, 11), 2), None);
        assert_eq!(largest_free(&[[true; 12]; 12]), None);
    }

    #[test]
    fn long_text_is_smaller() {
        // 100 letters at 18 points are 900 points wide: 3 lines of 400.
        assert_eq!(lines(&"a".repeat(100), 18.0, 400.0), 3.0);
        assert_eq!(lines("कि", 18.0, 400.0), 1.0);
        assert_eq!(fitting(18.0, |s| s <= 15.0), Some(14.0));
        assert_eq!(fitting(18.0, |_| false), None);
    }
}
