//! Equations in the text: read from their markup, laid out in the size of
//! the text around them and kept until one of the two changes.

use std::collections::HashMap;
use std::sync::Arc;

use ed_math::{Align, Display, Layout, MathFont, Row, Settings, Shaped, Words};
use ed_model::doc::{Opaque, ParaFormat, is_break, stands_alone};
use ed_render::{Color, FontId, Item, PathCmd, Point, Rect};
use ed_text::{FamilyId, ObjectBox, RunStyle, ShapedText, Shaper, StyledRun};

use super::para::Geometry;
use super::runs::{ObjectKind, Paint, opaque_label};

/// Fonts with the measures that equations need, the best first.
const FONTS: [&str; 6] = [
    "Cambria Math",
    "STIX Two Math",
    "Latin Modern Math",
    "XITS Math",
    "TeX Gyre Termes Math",
    "Asana Math",
];
/// The look of the letters in a new equation, as Word writes it.
pub(crate) const LOOK: &str =
    r#"<w:rPr><w:rFonts w:ascii="Cambria Math" w:hAnsi="Cambria Math"/><w:i/></w:rPr>"#;
const HINT: &str = "Type equation here.";
const HINT_COLOR: Color = Color(0x8A8A8AFF);
/// More than any page shows; then the oldest are forgotten all at once.
const MOST_KEPT: usize = 4_000;

/// An equation as its markup has it.
#[derive(Debug, PartialEq)]
pub(crate) struct Read {
    pub row: Row,
    /// The markup of the look that most of it has; those parts have none of
    /// their own in `row`.
    pub look: String,
    /// On a line of its own: how it stands there.
    pub display: Option<Option<Align>>,
}

impl Read {
    pub fn new(raw: &str) -> Option<Read> {
        let (mut row, display) = match ed_math::read(raw) {
            Ok(row) => (row, None),
            Err(_) => {
                let mut d = ed_math::read_display(raw).ok()?;
                let row = match d.equations.len() {
                    0 | 1 => d.equations.pop().unwrap_or_default(),
                    _ => vec![ed_math::Kind::Lines(d.equations).into()],
                };
                (row, Some(d.align))
            }
        };
        let look = first_look(&row).unwrap_or(LOOK).to_string();
        drop_look(&mut row, &look);
        ed_math::tidy(&mut row);
        Some(Read { row, look, display })
    }

    pub fn markup(&self) -> String {
        match self.display {
            None => ed_math::write(&self.row, &self.look),
            Some(align) => {
                let equations = vec![self.row.clone()];
                ed_math::write_display(&Display { align, equations }, &self.look)
            }
        }
    }
}

fn first_look(row: &Row) -> Option<&str> {
    let own = |n: &'_ ed_math::Node| n.as_text().is_some() && n.format.is_some();
    let here = row
        .iter()
        .find(|n| own(n))
        .and_then(|n| n.format.as_deref());
    here.or_else(|| {
        let slots = row.iter().flat_map(|n| n.slots());
        slots.into_iter().find_map(|r| first_look(r))
    })
}

fn drop_look(row: &mut Row, look: &str) {
    for node in row {
        if node.format.as_deref() == Some(look) {
            node.format = None;
        }
        node.slots_mut()
            .into_iter()
            .for_each(|r| drop_look(r, look));
    }
}

/// The colour that the markup of a look names.
pub(crate) fn color_in(look: &str) -> Option<u32> {
    let at = look.find("color ").or_else(|| look.find("srgbClr "))?;
    let tag = &look[at..at + look[at..].find('>')?];
    let value = &tag[tag.find("val=")? + 5..];
    u32::from_str_radix(value.get(..6)?, 16).ok()
}

/// An equation as it stands in a line.
#[derive(Clone, Debug, PartialEq)]
pub struct EquationBox {
    pub layout: Layout,
    /// How far from the left end of its room it begins.
    pub left: f32,
    pub width: f32,
    /// Shown while there is nothing in it.
    hint: Option<ShapedText>,
    /// For the looks that the layout counts: colours that are not that of
    /// the text around it.
    colors: Vec<Option<u32>>,
    /// It fills the width of the column.
    pub fills: bool,
}

impl EquationBox {
    /// Without the room beside it.
    pub(crate) fn own_width(&self) -> f32 {
        let hint = self.hint.as_ref().map_or(0.0, |h| h.width);
        hint.max(self.layout.width)
    }

