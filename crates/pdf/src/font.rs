//! Fonts as PDF objects: which glyphs are used, for which text, and the
//! program with only those.

use std::collections::{BTreeMap, BTreeSet};

use ed_render::{FontId, PathCmd, Point};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::TableProvider;
use skrifa::raw::types::NameId;
use skrifa::{Font, FontRef, GlyphId, MetadataProvider};

use crate::Error;
use crate::file::PdfFile;
use crate::object::{Object, Stream};
use crate::sfnt::{Combined, FontProgram};

/// The longest text a ToUnicode `bfchar` entry may hold: 512 bytes of
/// UTF-16BE. Longer text goes into `/ActualText` instead.
const MAX_CMAP_UNITS: usize = 256;

/// A glyph and the code that shows it.
pub(crate) struct Code {
    pub gid: u16,
    pub code: u16,
}

pub(crate) struct FontEntry {
    program: FontProgram,
    font: Font,
    pub glyph_count: u32,
    units_per_em: u16,
    postscript_name: String,
    bbox: [i64; 4],
    ascent: i64,
    descent: i64,
    cap_height: i64,
    italic_angle: f64,
    flags: i64,
    pub resource: String,
    /// How far the glyphs lean right per unit of height.
    pub slant: f64,
    /// How much thicker the glyphs are drawn, in sizes.
    pub thicker: f64,
    used_glyphs: BTreeSet<u16>,
    /// The code of each glyph with the text it stands for. The first text of a
    /// glyph gets the number of the glyph as its code, others get codes after
    /// the last glyph, so that each text is right for every reader.
    codes: BTreeMap<(u16, String), u16>,
    /// The glyphs of the codes after the last glyph.
    extra: Vec<u16>,
    /// Glyphs made of others, which come after the last glyph.
    combined: Vec<Combined>,
    combined_numbers: BTreeMap<Combined, u16>,
    /// For text without a span: the character each glyph draws by the font's
    /// own cmap, the lowest one when several share a glyph.
    pub cmap_text: BTreeMap<u16, char>,
}

