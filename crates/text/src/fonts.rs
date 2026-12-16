//! Loaded fonts, parsed once and shared by every shaping call.

use std::fmt;

use ed_render::{FontId, PathCmd, Point};
use skrifa::{DrawMemory, Font, GlyphId, PathSink, ScalerFont};

/// Bundled stand-in for Calibri, loaded first by [`FontStore::bundled`].
pub const CARLITO: FontId = FontId(0);
/// Bundled Devanagari font, loaded second by [`FontStore::bundled`].
pub const NOTO_SANS_DEVANAGARI: FontId = FontId(1);

/// Slant of the italic made for fonts without one: tan 12°.
pub const SYNTHETIC_SLANT: f32 = 0.2126;

static CARLITO_DATA: &[u8] = include_bytes!("../../../assets/fonts/Carlito-Regular.ttf");
static CARLITO_BOLD_DATA: &[u8] = include_bytes!("../../../assets/fonts/Carlito-Bold.ttf");
static CARLITO_ITALIC_DATA: &[u8] = include_bytes!("../../../assets/fonts/Carlito-Italic.ttf");
static CARLITO_BOLD_ITALIC_DATA: &[u8] =
    include_bytes!("../../../assets/fonts/Carlito-BoldItalic.ttf");
static NOTO_DEVANAGARI_DATA: &[u8] =
    include_bytes!("../../../assets/fonts/NotoSansDevanagari-Regular.ttf");
static NOTO_DEVANAGARI_BOLD_DATA: &[u8] =
    include_bytes!("../../../assets/fonts/NotoSansDevanagari-Bold.ttf");

/// One face [`FontStore::bundled`] loads; its index in [`BUNDLED`] is its
/// [`FontId`].
#[derive(Clone, Copy, Debug)]
pub struct BundledFace {
    pub data: &'static [u8],
    pub family: &'static str,
    pub bold: bool,
    pub italic: bool,
    /// An upright font slanted by [`SYNTHETIC_SLANT`], because the family
    /// has no italic. Only its outlines are slanted.
    pub slanted: bool,
}

const fn face(
    data: &'static [u8],
    family: &'static str,
    bold: bool,
    italic: bool,
    slanted: bool,
) -> BundledFace {
    BundledFace {
        data,
        family,
        bold,
        italic,
        slanted,
    }
}

/// Every bundled face, in [`FontId`] order. The first two keep the ids
/// [`CARLITO`] and [`NOTO_SANS_DEVANAGARI`].
pub const BUNDLED: [BundledFace; 8] = [
    face(CARLITO_DATA, "Carlito", false, false, false),
    face(
        NOTO_DEVANAGARI_DATA,
        "Noto Sans Devanagari",
        false,
        false,
        false,
    ),
    face(CARLITO_BOLD_DATA, "Carlito", true, false, false),
    face(CARLITO_ITALIC_DATA, "Carlito", false, true, false),
    face(CARLITO_BOLD_ITALIC_DATA, "Carlito", true, true, false),
    face(
        NOTO_DEVANAGARI_BOLD_DATA,
        "Noto Sans Devanagari",
        true,
        false,
        false,
    ),
    face(
        NOTO_DEVANAGARI_DATA,
        "Noto Sans Devanagari",
        false,
        true,
        true,
    ),
    face(
        NOTO_DEVANAGARI_BOLD_DATA,
        "Noto Sans Devanagari",
        true,
        true,
        true,
    ),
];

/// A typeface family of a [`FontStore`], by load order of its first face.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct FamilyId(pub u32);

impl FamilyId {
    /// Carlito in [`FontStore::bundled`]: what unknown fonts fall back to.
    pub const DEFAULT: FamilyId = FamilyId(0);
}

/// Which family a document's font name is drawn with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FontMatch {
    pub family: FamilyId,
    /// The document asked for a font the store does not have.
    pub substituted: bool,
    /// The stand-in has the same character widths as the font asked for,
    /// as Carlito has for Calibri, so lines break in the same places.
    pub metric_compatible: bool,
}

/// Fonts documents name that bundled families stand in for, with whether
/// the stand-in has the same metrics. Compared without case.
const STAND_INS: &[(&str, &str, bool)] = &[
    ("Calibri", "Carlito", true),
    ("Calibri Light", "Carlito", false),
    ("Mangal", "Noto Sans Devanagari", false),
    ("Nirmala UI", "Noto Sans Devanagari", false),
    ("Kokila", "Noto Sans Devanagari", false),
    ("Aparajita", "Noto Sans Devanagari", false),
    ("Utsaah", "Noto Sans Devanagari", false),
    ("Kalimati", "Noto Sans Devanagari", false),
    ("Noto Sans Devanagari UI", "Noto Sans Devanagari", true),
    ("Noto Serif Devanagari", "Noto Sans Devanagari", false),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FontError {
    /// The data is not a font in a supported format.
    NotAFont,
    /// The font has no glyphs.
    NoGlyphs,
    TooManyFonts,
}

impl fmt::Display for FontError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            FontError::NotAFont => "the data is not a font in a supported format",
            FontError::NoGlyphs => "the font has no glyphs",
            FontError::TooManyFonts => "too many fonts loaded",
        })
    }
}

