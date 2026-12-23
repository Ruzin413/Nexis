//! Outlines of the glyphs of a font, embedded in the file or in its place.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::TableProvider;
use skrifa::raw::ps::cff::CffFontRef;
use skrifa::raw::ps::type1::Type1Font;
use skrifa::raw::tables::cmap::{CmapSubtable, PlatformId};
use skrifa::{FontRef, GlyphId, MetadataProvider, Tag};

use crate::document::{Document, Rect};
use crate::encoding::{Encoding, glyph_text};
use crate::font::{Font, Shown, SimpleEncoding};
use crate::matrix::Matrix;
use crate::object::{Dict, Object};
use crate::path::{Seg, bounds};
use crate::spelling::Spelling;

const MAX_FONT: usize = 64 << 20;
/// Characters drawn for one code of a font that is not embedded.
const MAX_CLUSTER: usize = 8;

/// The font that should stand in for one that is not in the file.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FontRequest {
    /// Family name as installed, such as `Times New Roman`. The 14 standard
    /// PDF fonts get the names of their Windows counterparts.
    pub family: String,
    pub bold: bool,
    pub italic: bool,
    /// For a choice when the family is not there.
    pub serif: bool,
    pub monospace: bool,
    /// The name in the file, such as `ABCDEF+Calibri-Light`.
    pub base_font: String,
}

/// A TrueType or OpenType font file.
#[derive(Clone, Debug)]
pub struct FontFile {
    pub data: Arc<[u8]>,
    /// The font in a collection, else 0.
    pub index: u32,
}

/// Finds the font file to use in place of a font that is not embedded.
pub type FontSource = Box<dyn Fn(&FontRequest) -> Option<FontFile> + Send>;

/// An outline for a font size of 1, with Y upwards and the origin on the
/// baseline.
pub struct Outline {
    pub path: Vec<Seg>,
    pub bounds: Rect,
}

/// A font whose glyphs are small content streams.
pub struct Type3 {
    pub matrix: Matrix,
    /// The stream of each code.
    pub procedures: HashMap<u32, Object>,
    pub resources: Option<Dict>,
}

pub struct DrawFont {
    pub codes: Font,
    /// What the font is called and how it looks.
    pub look: Arc<FontRequest>,
    /// The stand-in to ask for, when the font is not embedded.
    pub request: Option<FontRequest>,
    pub type3: Option<Type3>,
    program: Program,
    glyphs: Mutex<HashMap<u32, Option<Arc<Outline>>>>,
    spelling: OnceLock<Option<Spelling>>,
}

enum Program {
    Sfnt(FontFile, GlyphMap),
    Cff {
        data: Vec<u8>,
        units: Option<i32>,
        map: GlyphMap,
    },
    Type1(Box<Type1Font>, GlyphMap),
    /// Chosen by the caller; characters lead to its glyphs.
    Substitute(FontFile),
    None,
}

/// From character numbers (codes, for simple fonts) to glyphs.
enum GlyphMap {
    Same,
    /// Two bytes for each character number.
    Table(Vec<u8>),
    List(HashMap<u32, u32>),
}

impl GlyphMap {
    fn get(&self, cid: u32) -> Option<GlyphId> {
        let glyph = match self {
            Self::Same => cid,
            Self::Table(table) => {
                let at = (cid as usize).checked_mul(2)?;
                let bytes = table.get(at..at + 2)?;
                u32::from(u16::from_be_bytes([bytes[0], bytes[1]]))
            }
            Self::List(list) => *list.get(&cid)?,
        };
        Some(GlyphId::new(glyph))
    }
}

/// Collects an outline, scaled to a font size of 1.
struct Pen {
    path: Vec<Seg>,
    scale: f64,
    x: f64,
}

impl Pen {
    fn at(&self, x: f32, y: f32) -> [f64; 2] {
        [
            f64::from(x) * self.scale + self.x,
            f64::from(y) * self.scale,
        ]
    }

