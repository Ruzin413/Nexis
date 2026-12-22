//! A font for equations: its letters, and the table `MATH` that says how to
//! put them together.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use ed_render::{PathCmd, Point};
use skrifa::{DrawMemory, Font, FontRef, GlyphId, PathSink, ScalerFont, Tag};

/// Distances in em; positive ones go up or to the right.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Constants {
    pub script_scale: f32,
    pub script_script_scale: f32,
    pub delimited_min_height: f32,
    pub display_operator_min_height: f32,
    pub values: [f32; 51],
    pub degree_raise: f32,
}

/// The places in [`Constants::values`], in the order of the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum C {
    Leading,
    Axis,
    AccentBase,
    FlatAccentBase,
    SubDown,
    SubTopMax,
    SubDropMin,
    SupUp,
    SupUpCramped,
    SupBottomMin,
    SupDropMax,
    SubSupGapMin,
    SupBottomMaxWithSub,
    SpaceAfterScript,
    UpperLimitGap,
    UpperLimitRise,
    LowerLimitGap,
    LowerLimitDrop,
    StackTopUp,
    StackTopUpDisplay,
    StackBottomDown,
    StackBottomDownDisplay,
    StackGap,
    StackGapDisplay,
    StretchTopUp,
    StretchBottomDown,
    StretchGapAbove,
    StretchGapBelow,
    NumeratorUp,
    NumeratorUpDisplay,
    DenominatorDown,
    DenominatorDownDisplay,
    NumeratorGap,
    NumeratorGapDisplay,
    FractionRule,
    DenominatorGap,
    DenominatorGapDisplay,
    SkewedGapX,
    SkewedGapY,
    OverbarGap,
    OverbarRule,
    OverbarExtra,
    UnderbarGap,
    UnderbarRule,
    UnderbarExtra,
    RadicalGap,
    RadicalGapDisplay,
    RadicalRule,
    RadicalExtra,
    KernBeforeDegree,
    KernAfterDegree,
}

impl std::ops::Index<C> for Constants {
    type Output = f32;

    fn index(&self, c: C) -> &f32 {
        &self.values[c as usize]
    }
}

/// What a font without the table gets: the values of a typical one.
const TYPICAL: Constants = Constants {
    script_scale: 0.7,
    script_script_scale: 0.55,
    delimited_min_height: 1.3,
    display_operator_min_height: 1.3,
    values: [
        0.15, 0.25, 0.47, 0.66, 0.21, 0.37, 0.05, 0.36, 0.29, 0.12, 0.25, 0.16, 0.34, 0.056, 0.111,
        0.111, 0.167, 0.6, 0.444, 0.677, 0.345, 0.686, 0.12, 0.28, 0.111, 0.6, 0.2, 0.167, 0.394,
        0.677, 0.345, 0.686, 0.04, 0.12, 0.04, 0.04, 0.12, 0.35, 0.096, 0.12, 0.04, 0.04, 0.12,
        0.04, 0.04, 0.05, 0.148, 0.04, 0.04, 0.278, -0.556,
    ],
    degree_raise: 0.6,
};

/// The size of a glyph for an em of 1, `descent` below the baseline positive.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Metrics {
    pub advance: f32,
    pub ascent: f32,
    pub descent: f32,
    pub left: f32,
    pub right: f32,
}

/// A part of a tall or wide sign that is put together.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AssemblyPart {
    pub glyph: u32,
    pub start: f32,
    pub end: f32,
    pub advance: f32,
    pub extends: bool,
}

/// The larger forms of a sign: whole glyphs with their size, smallest first,
/// and the parts of any size beyond.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Construction {
    pub variants: Vec<(u32, f32)>,
    pub parts: Vec<AssemblyPart>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Corner {
    TopRight,
    TopLeft,
    BottomRight,
    BottomLeft,
}

/// Height limits and one kern more than those.
type Kern = (Vec<f32>, Vec<f32>);

#[derive(thiserror::Error, Debug, PartialEq, Eq)]
#[error("not a font that can be read")]
pub struct FontError;

pub struct MathFont {
    font: Font,
    scaler: ScalerFont,
    em: f32,
    pub constants: Constants,
    /// Whether the font has the table for equations.
    pub is_math: bool,
    pub min_overlap: f32,
    italics: HashMap<u32, f32>,
    accents: HashMap<u32, f32>,
    kerns: HashMap<(u32, Corner), Kern>,
    vertical: HashMap<u32, Construction>,
    horizontal: HashMap<u32, Construction>,
    metrics: Mutex<HashMap<u32, Metrics>>,
}

