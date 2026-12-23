//! What the codes of a font stand for and how wide they are.

use std::borrow::Cow;
use std::sync::Arc;

use crate::cmap::{CodeMap, RangeMap, ToUnicode};
use crate::document::Document;
use crate::encoding::{Encoding, glyph_text, standard_width, tex_text};
use crate::object::{Dict, Object};

/// CMaps are far smaller than this.
const MAX_CMAP: usize = 16 << 20;

pub struct Font {
    pub name: Arc<str>,
    /// Text runs downwards.
    pub vertical: bool,
    /// Size of a width unit in text space.
    unit: f64,
    kind: Kind,
}

enum Kind {
    /// One-byte codes: text and width of each.
    Simple(Vec<(String, f64)>),
    Composite(Box<Composite>),
}

struct Composite {
    codes: CodeMap,
    /// The codes are UTF-16.
    unicode: bool,
    to_unicode: Option<ToUnicode>,
    widths: RangeMap<f64>,
    default_width: f64,
}

/// One glyph of a shown string.
pub struct Shown {
    pub code: u32,
    /// The character number in a composite font, else the code.
    pub cid: u32,
    /// Advance for a font size of 1.
    pub advance: f64,
    /// Word spacing applies.
    pub is_space: bool,
}

const UNKNOWN: &str = "\u{FFFD}";

impl Font {
    /// Reads a font. `budget` is the number of bytes that may still be
    /// decoded.
    pub fn load(document: &Document, dict: &Dict, budget: &mut usize) -> Self {
        let get = |dict: &Dict, key: &str| document.lookup(dict, key).unwrap_or(Object::Null);
        let mut decode = |object: Object| -> Option<Vec<u8>> {
            let limit = (*budget).min(MAX_CMAP);
            let data = document.decode_data(object.as_stream()?, limit, 0).ok()?;
            *budget -= data.len();
            Some(data)
        };
        let name = match get(dict, "BaseFont")
            .as_name()
            .or(get(dict, "Name").as_name())
        {
            Some(name) => String::from_utf8_lossy(name).into_owned(),
            None => String::new(),
        };
        let subtype = get(dict, "Subtype");
        let to_unicode = decode(get(dict, "ToUnicode")).map(|data| ToUnicode::parse(&data));

        if subtype.is_name("Type0") {
            let encoding = get(dict, "Encoding");
            let encoding_name = match &encoding {
                Object::Name(name) => String::from_utf8_lossy(name).into_owned(),
                other => match other.as_dict().map(|dict| get(dict, "CMapName")) {
                    Some(Object::Name(name)) => String::from_utf8_lossy(&name).into_owned(),
                    _ => String::new(),
                },
            };
            let vertical = encoding_name.ends_with("-V");
            let codes =
                decode(encoding).map_or_else(CodeMap::identity, |cmap| CodeMap::parse(&cmap));
            let descendant = match get(dict, "DescendantFonts") {
                Object::Array(fonts) => fonts
                    .first()
                    .and_then(|font| document.resolve(font).ok())
                    .unwrap_or(Object::Null),
                other => other,
            };
            let empty = Dict::default();
            let descendant = descendant.as_dict().unwrap_or(&empty);
            let (widths, default_width) = if vertical {
                let default = document.numbers_of(&get(descendant, "DW2"), 2);
                (RangeMap::default(), default.map_or(-1000.0, |dw2| dw2[1]))
            } else {
                let default = get(descendant, "DW").as_number();
                (
                    cid_widths(document, &get(descendant, "W")),
                    default.unwrap_or(1000.0),
                )
            };
            return Self {
                name: name.into(),
                vertical,
                unit: 0.001,
                kind: Kind::Composite(Box::new(Composite {
                    codes,
                    unicode: encoding_name.contains("UCS2") || encoding_name.contains("UTF16"),
                    to_unicode,
                    widths,
                    default_width,
                })),
            };
        }

        let mut unit = 0.001;
        if subtype.is_name("Type3") {
            let matrix = document.numbers_of(&get(dict, "FontMatrix"), 6);
            unit = matrix.map_or(unit, |matrix| matrix[0]);
        }
        let encoding = SimpleEncoding::load(document, dict);
        let texts = encoding.texts(&name, subtype.is_name("TrueType"));
        let first = get(dict, "FirstChar").as_int().unwrap_or(0);
        let widths = get(dict, "Widths");
        let widths = widths.as_array().unwrap_or_default();
        let descriptor = get(dict, "FontDescriptor");
        let missing = descriptor
            .as_dict()
            .and_then(|descriptor| get(descriptor, "MissingWidth").as_number());
        let glyphs = texts.into_iter().zip(0u8..=255).map(|(text, code)| {
            let width = i64::from(code)
                .checked_sub(first)
                .and_then(|index| widths.get(usize::try_from(index).ok()?))
                .and_then(|width| document.resolve(width).ok()?.as_number());
            let standard = || {
                let c = text.as_deref()?.chars().next()?;
                standard_width(&name, c).map(f64::from)
            };
            let width = width.or(missing).or_else(standard).unwrap_or(500.0);
            let mapped = to_unicode.as_ref().and_then(|map| map.get(code.into()));
            let text = mapped.or(text).unwrap_or_else(|| UNKNOWN.into());
            (text, width)
        });
        Self {
            kind: Kind::Simple(glyphs.collect()),
            name: name.into(),
            vertical: false,
            unit,
        }
    }