    fn push(&mut self, seg: Seg) {
        // Fonts leave out moves back to the start only when damaged.
        if matches!(self.path.last(), None | Some(Seg::Close)) && !matches!(seg, Seg::Move(_)) {
            return;
        }
        self.path.push(seg);
    }
}

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.push(Seg::Move(self.at(x, y)));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.push(Seg::Line(self.at(x, y)));
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.push(Seg::Quad(self.at(cx, cy), self.at(x, y)));
    }

    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        self.push(Seg::Cubic(self.at(ax, ay), self.at(bx, by), self.at(x, y)));
    }

    fn close(&mut self) {
        self.push(Seg::Close);
    }
}

impl DrawFont {
    /// Reads a font. `budget` is the number of bytes that may still be
    /// decoded; `source` finds stand-ins.
    pub fn load(
        document: &Document,
        dict: &Dict,
        budget: &mut usize,
        source: Option<&FontSource>,
    ) -> Self {
        let get = |dict: &Dict, key: &str| document.lookup(dict, key).unwrap_or(Object::Null);
        let codes = Font::load(document, dict, budget);
        let subtype = get(dict, "Subtype");
        let look = request(&codes.name, None, 0, 400.0);
        let mut font = Self {
            codes,
            look: Arc::new(look),
            request: None,
            type3: None,
            program: Program::None,
            glyphs: Mutex::default(),
            spelling: OnceLock::new(),
        };
        if subtype.is_name("Type3") {
            font.type3 = Some(type3(document, dict));
            return font;
        }
        let composite = subtype.is_name("Type0");
        let descendant = match get(dict, "DescendantFonts") {
            Object::Array(fonts) => fonts.first().map(|font| document.resolve(font)),
            _ => None,
        };
        let descendant = match descendant {
            Some(Ok(Object::Dict(dict))) => dict,
            _ => Dict::default(),
        };
        let owner = if composite { &descendant } else { dict };
        let descriptor = match get(owner, "FontDescriptor") {
            Object::Dict(dict) => dict,
            _ => Dict::default(),
        };
        let flags = get(&descriptor, "Flags").as_int().unwrap_or(0);
        let family = get(&descriptor, "FontFamily");
        let weight = get(&descriptor, "FontWeight").as_number().unwrap_or(400.0);
        let request = request(&font.codes.name, family.as_string(), flags, weight);
        font.look = Arc::new(request.clone());

        let mut decode = |object: Object| -> Option<Vec<u8>> {
            let limit = (*budget).min(MAX_FONT);
            let data = document.decode_data(object.as_stream()?, limit, 0).ok()?;
            *budget -= data.len();
            Some(data)
        };
        let keys = ["FontFile2", "FontFile3", "FontFile"];
        let data = keys.iter().find_map(|key| decode(get(&descriptor, key)));
        let kind = if composite {
            let table = decode(get(&descendant, "CIDToGIDMap"));
            Codes::Composite(table)
        } else {
            let encoding = SimpleEncoding::load(document, dict);
            Codes::Simple {
                symbolic: flags & 4 != 0 && flags & 32 == 0,
                texts: encoding.texts(&font.codes.name, true),
                encoding,
            }
        };
        if let Some(program) = data.and_then(|data| program(data, kind)) {
            font.program = program;
            return font;
        }
        if let Some(file) = source.and_then(|source| source(&request)) {
            font.program = Program::Substitute(file);
        }
        font.request = Some(request);
        font
    }

    /// The Devanagari letters of a glyph, in the order in which they are
    /// drawn, if `source` has the whole font.
    pub fn spelled(&self, shown: &Shown, source: Option<&FontSource>) -> Option<&str> {
        let Program::Sfnt(file, map) = &self.program else {
            return None;
        };
        let load = || {
            let whole = source?(&self.look)?;
            let whole = FontRef::from_index(&whole.data, whole.index).ok()?;
            Spelling::load(&FontRef::from_index(&file.data, file.index).ok()?, &whole)
        };
        let spelling = self.spelling.get_or_init(load).as_ref()?;
        spelling.get(map.get(shown.cid)?.to_u32())
    }

    /// Whether [`DrawFont::spelled`] gave letters.
    pub fn is_spelled(&self) -> bool {
        matches!(self.spelling.get(), Some(Some(_)))
    }

