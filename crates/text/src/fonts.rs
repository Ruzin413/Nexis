//! Loaded fonts, parsed once and shared by every shaping call.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, OnceLock, RwLock, RwLockReadGuard, RwLockWriteGuard, Weak};

use ed_render::{FontId, PathCmd, Point};
use skrifa::font::metrics::LineBox;
use skrifa::font::{Blob, Source};
use skrifa::raw::TableProvider;
use skrifa::{DrawMemory, Font, GlyphId, PathSink, ScalerFont};

use crate::alone::alone;
use crate::catalogue::{Catalogue, InstalledFace, InstalledFamily, key};
use crate::fallback;

/// Bundled stand-in for Calibri, loaded first by [`FontStore::bundled`].
pub const CARLITO: FontId = FontId(0);
/// Bundled Devanagari font, loaded second by [`FontStore::bundled`].
pub const NOTO_SANS_DEVANAGARI: FontId = FontId(1);

/// Slant of the italic made for fonts without one: tan 12°.
pub const SYNTHETIC_SLANT: f32 = 0.2126;
/// How much thicker the bold is that is made for fonts without one, in sizes.
pub const SYNTHETIC_WEIGHT: f32 = 1.0 / 36.0;
/// Heavier fonts are not made bold: Arial Black is.
const MAX_THICKENED: u16 = 550;
/// A font file larger than this is not loaded; the largest that come with
/// Windows have about 35 MB.
const MAX_FONT: u64 = 64 << 20;

/// A letter with more bytes of signs than this is not remembered.
const LONGEST_NOTED: usize = 64;

static CARLITO_DATA: &[u8] = include_bytes!("../../../assets/fonts/Carlito-Regular.ttf");
static CARLITO_BOLD_DATA: &[u8] = include_bytes!("../../../assets/fonts/Carlito-Bold.ttf");
static CARLITO_ITALIC_DATA: &[u8] = include_bytes!("../../../assets/fonts/Carlito-Italic.ttf");
static CARLITO_BOLD_ITALIC_DATA: &[u8] =
    include_bytes!("../../../assets/fonts/Carlito-BoldItalic.ttf");
static NOTO_DEVANAGARI_DATA: &[u8] =
    include_bytes!("../../../assets/fonts/NotoSansDevanagari-Regular.ttf");
static NOTO_DEVANAGARI_BOLD_DATA: &[u8] =
    include_bytes!("../../../assets/fonts/NotoSansDevanagari-Bold.ttf");

/// One face that comes with the program. The index of one in [`BUNDLED`] is
/// its [`FontId`]; those in [`PACKED`] get theirs when they are first used.
#[derive(Clone, Copy, Debug)]
pub struct BundledFace {
    pub data: &'static [u8],
    pub family: &'static str,
    pub bold: bool,
    pub italic: bool,
    /// An upright font slanted by [`SYNTHETIC_SLANT`], because the family
    /// has no italic. Only its outlines are slanted.
    pub slanted: bool,
    /// Ascent and descent, in its own units, of the font it is the twin of,
    /// where its own are others: pages must break in the same places too.
    pub line: Option<(u16, u16)>,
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
        line: None,
    }
}

/// A face of [`PACKED`], from the file of that name.
macro_rules! packed {
    ($file:literal, $family:expr, $bold:literal, $italic:literal) => {
        face(
            include_bytes!(concat!("../../../assets/fonts/", $file, ".ttf")),
            $family,
            $bold,
            $italic,
            false,
        )
    };
}

/// Gelasio with the line of Georgia.
const fn as_georgia(face: BundledFace) -> BundledFace {
    BundledFace {
        line: Some((1878, 449)),
        ..face
    }
}

/// Fonts with the widths of those of Office, and one for equations, for PCs
/// without them. Nothing of them is read before a document needs it.
pub static PACKED: [BundledFace; 21] = [
    packed!("LiberationSans-Regular", "Liberation Sans", false, false),
    packed!("LiberationSans-Bold", "Liberation Sans", true, false),
    packed!("LiberationSans-Italic", "Liberation Sans", false, true),
    packed!("LiberationSans-BoldItalic", "Liberation Sans", true, true),
    packed!("LiberationSerif-Regular", "Liberation Serif", false, false),
    packed!("LiberationSerif-Bold", "Liberation Serif", true, false),
    packed!("LiberationSerif-Italic", "Liberation Serif", false, true),
    packed!("LiberationSerif-BoldItalic", "Liberation Serif", true, true),
    packed!("LiberationMono-Regular", "Liberation Mono", false, false),
    packed!("LiberationMono-Bold", "Liberation Mono", true, false),
    packed!("LiberationMono-Italic", "Liberation Mono", false, true),
    packed!("LiberationMono-BoldItalic", "Liberation Mono", true, true),
    packed!("Caladea-Regular", "Caladea", false, false),
    packed!("Caladea-Bold", "Caladea", true, false),
    packed!("Caladea-Italic", "Caladea", false, true),
    packed!("Caladea-BoldItalic", "Caladea", true, true),
    as_georgia(packed!("Gelasio-Regular", "Gelasio", false, false)),
    as_georgia(packed!("Gelasio-Bold", "Gelasio", true, false)),
    as_georgia(packed!("Gelasio-Italic", "Gelasio", false, true)),
    as_georgia(packed!("Gelasio-BoldItalic", "Gelasio", true, true)),
    packed!("STIXTwoMath-Regular", MATH, false, false),
];