impl FontEntry {
    pub fn parse(id: FontId, data: &[u8], resource: String) -> Result<Self, Error> {
        let font = Font::new(data.to_vec(), 0)
            .ok_or_else(|| Error::InvalidFont("not a supported font file".to_string()))?;
        let program = FontProgram::parse(data)?;
        if font.tables().glyf().is_err() {
            return Err(Error::InvalidFont(
                "font has no TrueType outlines".to_string(),
            ));
        }
        let metrics = font.metrics();
        if metrics.raw_units_per_em == 0 || metrics.units_per_em == 0 || metrics.num_glyphs == 0 {
            return Err(Error::InvalidFont(
                "font is missing required tables".to_string(),
            ));
        }
        let upem = metrics.units_per_em;
        let glyph_count = metrics.num_glyphs;
        let scale = 1000.0 / f64::from(upem);
        let bounds = metrics.bounds;
        let bbox = [
            bounds.x_min.to_f64(),
            bounds.y_min.to_f64(),
            bounds.x_max.to_f64(),
            bounds.y_max.to_f64(),
        ]
        .map(|value| (value * scale).round() as i64);
        let h_line = metrics.h_line().map(|line| {
            (
                (line.ascender.to_f64() * scale).round() as i64,
                (line.descender.to_f64() * scale).round() as i64,
            )
        });
        let (ascent, descent) = h_line.unwrap_or((800, -200));
        let cap_height = metrics
            .cap_height
            .map(|value| (value.to_f64() * scale).round() as i64)
            .unwrap_or(ascent);
        let style = font.style_metrics();
        let italic_angle = style
            .italic_angle
            .map(|angle| angle.to_f64())
            .unwrap_or(0.0);
        // Symbolic: the glyphs are reached by glyph number, not through a
        // Latin encoding, and Devanagari is outside the standard Latin set.
        let mut flags = 4;
        if style.is_fixed_pitch == Some(true) {
            flags |= 1;
        }
        if italic_angle != 0.0 {
            flags |= 64;
        }
        let postscript_name = font
            .names()
            .get(NameId::POSTSCRIPT_NAME)
            .and_then(|name| name.english_or_first())
            .map(|localized| postscript_safe(localized.name().chars()))
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| format!("Font{}", id.0));
        let mut cmap_text = BTreeMap::new();
        for (codepoint, glyph) in font.charmap().unicodes() {
            let (Ok(gid), Some(ch)) = (u16::try_from(glyph.to_u32()), char::from_u32(codepoint))
            else {
                continue;
            };
            if ch.is_control() {
                continue;
            }
            cmap_text
                .entry(gid)
                .and_modify(|seen: &mut char| *seen = (*seen).min(ch))
                .or_insert(ch);
        }
        Ok(Self {
            program,
            font,
            glyph_count,
            units_per_em: upem,
            postscript_name,
            bbox,
            ascent,
            descent,
            cap_height,
            italic_angle,
            flags,
            resource,
            slant: 0.0,
            thicker: 0.0,
            used_glyphs: BTreeSet::new(),
            codes: BTreeMap::new(),
            extra: Vec::new(),
            combined: Vec::new(),
            combined_numbers: BTreeMap::new(),
            cmap_text,
        })
    }

    pub fn is_used(&self) -> bool {
        !self.used_glyphs.is_empty()
    }

    /// The code that shows a glyph and stands for `text`, which may be
    /// nothing. `false`: the code stands for some other text.
    pub fn code(&mut self, gid: u16, text: &str) -> (u16, bool) {
        self.used_glyphs.insert(gid);
        if text.encode_utf16().count() > MAX_CMAP_UNITS {
            return (self.code(gid, "").0, false);
        }
        let key = (gid, text.to_string());
        if let Some(&code) = self.codes.get(&key) {
            return (code, true);
        }
        let is_first = self.codes.range((gid, String::new())..).next();
        let is_first = is_first.is_none_or(|((other, _), _)| *other != gid);
        let code = if is_first {
            gid
        } else {
            let next = self.glyph_count as usize + self.extra.len();
            let Ok(next) = u16::try_from(next) else {
                return (gid, false);
            };
            self.extra.push(gid);
            next
        };
        self.codes.insert(key, code);
        (code, true)
    }

    /// How far a glyph moves the pen, in thousandths of the size.
    pub fn width(&self, gid: u16) -> i64 {
        let combined = usize::from(gid).checked_sub(self.glyph_count as usize);
        let units = match combined.and_then(|index| self.combined.get(index)) {
            Some(glyph) => f64::from(glyph.width),
            None => {
                let metrics = self.font.glyph_metrics();
                metrics.h_advance_exact(GlyphId::new(gid.into())).to_f64()
            }
        };
        (units * 1000.0 / f64::from(self.units_per_em))
            .round()
            .max(0.0) as i64
    }

    /// The code of several glyphs that together stand for `text`, such as a
    /// letter and its vowel sign, made into one glyph of the font. Drawn one
    /// by one they need jumps back and forth, which readers take for spaces.
    ///
    /// `parts` are the glyphs with their places and `width` is how far the
    /// pen moves, all in sizes. `None`: the font cannot take another glyph.
    pub fn combined(&mut self, parts: &[(u16, f64, f64)], width: f64, text: &str) -> Option<Code> {
        if !self.program.may_subset() || text.encode_utf16().count() > MAX_CMAP_UNITS {
            return None;
        }
        let em = f64::from(self.units_per_em);
        // Steps of 1/256 of the size, so that rounding makes no new glyphs.
        let units = |value: f64| (((value * 256.0).round() / 256.0) * em).round();
        let is_small = |value: f64| units(value).abs() <= f64::from(i16::MAX);
        let are_small = parts
            .iter()
            .all(|part| is_small(part.1) && is_small(part.2));
        if !(are_small && is_small(width)) {
            return None;
        }
        let glyph = Combined {
            parts: parts
                .iter()
                .map(|&(gid, x, y)| (gid, units(x) as i16, units(y) as i16))
                .collect(),
            width: units(width).max(0.0) as u16,
        };
        let number = self.combined.len();
        let gid = match self.combined_numbers.get(&glyph) {
            Some(&gid) => gid,
            None => {
                let gid = u16::try_from(self.glyph_count as usize + number).ok()?;
                // Its code is one of those after the last glyph.
                u16::try_from(self.glyph_count as usize + self.extra.len()).ok()?;
                self.used_glyphs.extend(parts.iter().map(|part| part.0));
                self.combined_numbers.insert(glyph.clone(), gid);
                self.combined.push(glyph);
                gid
            }
        };
        let key = (gid, text.to_string());
        if let Some(&code) = self.codes.get(&key) {
            return Some(Code { gid, code });
        }
        let code = u16::try_from(self.glyph_count as usize + self.extra.len()).ok()?;
        self.extra.push(gid);
        self.codes.insert(key, code);
        Some(Code { gid, code })
    }

    /// The outline of a glyph for a size of 1, y up.
    pub fn outline(&self, gid: u16) -> Vec<PathCmd> {
        let mut pen = Outline(Vec::new());
        let font = FontRef::from_index(self.program.bytes(), 0);
        let outlines = font.ok().map(|font| font.outline_glyphs());
        if let Some(glyph) = outlines.and_then(|all| all.get(GlyphId::new(gid.into()))) {
            let settings = DrawSettings::unhinted(Size::new(1.0), LocationRef::default());
            if glyph.draw(settings, &mut pen).is_err() {
                pen.0.clear();
            }
        }
        pen.0
    }
}

