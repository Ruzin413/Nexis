//! The text of Devanagari glyphs from the rules of their font.
//!
//! Word writes one text for each glyph, whatever syllable the glyph is in,
//! and leaves vowel signs where they are drawn: copied text is wrong. The
//! font in the file is a part of an installed one with the same glyph
//! numbers. Read backwards, its rules for joining letters tell which letters
//! each glyph stands for, and the letters of a syllable can then be put into
//! the order in which they are written.

use std::collections::HashMap;

use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::TableProvider;
use skrifa::{FontRef, GlyphId, MetadataProvider, Tag};

use crate::view::TextPart;

/// Stands for the र् that is drawn above the end of a syllable. No file has
/// this character, nor the next one.
const REPH: char = '\u{FDD0}';
/// Stands for a [`SIGN_I`] that is where it is drawn.
const DRAWN_I: char = '\u{FDD1}';
const VIRAMA: char = '\u{94D}';
const RA: char = '\u{930}';
/// The vowel sign that is drawn before its syllable.
const SIGN_I: char = '\u{93F}';

const MAX_RULES: usize = 100_000;
const MAX_ROUNDS: usize = 8;

/// The letters of glyphs.
pub struct Spelling(HashMap<u32, String>);

/// Glyphs that become one glyph.
struct Rule {
    from: Vec<u16>,
    to: u16,
    /// Tags of the features that use it.
    kind: Kind,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Reph,
    /// Forms below the base, which the older rules give with the letters
    /// turned around.
    Below,
    Half,
    Other,
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(*data.get(at..)?.first_chunk()?))
}

fn offset(data: &[u8], at: usize) -> Option<&[u8]> {
    data.get(usize::from(u16_at(data, at)?)..)
}

/// `count` numbers from `at` on.
fn list(data: &[u8], at: usize, count: usize) -> Option<impl Iterator<Item = u16> + '_> {
    let bytes = data.get(at..at.checked_add(count * 2)?)?;
    let pairs = bytes.chunks(2);
    Some(pairs.map(|pair| u16::from_be_bytes([pair[0], pair[1]])))
}

fn coverage(data: &[u8]) -> Option<Vec<u16>> {
    let count = usize::from(u16_at(data, 2)?);
    if u16_at(data, 0)? == 1 {
        return Some(list(data, 4, count)?.collect());
    }
    let numbers: Vec<u16> = list(data, 4, count * 3)?.collect();
    let ranges = numbers.chunks(3).filter(|range| range[0] <= range[1]);
    let glyphs = ranges.flat_map(|range| range[0]..=range[1]);
    Some(glyphs.take(usize::from(u16::MAX)).collect())
}

/// Reads the rules of one subtable that make one glyph.
fn read_rules(data: &[u8], table: u16, kind: Kind, out: &mut Vec<Rule>) -> Option<()> {
    let format = u16_at(data, 0)?;
    let mut add = |from: Vec<u16>, to: u16| {
        if out.len() < MAX_RULES {
            out.push(Rule { from, to, kind });
        }
    };
    match (table, format) {
        (1, 1) => {
            let delta = u16_at(data, 4)?;
            for glyph in coverage(offset(data, 2)?)? {
                add(vec![glyph], glyph.wrapping_add(delta));
            }
        }
        (1, 2) => {
            let to = list(data, 6, usize::from(u16_at(data, 4)?))?;
            for (glyph, to) in coverage(offset(data, 2)?)?.into_iter().zip(to) {
                add(vec![glyph], to);
            }
        }
        (3, 1) => {
            for (index, glyph) in coverage(offset(data, 2)?)?.into_iter().enumerate() {
                let set = offset(data, 6 + index * 2)?;
                for to in list(set, 2, usize::from(u16_at(set, 0)?))? {
                    add(vec![glyph], to);
                }
            }
        }
        (4, 1) => {
            for (index, first) in coverage(offset(data, 2)?)?.into_iter().enumerate() {
                let set = offset(data, 6 + index * 2)?;
                for index in 0..usize::from(u16_at(set, 0)?) {
                    let joined = offset(set, 2 + index * 2)?;
                    let rest = usize::from(u16_at(joined, 2)?).saturating_sub(1);
                    let mut from = vec![first];
                    from.extend(list(joined, 4, rest.min(16))?);
                    add(from, u16_at(joined, 0)?);
                }
            }
        }
        (7, 1) => {
            let at = u32::from(u16_at(data, 4)?) << 16 | u32::from(u16_at(data, 6)?);
            let table = u16_at(data, 2)?;
            if table != 7 {
                return read_rules(data.get(at as usize..)?, table, kind, out);
            }
        }
        _ => {}
    }
    Some(())
}