impl MathFont {
    /// Font `index` of a file; Cambria Math is number 1 of `cambria.ttc`.
    pub fn new(data: Arc<[u8]>, index: u32) -> Result<MathFont, FontError> {
        let table = FontRef::from_index(&data, index).map_err(|_| FontError)?;
        let table = table.table_data(Tag::new(b"MATH"));
        let font = Font::new(data.to_vec(), index).ok_or(FontError)?;
        if font.num_glyphs() == 0 {
            return Err(FontError);
        }
        let em = f32::from(font.units_per_em().max(1));
        let read = table.map(|t| Table(t.as_bytes(), em).read());
        let mut out = MathFont {
            scaler: ScalerFont::force_unhinted(font.clone(), None),
            font,
            em,
            constants: TYPICAL,
            is_math: false,
            min_overlap: 0.02,
            italics: HashMap::new(),
            accents: HashMap::new(),
            kerns: HashMap::new(),
            vertical: HashMap::new(),
            horizontal: HashMap::new(),
            metrics: Mutex::default(),
        };
        if let Some(Some(read)) = read {
            out.constants = read.constants;
            out.is_math = true;
            out.min_overlap = read.min_overlap;
            out.italics = read.italics;
            out.accents = read.accents;
            out.kerns = read.kerns;
            out.vertical = read.vertical;
            out.horizontal = read.horizontal;
        }
        Ok(out)
    }

    pub fn glyph(&self, c: char) -> Option<u32> {
        self.font.charmap().map_unicode(c).map(|g| g.to_u32())
    }

    pub fn metrics(&self, glyph: u32) -> Metrics {
        if let Some(m) = self.known().get(&glyph) {
            return *m;
        }
        let advance = self.font.glyph_metrics().h_advance(GlyphId::new(glyph));
        let path = self.outline(glyph, 1.0);
        let b = ed_render::path_bounds(&path).unwrap_or_default();
        let m = Metrics {
            advance: advance / self.em,
            ascent: -b.y,
            descent: b.y + b.h,
            left: b.x,
            right: b.x + b.w,
        };
        self.known().insert(glyph, m);
        m
    }

    fn known(&self) -> std::sync::MutexGuard<'_, HashMap<u32, Metrics>> {
        self.metrics.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The outline for an em of `size`, y down, from the baseline.
    pub fn outline(&self, glyph: u32, size: f32) -> Vec<PathCmd> {
        let mut pen = Pen(size / self.em, Vec::new());
        if let Some(outline) = self.scaler.outline(GlyphId::new(glyph))
            && outline.draw(DrawMemory::Scratch, &mut pen).is_err()
        {
            // A glyph that is damaged is not drawn.
            pen.1.clear();
        }
        pen.1
    }

    pub fn italic_correction(&self, glyph: u32) -> f32 {
        self.italics.get(&glyph).copied().unwrap_or(0.0)
    }

    /// Where the middle of an accent goes over a glyph.
    pub fn accent_at(&self, glyph: u32) -> f32 {
        let own = self.accents.get(&glyph).copied();
        own.unwrap_or_else(|| {
            let m = self.metrics(glyph);
            // Combining signs have no width of their own.
            if m.advance <= 0.0 {
                return (m.left + m.right) / 2.0;
            }
            (m.advance + self.italic_correction(glyph)) / 2.0
        })
    }

    /// How far a script moves towards the glyph at this height.
    pub fn kern(&self, glyph: u32, corner: Corner, height: f32) -> f32 {
        let Some((heights, kerns)) = self.kerns.get(&(glyph, corner)) else {
            return 0.0;
        };
        let i = heights.partition_point(|h| *h <= height);
        kerns.get(i).copied().unwrap_or(0.0)
    }

    pub fn taller(&self, glyph: u32) -> Option<&Construction> {
        self.vertical.get(&glyph)
    }

    pub fn wider(&self, glyph: u32) -> Option<&Construction> {
        self.horizontal.get(&glyph)
    }
}

/// Takes an outline at this scale.
struct Pen(f32, Vec<PathCmd>);

impl Pen {
    fn at(&self, x: f32, y: f32) -> Point {
        Point::new(x * self.0, -y * self.0)
    }
}

impl PathSink for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.1.push(PathCmd::MoveTo(self.at(x, y)));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.1.push(PathCmd::LineTo(self.at(x, y)));
    }
    fn quad_to(&mut self, ax: f32, ay: f32, x: f32, y: f32) {
        self.1.push(PathCmd::QuadTo(self.at(ax, ay), self.at(x, y)));
    }
    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        let (a, b) = (self.at(ax, ay), self.at(bx, by));
        self.1.push(PathCmd::CubicTo(a, b, self.at(x, y)));
    }
    fn close(&mut self) {
        self.1.push(PathCmd::Close);
    }
}

struct Read {
    constants: Constants,
    min_overlap: f32,
    italics: HashMap<u32, f32>,
    accents: HashMap<u32, f32>,
    kerns: HashMap<(u32, Corner), Kern>,
    vertical: HashMap<u32, Construction>,
    horizontal: HashMap<u32, Construction>,
}

/// Bytes of a table and the units of its em. Places outside read as zero.
#[derive(Clone, Copy)]
struct Table<'a>(&'a [u8], f32);