    /// The outline of a glyph, or `None` when it has none.
    pub fn outline(&self, shown: &Shown) -> Option<Arc<Outline>> {
        let mut glyphs = self.glyphs.lock().unwrap_or_else(PoisonError::into_inner);
        let load = || {
            let path = self.draw(shown).filter(|path| !path.is_empty())?;
            let bounds = bounds(&path);
            Some(Arc::new(Outline { path, bounds }))
        };
        glyphs.entry(shown.code).or_insert_with(load).clone()
    }

    /// The outline of a code that was drawn before.
    pub fn known_outline(&self, code: u32) -> Option<Arc<Outline>> {
        let glyphs = self.glyphs.lock().unwrap_or_else(PoisonError::into_inner);
        glyphs.get(&code)?.clone()
    }

    fn draw(&self, shown: &Shown) -> Option<Vec<Seg>> {
        let mut pen = Pen {
            path: Vec::new(),
            scale: 1.0,
            x: 0.0,
        };
        // Outlines at a size of 1000 are exact enough and need no knowledge
        // of the font's own units.
        const SIZE: f32 = 1000.0;
        match &self.program {
            Program::None => return None,
            Program::Sfnt(file, map) => {
                let font = FontRef::from_index(&file.data, file.index).ok()?;
                draw_sfnt(&font, map.get(shown.cid)?, &mut pen)?;
            }
            Program::Cff { data, units, map } => {
                let font = CffFontRef::new(data, 0, *units).ok()?;
                let glyph = map.get(shown.cid)?;
                let part = font.subfont(font.subfont_index(glyph)?, &[]).ok()?;
                pen.scale = 1.0 / f64::from(SIZE);
                font.draw(&part, glyph, &[], Some(SIZE), &mut pen).ok()?;
            }
            Program::Type1(font, map) => {
                pen.scale = 1.0 / f64::from(SIZE);
                font.draw(map.get(shown.cid)?, Some(SIZE), &mut pen).ok()?;
            }
            Program::Substitute(file) => {
                let font = FontRef::from_index(&file.data, file.index).ok()?;
                let characters = font.charmap();
                let units = f64::from(font.head().ok()?.units_per_em().max(1));
                let metrics = font.glyph_metrics(Size::unscaled(), LocationRef::default());
                for c in self.codes.text(shown.code).chars().take(MAX_CLUSTER) {
                    let Some(glyph) = characters.map(c) else {
                        continue;
                    };
                    draw_sfnt(&font, glyph, &mut pen);
                    pen.x += f64::from(metrics.advance_width(glyph).unwrap_or(0.0)) / units;
                }
                // A wider stand-in would run into the next glyph.
                if pen.x > shown.advance * 1.001 && shown.advance > 0.0 {
                    let squeeze = [shown.advance / pen.x, 0.0, 0.0, 1.0, 0.0, 0.0];
                    pen.path.iter_mut().for_each(|seg| *seg = seg.map(squeeze));
                }
            }
        }
        pen.path.iter().all(Seg::is_finite).then_some(pen.path)
    }
}

fn draw_sfnt(font: &FontRef, glyph: GlyphId, pen: &mut Pen) -> Option<()> {
    let units = font.head().ok()?.units_per_em().max(1);
    pen.scale = 1.0 / f64::from(units);
    let outline = font.outline_glyphs().get(glyph)?;
    let settings = DrawSettings::unhinted(Size::unscaled(), LocationRef::default());
    outline.draw(settings, pen).ok()?;
    Some(())
}

/// What leads from codes to glyphs, apart from the font program.
enum Codes {
    Composite(Option<Vec<u8>>),
    Simple {
        symbolic: bool,
        encoding: SimpleEncoding,
        /// The characters of all codes.
        texts: Vec<Option<String>>,
    },
}