fn rules(data: &[u8]) -> Option<Vec<Rule>> {
    let features = offset(data, 6)?;
    let lookups = offset(data, 8)?;
    let mut kinds: HashMap<u16, Kind> = HashMap::new();
    for index in 0..usize::from(u16_at(features, 0)?) {
        let record = 2 + index * 6;
        let kind = match features.get(record..record + 4)? {
            b"rphf" => Kind::Reph,
            b"blwf" | b"vatu" | b"rkrf" => Kind::Below,
            b"half" => Kind::Half,
            _ => continue,
        };
        let feature = offset(features, record + 4)?;
        for lookup in list(feature, 4, usize::from(u16_at(feature, 2)?))? {
            kinds.entry(lookup).or_insert(kind);
        }
    }
    let mut out = Vec::new();
    for index in 0..u16_at(lookups, 0)? {
        let lookup = offset(lookups, 2 + usize::from(index) * 2)?;
        let kind = kinds.get(&index).copied().unwrap_or(Kind::Other);
        for table in 0..usize::from(u16_at(lookup, 4)?) {
            // A damaged table is no reason to leave out the others.
            let data = offset(lookup, 6 + table * 2);
            data.and_then(|data| read_rules(data, u16_at(lookup, 0)?, kind, &mut out));
        }
    }
    Some(out)
}

/// How a glyph is drawn: the kinds of its lines, and their points.
#[derive(Default)]
struct Shape {
    kinds: Vec<u8>,
    points: Vec<f32>,
}

impl Shape {
    fn add(&mut self, kind: u8, points: &[f32]) {
        self.kinds.push(kind);
        self.points.extend(points);
    }

    /// The largest distance between points of the two.
    fn distance(&self, other: &Shape) -> f32 {
        let pairs = self.points.iter().zip(&other.points);
        pairs.map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
    }
}

impl OutlinePen for Shape {
    fn move_to(&mut self, x: f32, y: f32) {
        self.add(0, &[x, y]);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.add(1, &[x, y]);
    }

    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        self.add(2, &[a, b, x, y]);
    }

    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        self.add(3, &[a, b, c, d, x, y]);
    }

    fn close(&mut self) {
        self.add(4, &[]);
    }
}

/// The shape of a glyph in a square of 1000 units. Simple ones, such as a bar,
/// may be anything.
fn shape(font: &FontRef, glyph: u32) -> Option<Shape> {
    let mut out = Shape::default();
    let outline = font.outline_glyphs().get(GlyphId::new(glyph))?;
    let settings = DrawSettings::unhinted(Size::new(1000.0), LocationRef::default());
    outline.draw(settings, &mut out).ok()?;
    (out.kinds.len() > 6).then_some(out)
}