    /// Takes the next glyph off a shown string, which must not be empty.
    pub fn next(&self, bytes: &mut &[u8]) -> Shown {
        match &self.kind {
            Kind::Simple(glyphs) => {
                let code = bytes[0];
                *bytes = &bytes[1..];
                Shown {
                    code: code.into(),
                    cid: code.into(),
                    advance: glyphs[usize::from(code)].1 * self.unit,
                    is_space: code == b' ',
                }
            }
            Kind::Composite(font) => {
                let (code, length) = font.codes.next(bytes);
                let cid = font.codes.cid(code);
                let width = font.widths.get(cid);
                let width = width.map_or(font.default_width, |(_, width)| *width);
                Shown {
                    code,
                    cid,
                    advance: width * self.unit,
                    is_space: length == 1 && code == u32::from(b' '),
                }
            }
        }
    }

    /// What a code stands for, U+FFFD if the file does not say.
    pub fn text(&self, code: u32) -> Cow<'_, str> {
        let text = match &self.kind {
            Kind::Simple(glyphs) => {
                let glyph = glyphs.get(code as usize);
                return glyph.map_or(UNKNOWN, |(text, _)| text).into();
            }
            Kind::Composite(font) => {
                let own = || char::from_u32(code).filter(|_| font.unicode);
                let mapped = font.to_unicode.as_ref().and_then(|map| map.get(code));
                mapped.or_else(|| own().map(String::from))
            }
        };
        text.map_or(UNKNOWN.into(), Cow::from)
    }
}

/// The `/Encoding` of a simple font.
#[derive(Default)]
pub struct SimpleEncoding {
    /// `None` when the file does not name one.
    pub base: Option<Encoding>,
    /// Glyph names that replace those of the base, in file order.
    pub names: Vec<(u8, Vec<u8>)>,
}

impl SimpleEncoding {
    pub fn load(document: &Document, dict: &Dict) -> Self {
        let encoding = document.lookup(dict, "Encoding").unwrap_or(Object::Null);
        let Object::Dict(dict) = &encoding else {
            return Self {
                base: encoding.as_name().and_then(Encoding::named),
                names: Vec::new(),
            };
        };
        let base = document.lookup(dict, "BaseEncoding");
        let base = base.unwrap_or(Object::Null);
        let differences = document.lookup(dict, "Differences");
        let differences = differences.unwrap_or(Object::Null);
        let mut names = Vec::new();
        let mut code = 0i64;
        for item in differences.as_array().unwrap_or_default() {
            match item {
                Object::Int(first) => code = *first,
                Object::Name(name) => {
                    if let Ok(code) = u8::try_from(code) {
                        names.push((code, name.clone()));
                    }
                    code = code.saturating_add(1);
                }
                _ => {}
            }
        }
        Self {
            base: base.as_name().and_then(Encoding::named),
            names,
        }
    }

    /// The characters of codes 0 to 255.
    pub fn texts(&self, name: &str, true_type: bool) -> Vec<Option<String>> {
        let font = name.to_string();
        let base = self.base.unwrap_or(if name.contains("ZapfDingbats") {
            Encoding::ZapfDingbats
        } else if name.ends_with("Symbol") || name.ends_with("SymbolMT") {
            Encoding::Symbol
        } else if true_type {
            Encoding::WinAnsi
        } else {
            Encoding::Standard
        });
        let table = base.table().into_iter();
        let mut texts: Vec<Option<String>> = table.map(|c| c.map(String::from)).collect();
        if self.base.is_none() {
            for (text, code) in texts.iter_mut().zip(0u8..=255) {
                if let Some(own) = tex_text(name, code) {
                    *text = Some(own.into());
                }
            }
        }
        for (code, name) in &self.names {
            // A name that says nothing is no reason to forget what is known.
            let own = glyph_text(name);
            let text = &mut texts[usize::from(*code)];
            *text = own.or_else(|| tex_text(&font, *code).map(String::from));
        }
        texts
    }
}

/// Reads `/W`: `first [w w ...]` or `first last w`.
fn cid_widths(document: &Document, object: &Object) -> RangeMap<f64> {
    let mut widths = RangeMap::default();
    let mut items = object.as_array().unwrap_or_default().iter();
    let cid = |object: &Object| u32::try_from(object.as_int()?).ok();
    while let (Some(first), Some(second)) = (items.next(), items.next()) {
        let second = match second {
            Object::Reference(_) => &document.resolve(second).unwrap_or(Object::Null),
            other => other,
        };
        let first = cid(first);
        if let Object::Array(list) = second {
            for (index, width) in (0..).zip(list) {
                if let (Some(first), Some(width)) = (first, width.as_number()) {
                    widths.insert(first.saturating_add(index), width);
                }
            }
        } else if let (Some(first), Some(last), Some(width)) =
            (first, cid(second), items.next().and_then(Object::as_number))
        {
            widths.insert_range(first, last, width);
        }
    }
    widths.finish();
    widths
}