/// The packed font for equations.
const MATH: &str = "STIX Two Math";

/// Fonts of Office that every PC can choose: where one is missing, its twin
/// with the same widths draws it.
pub const ALWAYS: [&str; 6] = [
    "Arial",
    "Calibri",
    "Cambria",
    "Courier New",
    "Georgia",
    "Times New Roman",
];

/// The faces of a family that comes with the program, without those that are
/// only slanted.
pub fn own_faces(family: &str) -> impl Iterator<Item = &'static BundledFace> {
    let loaded: &'static [BundledFace] = &BUNDLED;
    let all = loaded.iter().chain(&PACKED);
    all.filter(move |f| !f.slanted && f.family.eq_ignore_ascii_case(family))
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

/// Families that stand in for one that is not there, the best first, with
/// whether their letters are as wide. Compared without case.
const STAND_INS: &[(&str, &str, bool)] = &[
    ("Calibri", "Carlito", true),
    ("Calibri Light", "Carlito", false),
    ("Cambria", "Caladea", true),
    ("Caladea", "Cambria", true),
    // Its letters are those of Cambria.
    ("Cambria Math", "Cambria", true),
    ("Cambria Math", "Caladea", true),
    ("Arial", "Liberation Sans", true),
    ("Arial", "Arimo", true),
    ("Liberation Sans", "Arial", true),
    ("Arimo", "Arial", true),
    ("Arimo", "Liberation Sans", true),
    ("Helvetica", "Arial", true),
    ("Helvetica", "Liberation Sans", true),
    ("Arial MT", "Arial", true),
    ("Arial MT", "Liberation Sans", true),
    ("ArialMT", "Arial", true),
    ("ArialMT", "Liberation Sans", true),
    ("Times New Roman", "Liberation Serif", true),
    ("Times New Roman", "Tinos", true),
    ("Liberation Serif", "Times New Roman", true),
    ("Tinos", "Times New Roman", true),
    ("Tinos", "Liberation Serif", true),
    ("Times", "Times New Roman", true),
    ("Times", "Liberation Serif", true),
    ("Times Roman", "Times New Roman", true),
    ("Times Roman", "Liberation Serif", true),
    ("TimesNewRoman", "Times New Roman", true),
    ("TimesNewRoman", "Liberation Serif", true),
    ("TimesNewRomanPS", "Times New Roman", true),
    ("TimesNewRomanPS", "Liberation Serif", true),
    ("TimesNewRomanPSMT", "Times New Roman", true),
    ("TimesNewRomanPSMT", "Liberation Serif", true),
    ("Courier New", "Liberation Mono", true),
    ("Courier New", "Cousine", true),
    ("Liberation Mono", "Courier New", true),
    ("Cousine", "Courier New", true),
    ("Cousine", "Liberation Mono", true),
    ("Courier", "Courier New", true),
    ("Courier", "Liberation Mono", true),
    ("CourierNew", "Courier New", true),
    ("CourierNew", "Liberation Mono", true),
    ("CourierNewPSMT", "Courier New", true),
    ("CourierNewPSMT", "Liberation Mono", true),
    ("Georgia", "Gelasio", true),
    ("Gelasio", "Georgia", true),
    ("Mangal", "Nirmala UI", false),
    ("Mangal", "Noto Sans Devanagari", false),
    ("Nirmala UI", "Mangal", false),
    ("Nirmala UI", "Noto Sans Devanagari", false),
    ("Kokila", "Mangal", false),
    ("Kokila", "Noto Sans Devanagari", false),
    ("Aparajita", "Mangal", false),
    ("Aparajita", "Noto Sans Devanagari", false),
    ("Utsaah", "Mangal", false),
    ("Utsaah", "Noto Sans Devanagari", false),
    ("Kalimati", "Mangal", false),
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

/// The bytes of a font file, shared by all that use it.
#[derive(Clone)]
pub enum FontBytes {
    Static(&'static [u8]),
    Shared(Arc<[u8]>),
}

impl AsRef<[u8]> for FontBytes {
    fn as_ref(&self) -> &[u8] {
        match self {
            FontBytes::Static(data) => data,
            FontBytes::Shared(data) => data,
        }
    }
}

impl From<&FontBytes> for Source {
    fn from(bytes: &FontBytes) -> Self {
        match bytes {
            FontBytes::Static(data) => Source::from(*data),
            FontBytes::Shared(data) => Source::from(Blob::Shared(Arc::new(data.clone()))),
        }
    }
}

/// Where a loaded font comes from, for those who draw or embed it.
#[derive(Clone)]
pub struct FontOrigin {
    pub bytes: FontBytes,
    /// The font in a collection, else 0.
    pub index: u32,
    pub family: String,
    /// The family with all its weights: "Calibri" for "Calibri Light".
    pub larger_family: Option<String>,
    pub weight: u16,
    /// 5 is normal, less is narrower.
    pub width: u16,
    pub italic: bool,
    /// The outlines lean right by this much per unit of height, because the
    /// family has no italic.
    pub slant: f32,
    /// The outlines are this much thicker, in sizes, because the family has
    /// no bold.
    pub thicker: f32,
    /// It is installed on the PC, not bundled or out of a document.
    pub installed: bool,
}

pub(crate) struct LoadedFont {
    pub(crate) font: Font,
    family: FamilyId,
    bold: bool,
    italic: bool,
    origin: FontOrigin,
    scaler: ScalerFont,
    pub(crate) units_per_em: f32,
    /// Line extents in font units, both positive.
    pub(crate) ascent: f32,
    pub(crate) descent: f32,
    /// How much of its height is above the baseline, without the room
    /// between lines.
    pub(crate) share_above: f32,
    /// See [`BundledFace::line`].
    pub(crate) line: Option<(u16, u16)>,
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
            slant: self.origin.slant,
            cmds: Vec::new(),
        };
        if outline.draw(DrawMemory::Scratch, &mut sink).is_err() {
            return Vec::new();
        }
        if self.origin.thicker > 0.0 {
            thicken(&mut sink.cmds, self.origin.thicker * size);
        }
        sink.cmds
    }
}