struct Outline(Vec<PathCmd>);

impl OutlinePen for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.push(PathCmd::MoveTo(Point::new(x, y)));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.push(PathCmd::LineTo(Point::new(x, y)));
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.0
            .push(PathCmd::QuadTo(Point::new(cx, cy), Point::new(x, y)));
    }
    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        self.0.push(PathCmd::CubicTo(
            Point::new(ax, ay),
            Point::new(bx, by),
            Point::new(x, y),
        ));
    }
    fn close(&mut self) {
        self.0.push(PathCmd::Close);
    }
}

/// Embeds the font program, a subset when the licence allows it, and builds
/// the Type0/CIDFontType2 objects. Gives the number of the font.
pub(crate) fn embed_font(file: &mut PdfFile, entry: &FontEntry, small: bool) -> u32 {
    let program = entry
        .program
        .build(&entry.used_glyphs, &entry.combined, small);
    // PDF 32000-1 9.6.4: a subset font's name starts with a six-letter tag.
    let base_font = if entry.program.may_subset() {
        format!(
            "{}+{}",
            subset_tag(&entry.postscript_name, &entry.used_glyphs),
            entry.postscript_name
        )
    } else {
        entry.postscript_name.clone()
    };
    let font_file = Object::Stream(Stream::with_dict(
        vec![("Length1".to_string(), Object::Int(program.len() as i64))],
        program,
    ));
    let font_file_ref = file.add_object(font_file);

    let descriptor = Object::Dict(vec![
        (
            "Type".to_string(),
            Object::Name("FontDescriptor".to_string()),
        ),
        ("FontName".to_string(), Object::Name(base_font.clone())),
        ("Flags".to_string(), Object::Int(entry.flags)),
        (
            "FontBBox".to_string(),
            Object::Array(entry.bbox.iter().map(|&v| Object::Int(v)).collect()),
        ),
        ("ItalicAngle".to_string(), Object::Real(entry.italic_angle)),
        ("Ascent".to_string(), Object::Int(entry.ascent)),
        ("Descent".to_string(), Object::Int(entry.descent)),
        ("CapHeight".to_string(), Object::Int(entry.cap_height)),
        ("StemV".to_string(), Object::Int(80)),
        ("FontFile2".to_string(), Object::Reference(font_file_ref)),
    ]);
    let descriptor_ref = file.add_object(descriptor);

    // The glyph of each code in use, in the order of the codes.
    let gids: BTreeMap<u16, u16> = entry
        .codes
        .iter()
        .map(|((gid, _), code)| (*code, *gid))
        .collect();
    let mut widths = Vec::new();
    let codes: Vec<(u16, u16)> = gids.into_iter().collect();
    for group in codes.chunk_by(|a, b| u32::from(a.0) + 1 == u32::from(b.0)) {
        widths.push(Object::Int(i64::from(group[0].0)));
        let group = group.iter().map(|(_, gid)| Object::Int(entry.width(*gid)));
        widths.push(Object::Array(group.collect()));
    }
    let map = if entry.extra.is_empty() {
        Object::Name("Identity".to_string())
    } else {
        let gids = (0..entry.glyph_count as u16).chain(entry.extra.iter().copied());
        let map = Stream::new(gids.flat_map(u16::to_be_bytes).collect());
        Object::Reference(file.add_object(Object::Stream(map)))
    };

    let cid_font = Object::Dict(vec![
        ("Type".to_string(), Object::Name("Font".to_string())),
        (
            "Subtype".to_string(),
            Object::Name("CIDFontType2".to_string()),
        ),
        ("BaseFont".to_string(), Object::Name(base_font.clone())),
        (
            "CIDSystemInfo".to_string(),
            Object::Dict(vec![
                ("Registry".to_string(), Object::String(b"Adobe".to_vec())),
                ("Ordering".to_string(), Object::String(b"Identity".to_vec())),
                ("Supplement".to_string(), Object::Int(0)),
            ]),
        ),
        (
            "FontDescriptor".to_string(),
            Object::Reference(descriptor_ref),
        ),
        ("DW".to_string(), Object::Int(1000)),
        ("W".to_string(), Object::Array(widths)),
        ("CIDToGIDMap".to_string(), map),
    ]);
    let cid_ref = file.add_object(cid_font);

    let to_unicode = Object::Stream(Stream::new(build_to_unicode(&entry.codes).into_bytes()));
    let to_unicode_ref = file.add_object(to_unicode);

    let type0 = Object::Dict(vec![
        ("Type".to_string(), Object::Name("Font".to_string())),
        ("Subtype".to_string(), Object::Name("Type0".to_string())),
        ("BaseFont".to_string(), Object::Name(base_font)),
        (
            "Encoding".to_string(),
            Object::Name("Identity-H".to_string()),
        ),
        (
            "DescendantFonts".to_string(),
            Object::Array(vec![Object::Reference(cid_ref)]),
        ),
        ("ToUnicode".to_string(), Object::Reference(to_unicode_ref)),
    ]);
    file.add_object(type0)
}