/// The texts of the glyphs of `part` that look as those of `whole`, whose
/// texts are known.
fn by_shape(part: &FontRef, whole: &FontRef, texts: &HashMap<u32, String>) -> HashMap<u32, String> {
    /// Versions of a font move a few points by a few units.
    const NEAR: f32 = 12.0;
    let mut known: HashMap<Vec<u8>, Vec<(Shape, u32, &str)>> = HashMap::new();
    for (glyph, text) in texts {
        if let Some(shape) = shape(whole, *glyph) {
            let own = known.entry(shape.kinds.clone()).or_default();
            own.push((shape, *glyph, text));
        }
    }
    let count = part.maxp().map_or(0, |maxp| maxp.num_glyphs());
    let mut out = HashMap::new();
    // How much larger the numbers are in the installed font.
    let mut further = 0;
    for glyph in 0..u32::from(count) {
        let Some(own) = shape(part, glyph) else {
            continue;
        };
        let like = known.get(&own.kinds).into_iter().flatten();
        let like = like.map(|(shape, number, text)| (shape.distance(&own), *number, *text));
        // Some letters look alike, such as स्ठ and स्थ in Nirmala: of those the
        // one at the same place in the font.
        let like = like.filter(|like| like.0 < NEAR);
        let place = i64::from(glyph) + further;
        let best = like.min_by(|a, b| {
            let far = |number: u32| ((i64::from(number) - place).abs(), number);
            a.0.total_cmp(&b.0).then_with(|| far(a.1).cmp(&far(b.1)))
        });
        if let Some((_, number, text)) = best {
            further = i64::from(number) - i64::from(glyph);
            out.insert(glyph, text.to_owned());
        }
    }
    out
}

impl Spelling {
    /// Reads the rules of `whole`, the installed font of the same name as the
    /// one in the file.
    pub fn load(part: &FontRef, whole: &FontRef) -> Option<Self> {
        let same = |font: &FontRef| {
            let head = font.head().ok()?;
            let glyphs = font.maxp().ok()?.num_glyphs();
            let times = (head.created(), head.modified());
            Some((head.font_revision(), head.units_per_em(), times, glyphs))
        };
        let is_same = same(part)? == same(whole)?;
        let rules = rules(whole.table_data(Tag::new(b"GSUB"))?.as_bytes())?;
        let mut texts: HashMap<u32, String> = HashMap::new();
        let mut letters: Vec<(u32, u32)> = whole
            .charmap()
            .mappings()
            .map(|(c, glyph)| (c, glyph.to_u32()))
            .collect();
        letters.sort_unstable();
        for (c, glyph) in letters {
            if let Some(c) = char::from_u32(c) {
                texts.entry(glyph).or_insert_with(|| c.into());
            }
        }
        for _ in 0..MAX_ROUNDS {
            let before = texts.len();
            for rule in &rules {
                let to = u32::from(rule.to);
                if texts.contains_key(&to) {
                    continue;
                }
                let mut text = String::new();
                let known = rule.from.iter().all(|glyph| {
                    let known = texts.get(&u32::from(*glyph));
                    known.inspect(|known| text.push_str(known)).is_some()
                });
                if !known || text.len() > 64 {
                    continue;
                }
                if text == "\u{930}\u{94D}" {
                    match rule.kind {
                        Kind::Reph => text = REPH.into(),
                        Kind::Below => text = "\u{94D}\u{930}".into(),
                        // Not to be drawn above the syllable.
                        Kind::Half => text.push('\u{200D}'),
                        Kind::Other => {}
                    }
                }
                texts.insert(to, text);
            }
            if texts.len() == before {
                break;
            }
        }
        texts.retain(|_, text| text.chars().any(|c| is_devanagari(c) || c == REPH));
        for text in texts.values_mut() {
            *text = text.replace(SIGN_I, &DRAWN_I.to_string());
        }
        // Another version of the font has other numbers, but the same shapes.
        if !is_same {
            texts = by_shape(part, whole, &texts);
        }
        (!texts.is_empty()).then_some(Self(texts))
    }

    /// The letters of a glyph, in the order in which they are drawn.
    pub fn get(&self, glyph: u32) -> Option<&str> {
        self.0.get(&glyph).map(String::as_str)
    }
}