    /// Its parts, with the left end of its room on the baseline at `at`.
    pub(crate) fn items(&self, at: Point, size: f32, color: u32, paper: bool) -> Vec<Item> {
        let at = Point::new(at.x + self.left, at.y);
        let moved = |r: &Rect| Rect::new(r.x + at.x, r.y + at.y, r.w, r.h);
        let moved_point = |p: Point| Point::new(p.x + at.x, p.y + at.y);
        let ink = |format: usize| {
            let own = format.checked_sub(1).and_then(|i| self.colors.get(i));
            Color((own.copied().flatten().unwrap_or(color) << 8) | 0xFF)
        };
        let mut out = Vec::new();
        if let Some(hint) = self.hint.as_ref().filter(|_| !paper) {
            out.push(Item::Glyphs {
                origin: at,
                size,
                color: HINT_COLOR,
                glyphs: hint.glyphs.clone(),
            });
            return out;
        }
        for run in &self.layout.runs {
            out.push(Item::Glyphs {
                origin: Point::new(at.x + run.origin.x, at.y + run.origin.y),
                size: run.size,
                color: ink(run.format),
                glyphs: run.glyphs.clone(),
            });
        }
        out.extend(self.layout.rules.iter().map(|r| Item::Rect {
            rect: moved(&r.rect),
            color: ink(r.format),
        }));
        out.extend(self.layout.strokes.iter().map(|s| Item::Path {
            cmds: s.path.iter().map(|c| c.map(moved_point)).collect(),
            color: ink(s.format),
            stroke: Some(s.width),
        }));
        if !paper {
            let edge = |r| Item::Path {
                cmds: frame(r),
                color: HINT_COLOR,
                stroke: Some(0.75),
            };
            out.extend(self.layout.empty.iter().map(|r| edge(moved(r))));
        }
        out
    }
}

pub(crate) fn frame(r: Rect) -> Vec<PathCmd> {
    let (right, bottom) = (r.x + r.w, r.y + r.h);
    vec![
        PathCmd::MoveTo(Point::new(r.x, r.y)),
        PathCmd::LineTo(Point::new(right, r.y)),
        PathCmd::LineTo(Point::new(right, bottom)),
        PathCmd::LineTo(Point::new(r.x, bottom)),
        PathCmd::Close,
    ]
}

pub(crate) struct Face {
    font: MathFont,
    id: FontId,
    family: FamilyId,
}

impl Face {
    pub(crate) fn find<S: Shaper>(shaper: &S) -> Option<Face> {
        FONTS.iter().find_map(|name| {
            let found = shaper.match_font(name);
            if found.substituted {
                return None;
            }
            let letter = StyledRun {
                len: 1,
                style: RunStyle {
                    family: found.family,
                    ..RunStyle::new(16.0)
                },
            };
            let id = shaper.shape_runs("x", &[letter]).glyphs.first()?.font;
            let origin = shaper.origin(id)?;
            let font = MathFont::new(Arc::from(origin.bytes.as_ref()), origin.index).ok()?;
            let family = found.family;
            Some(Face { font, id, family })
        })
    }
}

/// The words in an equation, shaped like other text.
struct Text<'a, S> {
    shaper: &'a S,
    family: FamilyId,
}

impl<S: Shaper> Words for Text<'_, S> {
    fn shape(&self, text: &str, size: f32, bold: bool, italic: bool) -> Shaped {
        let style = RunStyle {
            family: self.family,
            bold,
            italic,
            ..RunStyle::new(size)
        };
        let len = text.len();
        let shaped = self.shaper.shape_runs(text, &[StyledRun { len, style }]);
        Shaped {
            width: shaped.width,
            ascent: shaped.ascent,
            descent: shaped.descent,
            glyphs: shaped.glyphs,
            stops: shaped
                .clusters
                .iter()
                .map(|c| (c.text.start, c.x))
                .collect(),
        }
    }
}

#[derive(PartialEq, Eq, Hash)]
struct Key {
    raw: Arc<str>,
    size: u32,
    room: u32,
    own_line: bool,
}

/// What is known of the equations of a document.
#[derive(Default)]
pub struct Equations {
    face: Option<Option<Face>>,
    laid: HashMap<Key, Arc<EquationBox>>,
}