/// A family that a document may use, with the faces loaded so far.
struct Family {
    name: String,
    /// In load order. Empty for an installed family of which no face was
    /// needed yet.
    loaded: Vec<FontId>,
    installed: Option<Installed>,
    /// Its faces are in [`PACKED`].
    packed: bool,
    /// The face for regular, bold, italic and both, once it was asked for.
    faces: [Option<FontId>; 4],
}

/// An installed family with the files of its faces.
struct Installed {
    family: Arc<InstalledFamily>,
    paths: Vec<PathBuf>,
}

/// What a document says about a font that the PC may not have.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FontHint {
    /// Other names it is known by.
    pub other_names: Vec<String>,
    /// Its letters have feet, as those of Times New Roman.
    pub serif: bool,
    /// It has signs instead of letters.
    pub symbol: bool,
}

#[derive(Default)]
struct State {
    /// Whether the fonts in [`PACKED`] count.
    has_packed: bool,
    fonts: Vec<Arc<LoadedFont>>,
    families: Vec<Family>,
    matches: HashMap<String, FontMatch>,
    hints: HashMap<String, FontHint>,
    /// The font for a character that the font of its run does not have, by
    /// character, bold and italic.
    others: HashMap<(char, bool, bool), FontId>,
    /// Letters with their signs that no font has, by style. Whole ones: a
    /// sign that is missing everywhere says nothing of the letter below it.
    nowhere: HashMap<Box<str>, [bool; 4]>,
    /// Files in use, for the other fonts of a collection.
    files: HashMap<PathBuf, Weak<[u8]>>,
}

/// What is known of the fonts of the PC.
#[derive(Default)]
enum Known {
    /// Nobody asked for them: only the fonts loaded one by one count.
    #[default]
    Unwanted,
    /// They are being read. Who needs a font waits.
    Coming,
    Ready(Arc<Catalogue>),
}

/// Fonts in load order: the first loaded is `FontId(0)`. A font keeps its
/// number for as long as the store lives.
#[derive(Default)]
pub struct FontStore {
    state: RwLock<State>,
    known: Mutex<Known>,
    told: Condvar,
}

/// Given out by [`FontStore::expect_installed`]. When it is dropped without
/// a catalogue, nobody waits for one any longer.
pub struct ComingFonts(Arc<FontStore>);

impl ComingFonts {
    pub fn ready(self, catalogue: Catalogue) {
        self.0.set_installed(catalogue);
    }
}

impl Drop for ComingFonts {
    fn drop(&mut self) {
        let mut known = lock(&self.0.known);
        if matches!(*known, Known::Coming) {
            *known = Known::Unwanted;
        }
        self.0.told.notify_all();
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// A font to be added to a store.
struct New<'a> {
    font: Option<Font>,
    family: &'a str,
    bold: bool,
    italic: bool,
    origin: FontOrigin,
    line: Option<(u16, u16)>,
}

impl New<'static> {
    fn own(f: &BundledFace) -> Self {
        let bytes = FontBytes::Static(f.data);
        let mut origin = origin(bytes, f.family, f.bold, f.italic && !f.slanted);
        origin.slant = if f.slanted { SYNTHETIC_SLANT } else { 0.0 };
        New {
            font: Font::new(f.data, 0),
            family: f.family,
            bold: f.bold,
            italic: f.italic,
            origin,
            line: f.line,
        }
    }
}

fn origin(bytes: FontBytes, family: &str, bold: bool, italic: bool) -> FontOrigin {
    FontOrigin {
        bytes,
        index: 0,
        family: family.to_owned(),
        larger_family: None,
        weight: if bold { 700 } else { 400 },
        width: 5,
        italic,
        slant: 0.0,
        thicker: 0.0,
        installed: false,
    }
}

fn style(bold: bool, italic: bool) -> usize {
    usize::from(bold) + 2 * usize::from(italic)
}

impl State {
    fn family(&self, name: &str) -> Option<FamilyId> {
        let name = key(name);
        let i = self.families.iter().position(|f| key(&f.name) == name)?;
        Some(FamilyId(i as u32))
    }