impl<'a> Table<'a> {
    fn u16(&self, at: usize) -> u16 {
        match self.0.get(at..at + 2) {
            Some(b) => u16::from_be_bytes([b[0], b[1]]),
            None => 0,
        }
    }

    fn signed(&self, at: usize) -> f32 {
        f32::from(self.u16(at) as i16) / self.1
    }

    fn length(&self, at: usize) -> f32 {
        f32::from(self.u16(at)) / self.1
    }

    /// The table that the offset at `at` leads to.
    fn follow(&self, at: usize) -> Option<Table<'a>> {
        let offset = usize::from(self.u16(at));
        let data = self.0.get(offset..).filter(|_| offset != 0)?;
        Some(Table(data, self.1))
    }

    fn read(self) -> Option<Read> {
        let c = self.follow(4)?;
        let part = |at: usize| f32::from(c.u16(at) as i16) / 100.0;
        let constants = Constants {
            script_scale: part(0).clamp(0.3, 1.0),
            script_script_scale: part(2).clamp(0.2, 1.0),
            delimited_min_height: c.length(4),
            display_operator_min_height: c.length(6),
            values: std::array::from_fn(|i| c.signed(8 + 4 * i)),
            degree_raise: part(8 + 4 * 51),
        };
        let info = self.follow(6);
        let by_glyph = |at: usize| -> HashMap<u32, f32> {
            let Some(t) = info.and_then(|i| i.follow(at)) else {
                return HashMap::new();
            };
            let glyphs = t.follow(0).map(|c| c.coverage()).unwrap_or_default();
            let count = usize::from(t.u16(2));
            let values = (0..count).map(|i| t.signed(4 + 4 * i));
            glyphs.into_iter().zip(values).collect()
        };
        let mut kerns = HashMap::new();
        if let Some(t) = info.and_then(|i| i.follow(6)) {
            let glyphs = t.follow(0).map(|c| c.coverage()).unwrap_or_default();
            for (i, glyph) in glyphs.into_iter().take(usize::from(t.u16(2))).enumerate() {
                use Corner::*;
                for (j, corner) in [TopRight, TopLeft, BottomRight, BottomLeft]
                    .into_iter()
                    .enumerate()
                {
                    if let Some(k) = t.follow(4 + 8 * i + 2 * j) {
                        kerns.insert((glyph, corner), k.kern());
                    }
                }
            }
        }
        let variants = self.follow(8);
        let forms = |coverage: usize, is_second: bool| -> HashMap<u32, Construction> {
            let Some(t) = variants else {
                return HashMap::new();
            };
            let glyphs = t.follow(coverage).map(|c| c.coverage()).unwrap_or_default();
            let tall = usize::from(t.u16(6));
            let (start, count) = if is_second {
                (tall, usize::from(t.u16(8)))
            } else {
                (0, tall)
            };
            glyphs
                .into_iter()
                .take(count)
                .enumerate()
                .filter_map(|(i, g)| Some((g, t.follow(10 + 2 * (start + i))?.construction())))
                .collect()
        };
        Some(Read {
            constants,
            min_overlap: variants.map_or(0.0, |t| t.length(0)),
            italics: by_glyph(0),
            accents: by_glyph(2),
            kerns,
            vertical: forms(2, false),
            horizontal: forms(4, true),
        })
    }

    /// The glyphs of a coverage table in the order of their places.
    fn coverage(&self) -> Vec<u32> {
        let count = usize::from(self.u16(2));
        if self.u16(0) == 1 {
            let known = count.min(self.0.len() / 2);
            return (0..known).map(|i| u32::from(self.u16(4 + 2 * i))).collect();
        }
        let mut out = Vec::new();
        for i in 0..count.min(self.0.len() / 6) {
            let (first, last) = (self.u16(4 + 6 * i), self.u16(6 + 6 * i));
            out.extend((first..=last).map(u32::from));
            if out.len() > 65_536 {
                break;
            }
        }
        out
    }

    fn kern(&self) -> Kern {
        let count = usize::from(self.u16(0)).min(self.0.len() / 4);
        let value = |i: usize| self.signed(2 + 4 * i);
        let heights = (0..count).map(value).collect();
        (heights, (count..=2 * count).map(value).collect())
    }

    fn construction(&self) -> Construction {
        let count = usize::from(self.u16(2)).min(self.0.len() / 4);
        let variants = (0..count)
            .map(|i| (u32::from(self.u16(4 + 4 * i)), self.length(6 + 4 * i)))
            .collect();
        let parts = self.follow(0).map(|a| {
            let count = usize::from(a.u16(4)).min(a.0.len() / 10);
            let part = |i: usize| {
                let at = 6 + 10 * i;
                AssemblyPart {
                    glyph: u32::from(a.u16(at)),
                    start: a.length(at + 2),
                    end: a.length(at + 4),
                    advance: a.length(at + 6),
                    extends: a.u16(at + 8) & 1 == 1,
                }
            };
            (0..count).map(part).collect()
        });
        Construction {
            variants,
            parts: parts.unwrap_or_default(),
        }
    }
}