/// Reads a font program by what it is, not by what the file says it is.
fn program(data: Vec<u8>, codes: Codes) -> Option<Program> {
    let head = *data.first_chunk::<4>()?;
    if matches!(&head, b"\0\x01\0\0" | b"true" | b"OTTO" | b"ttcf") {
        let font = FontRef::from_index(&data, 0).ok()?;
        if let Some(table) = font.table_data(Tag::new(b"CFF ")) {
            let units = font.head().ok().map(|head| head.units_per_em().into());
            return cff(table.as_bytes().to_vec(), units, codes);
        }
        let map = match codes {
            Codes::Composite(table) => table.map_or(GlyphMap::Same, GlyphMap::Table),
            Codes::Simple {
                symbolic,
                encoding,
                texts,
            } => GlyphMap::List(true_type_glyphs(&font, symbolic, &encoding, &texts)),
        };
        font.outline_glyphs().format()?;
        let file = FontFile {
            data: data.into(),
            index: 0,
        };
        return Some(Program::Sfnt(file, map));
    }
    if head.starts_with(b"%!") || head[0] == 0x80 {
        let font = Type1Font::new(&data).ok()?;
        let map = match &codes {
            Codes::Composite(_) => GlyphMap::Same,
            Codes::Simple { encoding, .. } => {
                let names = font.glyph_names();
                let names = names.map(|(glyph, name)| (glyph.to_u32(), name.as_bytes()));
                let own = font.encoding();
                let own = |code| Some(own.as_ref()?.map(code)?.to_u32());
                GlyphMap::List(named_glyphs(names, encoding, own))
            }
        };
        return Some(Program::Type1(Box::new(font), map));
    }
    cff(data, None, codes)
}

fn cff(data: Vec<u8>, units: Option<i32>, codes: Codes) -> Option<Program> {
    let font = CffFontRef::new(&data, 0, units).ok()?;
    let charset = font.charset();
    // In a CID font the charset holds character numbers, else glyph names.
    let entries = || charset.iter().flat_map(|charset| charset.iter());
    let map = if font.is_cid() {
        let glyphs = entries().map(|(glyph, sid)| (u32::from(sid.to_u16()), glyph.to_u32()));
        GlyphMap::List(glyphs.collect())
    } else if let Codes::Simple { encoding, .. } = &codes {
        let names = entries().filter_map(|(glyph, sid)| Some((glyph.to_u32(), font.string(sid)?)));
        let own = font.encoding();
        let own = |code| Some(own.as_ref()?.map(code)?.to_u32());
        GlyphMap::List(named_glyphs(names, encoding, own))
    } else {
        GlyphMap::Same
    };
    Some(Program::Cff { data, units, map })
}

/// The glyph of each code in a font that names its glyphs. `own` is the
/// encoding inside the font.
fn named_glyphs<'a>(
    names: impl Iterator<Item = (u32, &'a [u8])>,
    encoding: &SimpleEncoding,
    own: impl Fn(u8) -> Option<u32>,
) -> HashMap<u32, u32> {
    let mut by_name: HashMap<&[u8], u32> = HashMap::new();
    let mut by_text: HashMap<String, u32> = HashMap::new();
    for (glyph, name) in names {
        by_name.entry(name).or_insert(glyph);
        // Variants such as `a.sc` stand for the same text.
        if let Some(text) = glyph_text(name).filter(|_| !name.contains(&b'.')) {
            by_text.entry(text).or_insert(glyph);
        }
    }
    let mut glyphs = HashMap::new();
    let base = encoding.base.map(Encoding::table);
    let standard = Encoding::Standard.table();
    for code in 0..=255u8 {
        let find = |table: &[Option<char>]| {
            let c = table[usize::from(code)]?;
            by_text.get(c.encode_utf8(&mut [0; 4]) as &str).copied()
        };
        let glyph = match &base {
            Some(table) => find(table).or_else(|| own(code)),
            None => own(code)
                .filter(|glyph| *glyph != 0)
                .or_else(|| find(&standard)),
        };
        glyphs.extend(glyph.map(|glyph| (u32::from(code), glyph)));
    }
    for (code, name) in &encoding.names {
        let same_text = || by_text.get(&glyph_text(name)?).copied();
        match by_name.get(name.as_slice()).copied().or_else(same_text) {
            Some(glyph) => glyphs.insert(u32::from(*code), glyph),
            None => glyphs.remove(&u32::from(*code)),
        };
    }
    glyphs
}