    fn add(&mut self, new: New) -> Result<FontId, FontError> {
        let font = new.font.ok_or(FontError::NotAFont)?;
        if font.num_glyphs() == 0 {
            return Err(FontError::NoGlyphs);
        }
        let id = FontId(u32::try_from(self.fonts.len()).map_err(|_| FontError::TooManyFonts)?);
        let family = self.family(new.family).unwrap_or_else(|| {
            self.families.push(Family {
                name: new.family.to_owned(),
                loaded: Vec::new(),
                installed: None,
                packed: false,
                faces: [None; 4],
            });
            FamilyId(self.families.len() as u32 - 1)
        });
        let line = new.line.map(|(up, down)| (f32::from(up), f32::from(down)));
        let (ascent, descent) = line.unwrap_or_else(|| line_extents(&font));
        let share_above = line.map_or_else(|| share_above(&font), |(up, down)| up / (up + down));
        let units_per_em = f32::from(font.metrics().units_per_em);
        let scaler = ScalerFont::force_unhinted(font.clone(), None);
        self.fonts.push(Arc::new(LoadedFont {
            font,
            family,
            bold: new.bold,
            italic: new.italic,
            origin: new.origin,
            scaler,
            units_per_em,
            ascent,
            descent,
            share_above,
            line: new.line,
        }));
        let family = &mut self.families[family.0 as usize];
        family.loaded.push(id);
        family.faces = [None; 4];
        Ok(id)
    }

    /// The bytes of a file, once for all fonts in it.
    fn read(&mut self, path: &Path) -> Option<Arc<[u8]>> {
        if let Some(data) = self.files.get(path).and_then(Weak::upgrade) {
            return Some(data);
        }
        if std::fs::metadata(path).ok()?.len() > MAX_FONT {
            return None;
        }
        let data: Arc<[u8]> = std::fs::read(path).ok()?.into();
        self.files.insert(path.to_owned(), Arc::downgrade(&data));
        Some(data)
    }

    /// Loads the face of an installed family for bold and italic as asked.
    fn load_installed(&mut self, family: FamilyId, bold: bool, italic: bool) -> Option<FontId> {
        let of = &self.families.get(family.0 as usize)?;
        let installed = of.installed.as_ref()?;
        let about = installed.family.clone();
        let wanted = if bold { 700 } else { 400 };
        let off = |f: &InstalledFace| {
            let style = 2 * u8::from(f.bold != bold) + u8::from(f.italic != italic);
            (style, f.weight.abs_diff(wanted), f.width.abs_diff(5))
        };
        let mut order: Vec<usize> = (0..about.faces.len()).collect();
        order.sort_by_key(|&i| off(&about.faces[i]));
        let faces: Vec<(usize, PathBuf)> = order
            .into_iter()
            .map(|i| (i, installed.paths[i].clone()))
            .collect();
        for (i, path) in faces {
            let face = &about.faces[i];
            let thicker = if bold && !face.bold && face.weight <= MAX_THICKENED {
                SYNTHETIC_WEIGHT
            } else {
                0.0
            };
            let slant = if italic && !face.italic {
                SYNTHETIC_SLANT
            } else {
                0.0
            };
            // The same font may be there already, for another style.
            let same = self.families[family.0 as usize].loaded.iter().copied();
            let same = same.filter_map(|id| Some((id, self.fonts.get(id.0 as usize)?)));
            let mut font = None;
            for (id, loaded) in same {
                let o = &loaded.origin;
                if o.index == face.index
                    && o.weight == face.weight
                    && o.width == face.width
                    && o.italic == face.italic
                {
                    if o.thicker == thicker && o.slant == slant {
                        return Some(id);
                    }
                    font = Some((loaded.font.clone(), o.bytes.clone()));
                }
            }
            let loaded = font.or_else(|| {
                let bytes = FontBytes::Shared(self.read(&path)?);
                Some((Font::new(&bytes, face.index)?, bytes))
            });
            let Some((font, bytes)) = loaded else {
                continue;
            };
            let added = self.add(New {
                font: Some(font),
                family: &about.name,
                bold,
                italic,
                origin: FontOrigin {
                    bytes,
                    index: face.index,
                    family: about.name.clone(),
                    larger_family: about.larger_family.clone(),
                    weight: face.weight,
                    width: face.width,
                    italic: face.italic,
                    slant,
                    thicker,
                    installed: true,
                },
                line: None,
            });
            if let Ok(id) = added {
                return Some(id);
            }
        }
        None
    }

    /// Loads the face of a packed family nearest to what was asked.
    fn load_packed(&mut self, family: FamilyId, bold: bool, italic: bool) -> Option<FontId> {
        let of = self.families.get(family.0 as usize)?;
        let faces = PACKED.iter().filter(|f| f.family == of.name);
        let face =
            faces.max_by_key(|f| u8::from(f.bold == bold) * 2 + u8::from(f.italic == italic))?;
        let there = of.loaded.iter().find(|id| {
            let f = &self.fonts[id.0 as usize];
            (f.bold, f.italic) == (face.bold, face.italic)
        });
        if let Some(id) = there {
            return Some(*id);
        }
        self.add(New::own(face)).ok()
    }

    /// The loaded face of `family` nearest to what was asked.
    fn nearest(&self, family: FamilyId, bold: bool, italic: bool) -> Option<FontId> {
        let of = self.families.get(family.0 as usize)?;
        let score = |id: &FontId| {
            let f = &self.fonts[id.0 as usize];
            u8::from(f.bold == bold) * 2 + u8::from(f.italic == italic)
        };
        let best = of.loaded.iter().max_by_key(|id| (score(id), Reverse(id.0)));
        best.copied()
    }