impl Equations {
    pub fn clear(&mut self) {
        self.laid.clear();
    }

    /// The equation `o` in letters of `size` pixels. Where it cannot be read
    /// or there is no font for it, its text in a grey box.
    pub(crate) fn shown<S: Shaper>(
        &mut self,
        shaper: &S,
        o: &Opaque,
        size: f32,
        at: Place,
    ) -> (ObjectBox, ObjectKind) {
        let key = Key {
            raw: o.raw.clone(),
            size: size.to_bits(),
            room: at.room.to_bits(),
            own_line: at.alone,
        };
        let done = match self.laid.get(&key) {
            Some(done) => Some(done.clone()),
            None => {
                let face = self.face.get_or_insert_with(|| Face::find(shaper));
                let done = face
                    .as_ref()
                    .and_then(|f| laid(f, shaper, &o.raw, size, at));
                done.map(|done| {
                    let done = Arc::new(done);
                    if self.laid.len() >= MOST_KEPT {
                        self.laid.clear();
                    }
                    self.laid.insert(key, done.clone());
                    done
                })
            }
        };
        let Some(done) = done else {
            let label = opaque_label(&o.kind, &o.text);
            let object = ObjectBox {
                width: shaper.shape(&label, size * 0.85).width + 8.0,
                ascent: size * 0.95,
                descent: size * 0.25,
            };
            return (object, ObjectKind::Opaque(label));
        };
        let object = ObjectBox {
            width: done.width,
            ascent: done.layout.ascent.max(size * 0.95),
            descent: done.layout.descent.max(size * 0.25),
        };
        (object, ObjectKind::Equation(done))
    }
}

/// Where in a paragraph an equation stands.
#[derive(Clone, Copy)]
pub(crate) struct Place {
    /// The width that it can have.
    room: f32,
    alone: bool,
}

impl Place {
    pub fn new(text: &str, at: usize, width: f32, format: impl Fn() -> ParaFormat) -> Place {
        let g = Geometry::of(&format());
        let first = if text[..at].contains(is_break) {
            0.0
        } else {
            g.first
        };
        Place {
            // Not to be too wide for it by a rounding.
            room: (width - g.left - g.right - first - 0.05).max(40.0),
            alone: stands_alone(text, at),
        }
    }
}

/// Whether one of the equations has the width of the column.
pub(crate) fn fills(paints: &[Paint]) -> bool {
    let fills = |p: &Paint| matches!(&p.object, Some(ObjectKind::Equation(e)) if e.fills);
    paints.iter().any(fills)
}

/// An equation by itself, as on a line of its own.
pub(crate) fn drawn<S: Shaper>(face: &Face, shaper: &S, row: &Row, size: f32) -> Layout {
    let words = Text {
        shaper,
        family: face.family,
    };
    let settings = Settings {
        font: &face.font,
        id: face.id,
        words: &words,
        size,
        display: true,
        width: None,
    };
    ed_math::layout(row, &settings)
}

fn laid<S: Shaper>(
    face: &Face,
    shaper: &S,
    raw: &str,
    size: f32,
    Place { room, alone }: Place,
) -> Option<EquationBox> {
    let read = Read::new(raw)?;
    let words = Text {
        shaper,
        family: face.family,
    };
    let fills = alone && read.display.is_some();
    let settings = Settings {
        font: &face.font,
        id: face.id,
        words: &words,
        size,
        display: fills,
        width: Some(room),
    };
    let layout = ed_math::layout(&read.row, &settings);
    let hint = read.row.is_empty().then(|| {
        let style = RunStyle {
            family: face.family,
            ..RunStyle::new(size)
        };
        let len = HINT.len();
        shaper.shape_runs(HINT, &[StyledRun { len, style }])
    });
    let own = hint.as_ref().map_or(layout.width, |h| h.width);
    let free = (room - own).max(0.0);
    let left = match read.display.flatten() {
        _ if !fills => 0.0,
        Some(Align::Left) => 0.0,
        Some(Align::Right) => free,
        Some(Align::Center) | None => free / 2.0,
    };
    let usual = color_in(&read.look);
    let colors = layout.formats.iter().map(|f| color_in(f));
    Some(EquationBox {
        colors: colors.map(|c| c.filter(|_| c != usual)).collect(),
        left,
        width: if fills { room.max(own) } else { own },
        hint,
        layout,
        fills,
    })
}