/// The glyph of each code of a simple TrueType font (PDF 32000-1, 9.6.6.4).
fn true_type_glyphs(
    font: &FontRef,
    symbolic: bool,
    encoding: &SimpleEncoding,
    texts: &[Option<String>],
) -> HashMap<u32, u32> {
    let (mut unicode, mut symbol, mut mac) = (None, None, None);
    if let Ok(cmap) = font.cmap() {
        for (index, record) in cmap.encoding_records().iter().enumerate() {
            let Ok(table) = cmap.subtable(index as u16) else {
                continue;
            };
            let slot = match (record.platform_id(), record.encoding_id()) {
                (PlatformId::Windows, 0) => &mut symbol,
                (PlatformId::Windows, 1 | 10) | (PlatformId::Unicode, 0..=4 | 6) => &mut unicode,
                (PlatformId::Macintosh, 0) => &mut mac,
                _ => continue,
            };
            *slot = Some(table);
        }
    }
    let find = |table: &Option<CmapSubtable>, code: u32| {
        let glyph = table.as_ref()?.map_codepoint(code)?.to_u32();
        Some(glyph).filter(|glyph| *glyph != 0)
    };
    let no_table = unicode.is_none() && symbol.is_none() && mac.is_none();
    let mac_roman = Encoding::MacRoman.table();
    let mut names: HashMap<u8, &[u8]> = HashMap::new();
    names.extend(
        encoding
            .names
            .iter()
            .map(|(code, name)| (*code, name.as_slice())),
    );
    // Glyph names are needed only for codes that the tables do not have.
    let mut by_name: Option<HashMap<Vec<u8>, u32>> = None;

    let mut glyphs = HashMap::new();
    for code in 0..=255u8 {
        let by_encoding = names.contains_key(&code) || !symbolic;
        let text = texts[usize::from(code)].as_deref();
        let c = text.and_then(|text| text.chars().next());
        let mut glyph = None;
        if by_encoding && !(symbolic && symbol.is_some()) {
            let in_mac = |c: char| {
                let code = mac_roman.iter().position(|other| *other == Some(c))?;
                find(&mac, code as u32)
            };
            glyph = c.and_then(|c| find(&unicode, c.into()).or_else(|| in_mac(c)));
            if let (None, Some(name)) = (glyph, names.get(&code)) {
                let by_name = by_name.get_or_insert_with(|| glyph_names(font));
                glyph = by_name.get(*name).copied();
            }
        }
        let code = u32::from(code);
        let glyph = glyph
            .or_else(|| find(&symbol, 0xF000 + code))
            .or_else(|| find(&symbol, code))
            .or_else(|| find(&mac, code))
            .or_else(|| find(&unicode, c?.into()))
            .or(no_table.then_some(code));
        glyphs.extend(glyph.map(|glyph| (code, glyph)));
    }
    glyphs
}

fn glyph_names(font: &FontRef) -> HashMap<Vec<u8>, u32> {
    let names = font.glyph_names();
    let names = names.iter().map(|(glyph, name)| {
        let name = name.as_str().as_bytes().to_vec();
        (name, glyph.to_u32())
    });
    names.collect()
}

fn type3(document: &Document, dict: &Dict) -> Type3 {
    let get = |key: &str| document.lookup(dict, key).unwrap_or(Object::Null);
    let matrix = document.numbers_of(&get("FontMatrix"), 6);
    let matrix = matrix.and_then(|matrix| Matrix::try_from(matrix).ok());
    let procedures = get("CharProcs");
    let mut found = HashMap::new();
    for (code, name) in SimpleEncoding::load(document, dict).names {
        let procedure = procedures.as_dict().and_then(|dict| dict.get_bytes(&name));
        found.extend(procedure.map(|procedure| (u32::from(code), procedure.clone())));
    }
    Type3 {
        matrix: matrix.unwrap_or([0.001, 0.0, 0.0, 0.001, 0.0, 0.0]),
        procedures: found,
        resources: match get("Resources") {
            Object::Dict(dict) => Some(dict),
            _ => None,
        },
    }
}