    fn face(&mut self, family: FamilyId, bold: bool, italic: bool) -> Option<FontId> {
        let of = self.families.get(family.0 as usize)?;
        let style = style(bold, italic);
        if let Some(id) = of.faces[style] {
            return Some(id);
        }
        let found = if of.installed.is_some() {
            let own = self.load_installed(family, bold, italic);
            // The file may be gone since it was found.
            own.or_else(|| self.nearest(FamilyId::DEFAULT, bold, italic))
        } else if of.packed {
            self.load_packed(family, bold, italic)
        } else {
            self.nearest(family, bold, italic)
        };
        self.families[family.0 as usize].faces[style] = found;
        found
    }

    /// The family of an installed font, which is not loaded yet.
    fn know(&mut self, catalogue: &Catalogue, family: &Arc<InstalledFamily>) -> FamilyId {
        if let Some(id) = self.family(&family.name) {
            return id;
        }
        let path = |f| catalogue.path(f).map(Path::to_owned).unwrap_or_default();
        self.families.push(Family {
            name: family.name.clone(),
            loaded: Vec::new(),
            installed: Some(Installed {
                paths: family.faces.iter().map(path).collect(),
                family: family.clone(),
            }),
            packed: false,
            faces: [None; 4],
        });
        FamilyId(self.families.len() as u32 - 1)
    }

    /// A packed family, of which nothing is read yet.
    fn know_packed(&mut self, name: &str) -> Option<FamilyId> {
        let mut packed = PACKED.iter().filter(|_| self.has_packed);
        let face = packed.find(|f| f.family.eq_ignore_ascii_case(name))?;
        self.families.push(Family {
            name: face.family.to_owned(),
            loaded: Vec::new(),
            installed: None,
            packed: true,
            faces: [None; 4],
        });
        Some(FamilyId(self.families.len() as u32 - 1))
    }
}

