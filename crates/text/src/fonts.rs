//! Loaded fonts, parsed once and shared by every shaping call.

use std::fmt;

use ed_render::{FontId, PathCmd, Point};
use skrifa::{DrawMemory, Font, GlyphId, PathSink, ScalerFont};

/// Bundled stand-in for Calibri, loaded first by [`FontStore::bundled`].
pub const CARLITO: FontId = FontId(0);
/// Bundled Devanagari font, loaded second by [`FontStore::bundled`].
pub const NOTO_SANS_DEVANAGARI: FontId = FontId(1);

static CARLITO_DATA: &[u8] = include_bytes!("../../../assets/fonts/Carlito-Regular.ttf");
static NOTO_DEVANAGARI_DATA: &[u8] =
    include_bytes!("../../../assets/fonts/NotoSansDevanagari-Regular.ttf");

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
    pub fn bundled() -> Result<Self, FontError> {
        let mut store = Self::new();
        store.load_static(CARLITO_DATA)?;
        store.load_static(NOTO_DEVANAGARI_DATA)?;
        Ok(store)
    }

    /// Loads the first font in `data` (a TrueType or OpenType file, or the
    /// first face of a collection).
    pub fn load(&mut self, data: Vec<u8>) -> Result<FontId, FontError> {
        self.add(Font::new(data, 0))
    }

    /// As [`load`](Self::load), without copying data that lives forever.
    pub fn load_static(&mut self, data: &'static [u8]) -> Result<FontId, FontError> {
        self.add(Font::new(data, 0))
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

    fn add(&mut self, font: Option<Font>) -> Result<FontId, FontError> {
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
    cmds: Vec<PathCmd>,
}

impl Sink {
    fn point(&self, x: f32, y: f32) -> Point {
        Point {
            x: x * self.scale,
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