impl std::error::Error for FontError {}

pub(crate) struct LoadedFont {
    pub(crate) font: Font,
    pub(crate) family: String,
    pub(crate) bold: bool,
    pub(crate) italic: bool,
    /// Outlines lean right by this much per unit of height.
    slant: f32,
    scaler: ScalerFont,
    pub(crate) units_per_em: f32,
    /// Line extents in font units, both positive.
    pub(crate) ascent: f32,
    pub(crate) descent: f32,
}

impl LoadedFont {
    pub(crate) fn covers(&self, ch: char) -> bool {
        self.font.charmap().map_unicode(ch).is_some()
    }

    fn outline(&self, glyph: u32, size: f32) -> Vec<PathCmd> {
        let Some(outline) = self.scaler.outline(GlyphId::new(glyph)) else {
            return Vec::new();
        };
        let mut sink = Sink {
            scale: size / self.units_per_em,
            slant: self.slant,
            cmds: Vec::new(),
        };
        match outline.draw(DrawMemory::Scratch, &mut sink) {
            Ok(_) => sink.cmds,
            Err(_) => Vec::new(),
        }
    }
}

/// Fonts in load order: the first loaded is `FontId(0)`.
#[derive(Default)]
pub struct FontStore {
    fonts: Vec<LoadedFont>,
}