impl FontStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Carlito as [`CARLITO`], then Noto Sans Devanagari as
    /// [`NOTO_SANS_DEVANAGARI`].
    /// The other faces follow in [`BUNDLED`] order: Carlito bold, italic
    /// and bold italic, Noto Sans Devanagari bold, and the two slanted
    /// Devanagari faces that stand in for italics. The fonts in [`PACKED`]
    /// are there too, each once it is asked for.
    pub fn bundled() -> Result<Self, FontError> {
        let store = Self::new();
        let mut state = store.state_mut();
        state.has_packed = true;
        for f in &BUNDLED {
            state.add(New::own(f))?;
        }
        drop(state);
        Ok(store)
    }

    /// The one store of the program, in which a [`FontId`] means the same
    /// for everybody: the bundled fonts, and the installed ones once
    /// [`expect_installed`](Self::expect_installed) or
    /// [`set_installed`](Self::set_installed) was called.
    pub fn shared() -> Result<Arc<Self>, FontError> {
        static SHARED: OnceLock<Result<Arc<FontStore>, FontError>> = OnceLock::new();
        SHARED.get_or_init(|| Self::bundled().map(Arc::new)).clone()
    }

    fn state(&self) -> RwLockReadGuard<'_, State> {
        self.state.read().unwrap_or_else(|e| e.into_inner())
    }

    fn state_mut(&self) -> RwLockWriteGuard<'_, State> {
        self.state.write().unwrap_or_else(|e| e.into_inner())
    }

    /// Says that the installed fonts are being read. Until they are there,
    /// [`match_font`](Self::match_font) waits when it needs them, so that no
    /// document is laid out with other fonts first.
    pub fn expect_installed(self: &Arc<Self>) -> ComingFonts {
        *lock(&self.known) = Known::Coming;
        ComingFonts(self.clone())
    }

    /// The fonts installed now. Families in use stay as they are; `true` when
    /// a name may be matched otherwise than before.
    pub fn set_installed(&self, catalogue: Catalogue) -> bool {
        let mut known = lock(&self.known);
        if matches!(&*known, Known::Ready(old) if **old == catalogue) {
            return false;
        }
        *known = Known::Ready(Arc::new(catalogue));
        drop(known);
        self.told.notify_all();
        let mut state = self.state_mut();
        let before = state.matches.len();
        state.matches.retain(|_, m| !m.substituted);
        state.others.clear();
        state.nowhere.clear();
        state.matches.len() != before
    }

    /// The installed fonts, which may take a moment when they are just being
    /// read. `None` when nobody reads them.
    pub fn installed(&self) -> Option<Arc<Catalogue>> {
        let mut known = lock(&self.known);
        loop {
            match &*known {
                Known::Unwanted => return None,
                Known::Ready(catalogue) => return Some(catalogue.clone()),
                Known::Coming => known = self.told.wait(known).unwrap_or_else(|e| e.into_inner()),
            }
        }
    }

    /// Loads the first font in `data` (a TrueType or OpenType file, or the
    /// first face of a collection) as a regular face of a family named
    /// after its load order.
    pub fn load(&mut self, data: Vec<u8>) -> Result<FontId, FontError> {
        let family = format!("font {}", self.len());
        self.load_face(data, &family, false, false)
    }

    /// As [`load`](Self::load), without copying data that lives forever.
    pub fn load_static(&mut self, data: &'static [u8]) -> Result<FontId, FontError> {
        let family = format!("font {}", self.len());
        self.load_bytes(FontBytes::Static(data), &family, false, false)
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
        self.load_bytes(FontBytes::Shared(data.into()), family, bold, italic)
    }

    fn load_bytes(
        &self,
        bytes: FontBytes,
        family: &str,
        bold: bool,
        italic: bool,
    ) -> Result<FontId, FontError> {
        self.state_mut().add(New {
            font: Font::new(&bytes, 0),
            family,
            bold,
            italic,
            origin: origin(bytes, family, bold, italic),
            line: None,
        })
    }

    /// Adds a font that a document brings along, unless the PC has the
    /// family. `true` when names may be matched otherwise than before.
    pub fn add_embedded(&self, data: Vec<u8>, family: &str, bold: bool, italic: bool) -> bool {
        if data.len() as u64 > MAX_FONT {
            return false;
        }
        let installed = self.installed();
        if installed.is_some_and(|c| c.find(family).is_some()) {
            return false;
        }
        // The document may have been opened before.
        let has = |state: &State| {
            let of = state.family(family)?;
            let mut faces = state.families[of.0 as usize].loaded.iter();
            faces.find(|id| {
                let f = &state.fonts[id.0 as usize];
                f.bold == bold && f.italic == italic
            })?;
            Some(())
        };
        if has(&self.state()).is_some() {
            return false;
        }
        if self
            .load_bytes(FontBytes::Shared(data.into()), family, bold, italic)
            .is_err()
        {
            return false;
        }
        let mut state = self.state_mut();
        state.matches.remove(&key(family));
        state.others.clear();
        state.nowhere.clear();
        true
    }

    /// Notes what a document says about a font, before it is laid out.
    pub fn describe(&self, name: &str, hint: FontHint) {
        let name = key(name);
        let mut state = self.state_mut();
        if state.hints.get(&name) == Some(&hint) {
            return;
        }
        if state.matches.get(&name).is_some_and(|m| m.substituted) {
            state.matches.remove(&name);
        }
        state.hints.insert(name, hint);
    }

    /// The families known so far, in the order of their [`FamilyId`].
    pub fn families(&self) -> Vec<String> {
        let state = self.state();
        state.families.iter().map(|f| f.name.clone()).collect()
    }

    pub fn family_name(&self, family: FamilyId) -> Option<String> {
        let state = self.state();
        Some(state.families.get(family.0 as usize)?.name.clone())
    }

    /// The family a document's font name is drawn with: the family of that
    /// name, else its stand-in, else [`FamilyId::DEFAULT`].
    pub fn match_font(&self, name: &str) -> FontMatch {
        // "@" turns the letters of a font for writing downwards.
        let asked = key(name.trim_start_matches('@'));
        if let Some(found) = self.state().matches.get(&asked) {
            return *found;
        }
        // Without the lock: this may wait for the fonts of the PC.
        let bundled = self.state().family(&asked);
        let installed = match bundled {
            Some(_) => None,
            None => self.installed(),
        };
        let mut state = self.state_mut();
        let hint = state.hints.get(&asked).cloned();
        let mut find = |name: &str| {
            if let Some(family) = state.family(name) {
                return Some(family);
            }
            let of_pc = installed.as_ref().and_then(|c| Some((c, c.find(name)?)));
            match of_pc {
                Some((catalogue, family)) => Some(state.know(catalogue, family)),
                None => state.know_packed(name),
            }
        };
        let found = match bundled.or_else(|| find(&asked)) {
            Some(family) => FontMatch {
                family,
                substituted: false,
                metric_compatible: true,
            },
            None => {
                let known = STAND_INS
                    .iter()
                    .filter(|(name, _, _)| name.eq_ignore_ascii_case(&asked))
                    .map(|&(_, with, same)| (with, same));
                let others = hint.iter().flat_map(|h| &h.other_names);
                // As Word does it, tried with 29 names.
                let last = match &hint {
                    Some(h) if h.symbol => "Wingdings",
                    Some(h) if !h.serif => "Calibri",
                    _ => "Cambria",
                };
                let (family, same) = known
                    .chain(others.map(|name| (name.as_str(), false)))
                    .chain([(last, false)])
                    .find_map(|(with, same)| Some((find(with)?, same)))
                    .unwrap_or((FamilyId::DEFAULT, false));
                FontMatch {
                    family,
                    substituted: true,
                    metric_compatible: same,
                }
            }
        };
        state.matches.insert(asked, found);
        found
    }

    /// The face of `family` nearest to bold and italic as asked: the exact
    /// face, else one that keeps the weight, else the regular face. `None`
    /// for an unknown family.
    pub fn face(&self, family: FamilyId, bold: bool, italic: bool) -> Option<FontId> {
        let known = self.state().families.get(family.0 as usize)?.faces[style(bold, italic)];
        known.or_else(|| self.state_mut().face(family, bold, italic))
    }

    /// The font for a letter with its signs, `text`, that the face of its run
    /// does not have: `covers` says whether a font has all of it. `first` is
    /// the first character of it that shows.
    pub(crate) fn other(
        &self,
        text: &str,
        first: char,
        (bold, italic): (bool, bool),
        covers: &dyn Fn(&LoadedFont) -> bool,
    ) -> Option<(FontId, Arc<LoadedFont>)> {
        let slot = (first, bold, italic);
        let known = {
            let state = self.state();
            // Many letters are missing everywhere.
            let nowhere = state.nowhere.get(text);
            if nowhere.is_some_and(|styles| styles[style(bold, italic)]) {
                return None;
            }
            state.others.get(&slot).copied()
        };
        if let Some(id) = known {
            let font = self.get(id)?;
            if covers(&font) {
                return Some((id, font));
            }
        }
        let good = |id: Option<FontId>| {
            let id = id?;
            let font = self.get(id)?;
            covers(&font).then_some((id, font))
        };
        let installed = self.installed();
        let of_script = installed.iter().flat_map(|_| fallback::families(first));
        let found = of_script
            .into_iter()
            .find_map(|name| {
                let m = self.match_font(name);
                good((!m.substituted).then(|| self.face(m.family, bold, italic))?)
            })
            .or_else(|| {
                let own = self.state().loaded_alone();
                let faces = own.iter().map(|&f| self.face(f, bold, italic));
                faces.map(good).find(Option::is_some).flatten()
            })
            .or_else(|| {
                // Not one that happens to be in use for some other document.
                let alone = self.state().fonts_alone();
                alone.into_iter().find_map(|id| good(Some(id)))
            })
            .or_else(|| {
                let catalogue = installed.as_ref()?;
                fallback::with_range(catalogue, first).find_map(|name| {
                    let m = self.match_font(name);
                    good(self.face(m.family, bold, italic))
                })
            })
            .or_else(|| {
                let m = fallback::is_sign(first).then(|| self.match_font(MATH))?;
                good((!m.substituted).then(|| self.face(m.family, bold, italic))?)
            });
        match &found {
            Some((id, _)) if known.is_none() => {
                self.state_mut().others.insert(slot, *id);
            }
            None if text.len() <= LONGEST_NOTED => {
                let mut state = self.state_mut();
                state.nowhere.entry(text.into()).or_default()[style(bold, italic)] = true;
            }
            _ => {}
        }
        found
    }

    /// Family, bold and italic of a loaded font.
    pub fn face_info(&self, font: FontId) -> Option<(FamilyId, bool, bool)> {
        let f = self.get(font)?;
        Some((f.family, f.bold, f.italic))
    }

    /// The file and the style of a loaded font.
    pub fn origin(&self, font: FontId) -> Option<FontOrigin> {
        Some(self.get(font)?.origin.clone())
    }

    /// Units per em of the first font in `data`, if it is a font.
    pub fn units_per_em_of(data: &[u8]) -> Option<u32> {
        let font = Font::new(data.to_vec(), 0)?;
        Some(u32::from(font.metrics().units_per_em))
    }

    pub fn units_per_em(&self, font: FontId) -> Option<u32> {
        Some(self.get(font)?.units_per_em as u32)
    }

    /// The first of `chars` that the font has, with how far it moves the pen
    /// and how large it is: left, top, width and height, in font units.
    pub fn measure(&self, font: FontId, chars: &str) -> Option<(char, f32, [f32; 4])> {
        let font = self.get(font)?;
        let (metrics, map) = (font.font.glyph_metrics(), font.font.charmap());
        chars.chars().find_map(|c| {
            let glyph = map.map_unicode(c)?;
            let e = metrics.extents(glyph)?;
            let size = [e.x_bearing, e.y_bearing, e.width, e.height];
            Some((c, metrics.h_advance(glyph), size))
        })
    }

    /// The font as a file of its own in which its family has another name.
    pub fn renamed(&self, font: FontId, name: &str) -> Option<Vec<u8>> {
        let font = self.get(font)?;
        alone(font.origin.bytes.as_ref(), font.origin.index, name)
    }

    pub fn len(&self) -> usize {
        self.state().fonts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Outline of `glyph` scaled to `size`, unhinted, y down, origin on the
    /// baseline. Empty for an unknown font or glyph, or a glyph with no
    /// outline (a space).
    pub fn outline(&self, font: FontId, glyph: u32, size: f32) -> Vec<PathCmd> {
        self.get(font)
            .map(|f| f.outline(glyph, size))
            .unwrap_or_default()
    }

    pub(crate) fn get(&self, font: FontId) -> Option<Arc<LoadedFont>> {
        let i = usize::try_from(font.0).ok()?;
        self.state().fonts.get(i).cloned()
    }
}