pub fn is_devanagari(c: char) -> bool {
    matches!(c, '\u{900}'..='\u{97F}')
}

fn is_base(c: char) -> bool {
    matches!(c, '\u{904}'..='\u{939}' | '\u{958}'..='\u{961}' | '\u{972}'..='\u{97F}')
}

fn is_sign(c: char) -> bool {
    matches!(c, '\u{900}'..='\u{903}' | '\u{93A}'..='\u{93C}' | '\u{93E}'..='\u{94F}'
        | '\u{951}'..='\u{957}' | '\u{962}' | '\u{963}' | REPH)
        && c != SIGN_I
}

fn is_joiner(c: char) -> bool {
    matches!(c, '\u{200C}' | '\u{200D}')
}

/// The end of the syllable at the start of `letters`, which are in the order
/// in which they are drawn, and where its signs start.
fn syllable(letters: &[char]) -> Option<(usize, usize)> {
    let get = |at: usize| letters.get(at).copied().unwrap_or(' ');
    let mut at = usize::from(get(0) == DRAWN_I);
    loop {
        if !is_base(get(at)) {
            return None;
        }
        at += 1;
        if get(at) == '\u{93C}' {
            at += 1;
        }
        let mut next = at;
        while get(next) == VIRAMA || is_joiner(get(next)) {
            next += 1;
        }
        if next == at {
            break;
        }
        at = next;
        if !is_base(get(at)) {
            break;
        }
    }
    let signs = at;
    while is_sign(get(at)) {
        at += 1;
    }
    Some((signs, at))
}

/// Puts the letters of each syllable into the order in which they are
/// written.
pub fn reorder(parts: &mut [TextPart]) {
    let is_marked = |part: &TextPart| part.run.text.contains([REPH, DRAWN_I]);
    // A syllable may go over several parts that follow one another.
    let goes_on = |a: &TextPart, b: &TextPart| {
        let (Some(last), Some(first)) = (a.run.glyphs.last(), b.run.glyphs.first()) else {
            return true;
        };
        let size = a.run.size.max(b.run.size);
        let gap = first.start[0] - last.end[0];
        (last.end[1] - first.start[1]).abs() < size * 0.6 && (-size..size * 0.15).contains(&gap)
    };
    for group in parts.chunk_by_mut(goes_on) {
        if group.iter().any(is_marked) {
            reorder_group(group);
        }
    }
}