impl FontStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Carlito as [`CARLITO`], then Noto Sans Devanagari as
    /// [`NOTO_SANS_DEVANAGARI`].
    /// The other faces follow in [`BUNDLED`] order: Carlito bold, italic
    /// and bold italic, Noto Sans Devanagari bold, and the two slanted
    /// Devanagari faces that stand in for italics.
    pub fn bundled() -> Result<Self, FontError> {
        let mut store = Self::new();
        for f in &BUNDLED {
            let id = store.add(Font::new(f.data, 0), f.family, f.bold, f.italic)?;
            if f.slanted {
                store.fonts[id.0 as usize].slant = SYNTHETIC_SLANT;
            }
        }
        Ok(store)
    }

    /// Loads the first font in `data` (a TrueType or OpenType file, or the
    /// first face of a collection) as a regular face of a family named
    /// after its load order.
    pub fn load(&mut self, data: Vec<u8>) -> Result<FontId, FontError> {
        let family = format!("font {}", self.fonts.len());
        self.add(Font::new(data, 0), &family, false, false)
    }

    /// As [`load`](Self::load), without copying data that lives forever.
    pub fn load_static(&mut self, data: &'static [u8]) -> Result<FontId, FontError> {
        let family = format!("font {}", self.fonts.len());
        self.add(Font::new(data, 0), &family, false, false)
    }

    /// Loads a face of a named family. A family is its faces with the same
    /// name, compared without case.
    pub fn load_face(
        &mut self,
        data: Vec<u8>,
        family: &str,
        bold: bool,
        italic: bool,
    ) -> Result<FontId, FontError> {
        self.add(Font::new(data, 0), family, bold, italic)
    }

    /// The families in order of their first face.
    pub fn families(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        for f in &self.fonts {
            if !out.iter().any(|n| n.eq_ignore_ascii_case(&f.family)) {
                out.push(&f.family);
            }
        }
        out
    }

    pub fn family_name(&self, family: FamilyId) -> Option<&str> {
        self.families().get(family.0 as usize).copied()
    }

    fn family_of(&self, font: &LoadedFont) -> FamilyId {
        let i = self
            .families()
            .iter()
            .position(|n| n.eq_ignore_ascii_case(&font.family))
            .unwrap_or(0);
        FamilyId(i as u32)
    }

    /// The family a document's font name is drawn with: the family of that
    /// name, else its stand-in, else [`FamilyId::DEFAULT`].
    pub fn match_font(&self, name: &str) -> FontMatch {
        let name = name.trim();
        let families = self.families();
        let find = |n: &str| families.iter().position(|f| f.eq_ignore_ascii_case(n));
        if let Some(i) = find(name) {
            return FontMatch {
                family: FamilyId(i as u32),
                substituted: false,
                metric_compatible: true,
            };
        }
        let stand_in = STAND_INS
            .iter()
            .find(|(asked, _, _)| asked.eq_ignore_ascii_case(name))
            .and_then(|&(_, with, same)| Some((find(with)?, same)));
        let (family, same) = stand_in.unwrap_or((0, false));
        FontMatch {
            family: FamilyId(family as u32),
            substituted: true,
            metric_compatible: same,
        }
    }

    /// The face of `family` nearest to bold and italic as asked: the exact
    /// face, else one that keeps the weight, else the regular face. `None`
    /// for an unknown family.
    pub fn face(&self, family: FamilyId, bold: bool, italic: bool) -> Option<FontId> {
        let name = self.family_name(family)?;
        let in_family: Vec<(usize, &LoadedFont)> = self
            .fonts
            .iter()
            .enumerate()
            .filter(|(_, f)| f.family.eq_ignore_ascii_case(name))
            .collect();
        let score = |f: &LoadedFont| u8::from(f.bold == bold) * 2 + u8::from(f.italic == italic);
        in_family
            .iter()
            .max_by_key(|(i, f)| (score(f), std::cmp::Reverse(*i)))
            .map(|(i, _)| FontId(*i as u32))
    }

    /// Font indices to try for a grapheme in this face, best first: the face
    /// itself, the same weight and slant in the other families, then every
    /// other font in load order.
    pub(crate) fn preference(&self, family: FamilyId, bold: bool, italic: bool) -> Vec<usize> {
        let families = self.families().len() as u32;
        let mut order: Vec<usize> = Vec::with_capacity(self.fonts.len());
        let first = self
            .face(family, bold, italic)
            .or_else(|| self.face(FamilyId::DEFAULT, bold, italic));
        order.extend(first.map(|f| f.0 as usize));
        for other in (0..families).filter(|&f| f != family.0) {
            if let Some(f) = self.face(FamilyId(other), bold, italic) {
                order.push(f.0 as usize);
            }
        }
        for i in 0..self.fonts.len() {
            if !order.contains(&i) {
                order.push(i);
            }
        }
        order
    }

    /// Family, bold and italic of a loaded font.
    pub fn face_info(&self, font: FontId) -> Option<(FamilyId, bool, bool)> {
        let f = self.get(font)?;
        Some((self.family_of(f), f.bold, f.italic))
    }

    /// Units per em of the first font in `data`, if it is a font.
    pub fn units_per_em_of(data: &[u8]) -> Option<u32> {
        let font = Font::new(data.to_vec(), 0)?;
        Some(u32::from(font.metrics().units_per_em))
    }

    pub fn len(&self) -> usize {
        self.fonts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.fonts.is_empty()
    }

    /// Outline of `glyph` scaled to `size`, unhinted, y down, origin on the
    /// baseline. Empty for an unknown font or glyph, or a glyph with no
    /// outline (a space).
    pub fn outline(&self, font: FontId, glyph: u32, size: f32) -> Vec<PathCmd> {
        self.get(font)
            .map(|f| f.outline(glyph, size))
            .unwrap_or_default()
    }

    pub(crate) fn get(&self, font: FontId) -> Option<&LoadedFont> {
        self.fonts.get(usize::try_from(font.0).ok()?)
    }

    pub(crate) fn all(&self) -> &[LoadedFont] {
        &self.fonts
    }

    fn add(
        &mut self,
        font: Option<Font>,
        family: &str,
        bold: bool,
        italic: bool,
    ) -> Result<FontId, FontError> {
        let font = font.ok_or(FontError::NotAFont)?;
        if font.num_glyphs() == 0 {
            return Err(FontError::NoGlyphs);
        }
        let id = FontId(u32::try_from(self.fonts.len()).map_err(|_| FontError::TooManyFonts)?);
        let metrics = font.metrics();
        // Word on Windows spaces lines by the OS/2 win metrics, so they come
        // first.
        let (ascent, descent) = if let Some(win) = metrics.win_line {
            (win.ascender.to_f32(), win.descender.to_f32())
        } else if let Some(hhea) = metrics.hhea_line {
            (hhea.ascender.to_f32(), hhea.descender.to_f32())
        } else if let Some(typo) = metrics.typo_line {
            (typo.ascender.to_f32(), typo.descender.to_f32())
        } else {
            (0.0, 0.0)
        };
        let units_per_em = f32::from(metrics.units_per_em);
        let scaler = ScalerFont::force_unhinted(font.clone(), None);
        self.fonts.push(LoadedFont {
            font,
            family: family.to_string(),
            bold,
            italic,
            slant: 0.0,
            scaler,
            units_per_em,
            ascent: finite_or_zero(ascent).abs(),
            descent: finite_or_zero(descent).abs(),
        });
        Ok(id)
    }
}

fn finite_or_zero(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

struct Sink {
    scale: f32,
    slant: f32,
    cmds: Vec<PathCmd>,
}

impl Sink {
    fn point(&self, x: f32, y: f32) -> Point {
        Point {
            x: (x + y * self.slant) * self.scale,
            y: -y * self.scale,
        }
    }
}

impl PathSink for Sink {
    fn move_to(&mut self, x: f32, y: f32) {
        let p = self.point(x, y);
        self.cmds.push(PathCmd::MoveTo(p));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let p = self.point(x, y);
        self.cmds.push(PathCmd::LineTo(p));
    }
    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        let (c, p) = (self.point(cx0, cy0), self.point(x, y));
        self.cmds.push(PathCmd::QuadTo(c, p));
    }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        let (c0, c1, p) = (self.point(cx0, cy0), self.point(cx1, cy1), self.point(x, y));
        self.cmds.push(PathCmd::CubicTo(c0, c1, p));
    }
    fn close(&mut self) {
        self.cmds.push(PathCmd::Close);
    }
}