impl State {
    /// The families that are there whatever the documents use.
    fn loaded_alone(&self) -> Vec<FamilyId> {
        let own = self.families.iter().enumerate();
        let own = own.filter(|(_, f)| f.installed.is_none() && !f.packed);
        own.map(|(i, _)| FamilyId(i as u32)).collect()
    }

    /// Their fonts.
    fn fonts_alone(&self) -> Vec<FontId> {
        let of = |f: &LoadedFont| &self.families[f.family.0 as usize];
        let all = self.fonts.iter().enumerate();
        let own = all.filter(|(_, f)| !f.origin.installed && !of(f).packed);
        own.map(|(i, _)| FontId(i as u32)).collect()
    }
}

/// Ascent and descent of a line in Word, in font units: measured with 37
/// fonts in Word itself.
fn line_extents(font: &Font) -> (f32, f32) {
    let metrics = font.metrics();
    let whole = |line: &LineBox| {
        let up = finite_or_zero(line.ascender.to_f32()).abs();
        let down = finite_or_zero(line.descender.to_f32()).abs();
        (up, down, finite_or_zero(line.line_gap.to_f32()))
    };
    let hhea = metrics.hhea_line.as_ref().map(whole);
    let typo = metrics.typo_line.as_ref().map(whole);
    // The room between two lines is above the letters.
    let (up, down) = match (metrics.win_line, typo) {
        (_, Some((up, down, gap))) if metrics.use_typo_metrics => (up + gap.max(0.0), down),
        (Some(win), _) => {
            let up = finite_or_zero(win.ascender.to_f32()).abs();
            let down = finite_or_zero(win.descender.to_f32()).abs();
            // What Windows calls the external leading.
            let gap = hhea.map_or(0.0, |(a, d, gap)| gap - (up + down - (a + d)));
            (up + gap.max(0.0), down)
        }
        _ => match hhea.or(typo) {
            Some((up, down, gap)) => (up + gap.max(0.0), down),
            None => (0.0, 0.0),
        },
    };
    let pages = font.tables().os2().ok();
    let pages = pages.and_then(|t| t.ul_code_page_range_1()).unwrap_or(0);
    // Japanese, Chinese and Korean fonts get room on both sides.
    if pages >> 17 & 0x1F != 0 && !metrics.use_typo_metrics {
        let win = metrics.win_line.map_or(up + down, |w| {
            w.ascender.to_f32().abs() + w.descender.to_f32().abs()
        });
        let more = (win * 0.15).floor();
        let up = up.min(win - down);
        return (up + more, down + more);
    }
    (up, down)
}