fn reorder_group(parts: &mut [TextPart]) {
    let mut letters = Vec::new();
    let mut owners = Vec::new();
    let mut count = 0;
    for part in parts.iter() {
        for glyph in &part.run.glyphs {
            for c in part.run.text[glyph.text.clone()].chars() {
                letters.push(c);
                owners.push(count);
            }
            count += 1;
        }
    }
    // The text of each glyph.
    let mut texts = vec![String::new(); count];
    let mut at = 0;
    while at < letters.len() {
        let rest = &letters[at..];
        // Reading goes on at a glyph, not inside one.
        let found = syllable(rest).filter(|(_, end)| {
            rest[..*end].iter().any(|c| matches!(*c, REPH | DRAWN_I))
                && owners.get(at + end) != Some(&owners[at + end - 1])
                && (at == 0 || owners[at - 1] != owners[at])
        });
        let text = &mut texts[owners[at]];
        let Some((signs, end)) = found else {
            match letters[at] {
                REPH => text.extend([RA, VIRAMA]),
                DRAWN_I => text.push(SIGN_I),
                c => text.push(c),
            }
            at += 1;
            continue;
        };
        let start = usize::from(rest[0] == DRAWN_I);
        if rest[signs..end].contains(&REPH) {
            text.extend([RA, VIRAMA]);
        }
        text.extend(&rest[start..signs]);
        if start > 0 {
            text.push(SIGN_I);
        }
        text.extend(rest[signs..end].iter().filter(|c| **c != REPH));
        at += end;
    }
    let mut texts = texts.into_iter();
    for part in parts {
        part.run.text.clear();
        for (glyph, text) in part.run.glyphs.iter_mut().zip(&mut texts) {
            let from = part.run.text.len();
            part.run.text.push_str(&text);
            glyph.text = from..part.run.text.len();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    use crate::glyphs::FontRequest;
    use crate::text::{TextGlyph, TextRun};

    /// The texts of glyphs after ordering, each glyph as a part of its own.
    fn reordered(glyphs: &[&str]) -> Vec<String> {
        let part = |(index, glyph): (usize, &&str)| {
            let text = glyph.replace('ि', "\u{FDD1}");
            let x = index as f64 * 5.0;
            TextPart {
                run: TextRun {
                    glyphs: vec![TextGlyph {
                        text: 0..text.len(),
                        start: [x, 0.0],
                        end: [x + 5.0, 0.0],
                    }],
                    text,
                    font: "".into(),
                    size: 10.0,
                    invisible: false,
                },
                font: Arc::new(FontRequest {
                    family: String::new(),
                    bold: false,
                    italic: false,
                    serif: false,
                    monospace: false,
                    base_font: String::new(),
                }),
                made_bold: false,
                made_italic: false,
                color: [0; 3],
                mark: None,
                is_artifact: false,
            }
        };
        let mut parts: Vec<TextPart> = glyphs.iter().enumerate().map(part).collect();
        reorder(&mut parts);
        parts.into_iter().map(|part| part.run.text).collect()
    }

    #[test]
    fn syllables_are_written_in_their_order() {
        for (drawn, written) in [
            (&["ि", "त", "नी"][..], "तिनी"),
            (&["व्", "य", "ि", "क्", "त"], "व्यक्ति"),
            (&["का", "य", "\u{FDD0}", "क्र", "म"], "कार्यक्रम"),
            (&["ि", "क", "\u{FDD0}", "a"], "र्किa"),
            (&["फे", "ि", "र", "न्"], "फेरिन्"),
            (&["व", "र्\u{200D}", "य"], "वर्\u{200D}य"),
            (&["प", "्र", "ि", "त", " ", "ि"], "प्रति ि"),
            (&["सू", "य\u{FDD0}ं"], "सूर्यं"),
        ] {
            assert_eq!(reordered(drawn).concat(), written, "{drawn:?}");
        }
        let parts = reordered(&["a", "ि", "त", "b"]);
        assert_eq!(parts, ["a", "ति", "", "b"]);
    }

    #[test]
    fn glyphs_of_another_version_are_known_by_their_shapes() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/fonts/NotoSansDevanagari-Regular.ttf"
        );
        let data = std::fs::read(path).unwrap();
        let font = FontRef::new(&data).unwrap();
        let known = Spelling::load(&font, &font).unwrap();
        let found = by_shape(&font, &font, &known.0);
        assert!(found.len() * 10 > known.0.len() * 8, "{}", found.len());
        // Those that look alike are told apart by their places.
        assert!(found.iter().all(|(glyph, text)| known.0[glyph] == *text));
        let glyph = |c: char| font.charmap().map(c).unwrap().to_u32();
        for c in "अधिकारहरूनेपाल".chars().filter(|c| is_base(*c)) {
            assert_eq!(found[&glyph(c)], c.to_string());
        }
        assert_eq!(found[&glyph(SIGN_I)], DRAWN_I.to_string());
    }

    #[test]
    fn damaged_rules_are_left_out() {
        // One lookup of ligatures whose table ends too early.
        let data = [
            0, 1, 0, 0, 0, 0, 0, 10, 0, 12, 0, 0, 0, 1, 0, 4, 0, 4, 0, 0, 0, 1, 0, 8, 0, 1, 0, 6,
        ];
        assert_eq!(rules(&data).map(|rules| rules.len()), Some(0));
        for end in 0..data.len() {
            rules(&data[..end]);
        }
    }
}