/// Six capital letters that differ between subsets of different glyphs.
fn subset_tag(name: &str, glyphs: &BTreeSet<u16>) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let bytes = name
        .bytes()
        .chain(glyphs.iter().flat_map(|gid| gid.to_be_bytes()));
    for byte in bytes {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    (0..6)
        .map(|_| {
            let letter = b'A' + (hash % 26) as u8;
            hash /= 26;
            char::from(letter)
        })
        .collect()
}

/// A PostScript font name may hold only printable ASCII without PDF
/// delimiters, and a PDF name cannot hold a NUL byte at all.
fn postscript_safe(chars: impl Iterator<Item = char>) -> String {
    chars
        .filter(|c| c.is_ascii_graphic() && !"()<>[]{}/%".contains(*c))
        .take(63)
        .collect()
}

fn build_to_unicode(codes: &BTreeMap<(u16, String), u16>) -> String {
    let mut out = String::new();
    out.push_str("/CIDInit /ProcSet findresource begin\n");
    out.push_str("12 dict begin\nbegincmap\n");
    out.push_str("/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n");
    out.push_str("/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n");
    out.push_str("1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n");
    let entries: BTreeMap<u16, &str> = codes
        .iter()
        .filter(|((_, text), _)| !text.is_empty())
        .map(|((_, text), code)| (*code, text.as_str()))
        .collect();
    let entries: Vec<(u16, &str)> = entries.into_iter().collect();
    for chunk in entries.chunks(100) {
        out.push_str(&format!("{} beginbfchar\n", chunk.len()));
        for (gid, text) in chunk {
            let mut dst = String::new();
            for unit in text.encode_utf16() {
                dst.push_str(&format!("{unit:04X}"));
            }
            out.push_str(&format!("<{gid:04X}> <{dst}>\n"));
        }
        out.push_str("endbfchar\n");
    }
    out.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn postscript_names_lose_characters_a_name_cannot_hold() {
        assert_eq!(
            postscript_safe("Noto Sans\0(Dev)/a%b".chars()),
            "NotoSansDevab"
        );
        assert_eq!(postscript_safe("नमस्ते".chars()), "");
        assert_eq!(postscript_safe("A".repeat(100).chars()).len(), 63);
    }

    #[test]
    fn subset_tags_are_six_capitals_and_follow_the_glyphs() {
        let one: BTreeSet<u16> = [1, 2, 3].into();
        let other: BTreeSet<u16> = [1, 2, 4].into();
        let tag = subset_tag("Font", &one);
        assert_eq!(tag.len(), 6);
        assert!(tag.chars().all(|c| c.is_ascii_uppercase()));
        assert_eq!(tag, subset_tag("Font", &one));
        assert_ne!(tag, subset_tag("Font", &other));
    }
}