/// Of the heights Windows goes by, or the typographic ones where the font asks
/// for them.
fn share_above(font: &Font) -> f32 {
    let metrics = font.metrics();
    let size = |v: f32| finite_or_zero(v).abs();
    let whole = |l: &LineBox| (size(l.ascender.to_f32()), size(l.descender.to_f32()));
    let typo = metrics.typo_line.as_ref().map(whole);
    let win = metrics
        .win_line
        .map(|l| (size(l.ascender.to_f32()), size(l.descender.to_f32())));
    let own = typo.filter(|_| metrics.use_typo_metrics).or(win);
    let (up, down) = own
        .or_else(|| metrics.hhea_line.as_ref().map(whole))
        .unwrap_or((0.0, 0.0));
    if up + down > 0.0 {
        up / (up + down)
    } else {
        0.8
    }
}

fn finite_or_zero(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

/// Moves the edges of an outline outwards, `by` in all, as bold is made for
/// a family without one.
fn thicken(cmds: &mut [PathCmd], by: f32) {
    // Outer edges run the one way round in TrueType, the other in CFF. They
    // enclose more than the holes do.
    let mut area = 0.0;
    let (mut start, mut at) = (Point { x: 0.0, y: 0.0 }, Point { x: 0.0, y: 0.0 });
    for c in cmds.iter() {
        let to = match *c {
            PathCmd::MoveTo(p) => {
                (start, at) = (p, p);
                continue;
            }
            PathCmd::LineTo(p) | PathCmd::QuadTo(_, p) | PathCmd::CubicTo(_, _, p) => p,
            PathCmd::Close => start,
        };
        area += at.x * to.y - to.x * at.y;
        at = to;
    }
    let by = if area < 0.0 { -by } else { by };
    let mut from = 0;
    while from < cmds.len() {
        let end = cmds[from + 1..]
            .iter()
            .position(|c| matches!(c, PathCmd::MoveTo(_)));
        let end = end.map_or(cmds.len(), |n| from + 1 + n);
        thicken_contour(&mut cmds[from..end], by / 2.0);
        from = end;
    }
}

/// The points of a contour, each moved along the middle of the normals of
/// the edges beside it.
fn thicken_contour(cmds: &mut [PathCmd], by: f32) {
    let mut points: Vec<Point> = Vec::new();
    for c in cmds.iter() {
        match *c {
            PathCmd::MoveTo(p) | PathCmd::LineTo(p) => points.push(p),
            PathCmd::QuadTo(a, p) => points.extend([a, p]),
            PathCmd::CubicTo(a, b, p) => points.extend([a, b, p]),
            PathCmd::Close => {}
        }
    }
    let n = points.len();
    let same = |a: Point, b: Point| (a.x - b.x).abs() + (a.y - b.y).abs() < 1e-6;
    let direction = |a: Point, b: Point| {
        let (x, y) = (b.x - a.x, b.y - a.y);
        let long = (x * x + y * y).sqrt();
        (x / long, y / long)
    };
    let moved: Vec<Point> = (0..n)
        .map(|i| {
            let p = points[i];
            let before = (1..n)
                .map(|k| points[(i + n - k) % n])
                .find(|&q| !same(p, q));
            let after = (1..n).map(|k| points[(i + k) % n]).find(|&q| !same(p, q));
            let (Some(before), Some(after)) = (before, after) else {
                return p;
            };
            let (ax, ay) = direction(before, p);
            let (bx, by_) = direction(p, after);
            // Normals to the left of the way, y down.
            let (nx, ny) = (ay + by_, -(ax + bx));
            let long = (nx * nx + ny * ny).sqrt();
            if long < 0.1 {
                return p;
            }
            // Long enough that both edges move by `by`, but no spikes.
            let far = by * (2.0 / long).min(2.0) / long;
            Point {
                x: p.x + nx * far,
                y: p.y + ny * far,
            }
        })
        .collect();
    let mut moved = moved.into_iter();
    let mut next = |p: &mut Point| {
        if let Some(q) = moved.next() {
            *p = q;
        }
    };
    for c in cmds {
        match c {
            PathCmd::MoveTo(p) | PathCmd::LineTo(p) => next(p),
            PathCmd::QuadTo(a, p) => {
                next(a);
                next(p);
            }
            PathCmd::CubicTo(a, b, p) => {
                next(a);
                next(b);
                next(p);
            }
            PathCmd::Close => {}
        }
    }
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