/// How wide a text is in a font for size 1, without joining its letters, and
/// the height and the part above the baseline of a line, as Word has them.
/// `None` if the font has not all letters.
pub fn text_width(file: &FontFile, text: &str) -> Option<(f32, [f32; 2])> {
    let font = FontRef::from_index(&file.data, file.index).ok()?;
    let charmap = font.charmap();
    let metrics = font.glyph_metrics(Size::new(1.0), LocationRef::default());
    let mut width = 0.0;
    for c in text.chars() {
        width += metrics.advance_width(charmap.map(c)?)?;
    }
    let units = f32::from(font.head().ok()?.units_per_em()).max(1.0);
    let os2 = font.os2().ok()?;
    let above = f32::from(os2.us_win_ascent()) / units;
    let below = f32::from(os2.us_win_descent()) / units;
    Some((width, [above + below, above]))
}

fn request(base_font: &str, family: Option<&[u8]>, flags: i64, weight: f64) -> FontRequest {
    // Subsets have six letters and a plus sign in front.
    let name = match base_font.split_once('+') {
        Some((tag, name)) if tag.len() == 6 => name,
        _ => base_font,
    };
    let lower = name.to_ascii_lowercase();
    let has = |part: &str| lower.contains(part);
    let serif = flags & 2 != 0;
    let monospace = flags & 1 != 0;
    let (family, serif, monospace) =
        if has("helvetica") || (has("arial") && !has("narrow") && !has("unicode")) {
            ("Arial".into(), false, false)
        } else if lower.starts_with("times") {
            ("Times New Roman".into(), true, false)
        } else if lower.starts_with("courier") {
            ("Courier New".into(), true, true)
        } else if lower == "symbol" || lower == "symbolmt" {
            ("Cambria Math".into(), true, false)
        } else if lower == "zapfdingbats" {
            ("Segoe UI Symbol".into(), false, false)
        } else {
            let family = family.map(crate::document::text_string);
            let family = family.filter(|family| !family.is_empty());
            (family.unwrap_or_else(|| family_of(name)), serif, monospace)
        };
    FontRequest {
        family,
        bold: has("bold")
            || has("black")
            || has("heavy")
            || weight >= 600.0
            || flags & 1 << 18 != 0,
        italic: has("italic") || has("oblique") || flags & 64 != 0,
        serif,
        monospace,
        base_font: base_font.into(),
    }
}

/// `BookAntiqua-BoldItalic` is of the family `Book Antiqua`.
fn family_of(name: &str) -> String {
    let name = name.split(['-', ',']).next().unwrap_or_default();
    let name = name.trim_end_matches("MT").trim_end_matches("PS");
    let mut family = String::new();
    let mut last = ' ';
    for c in name.chars() {
        if c.is_uppercase() && last.is_lowercase() {
            family.push(' ');
        }
        family.push(c);
        last = c;
    }
    family
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stand_ins() {
        let find = |name: &str, flags| {
            let r = request(name, None, flags, 400.0);
            (r.family, r.bold, r.italic, r.serif, r.monospace)
        };
        let is = |family: &str, bold, italic, serif, monospace| {
            (family.to_owned(), bold, italic, serif, monospace)
        };
        assert_eq!(
            find("Helvetica-BoldOblique", 0),
            is("Arial", true, true, false, false)
        );
        assert_eq!(find("ArialMT", 32), is("Arial", false, false, false, false));
        assert_eq!(
            find("TimesNewRomanPS-ItalicMT", 34),
            is("Times New Roman", false, true, true, false)
        );
        assert_eq!(
            find("Courier", 0),
            is("Courier New", false, false, true, true)
        );
        assert_eq!(
            find("ABCDEF+BookAntiqua,Bold", 2),
            is("Book Antiqua", true, false, true, false)
        );
        assert_eq!(
            find("SegoeUI", 32),
            is("Segoe UI", false, false, false, false)
        );
        let named = request("F1", Some(b"Nirmala UI"), 0, 700.0);
        assert_eq!((named.family.as_str(), named.bold), ("Nirmala UI", true));
    }
}
