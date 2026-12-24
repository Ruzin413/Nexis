//! From a paragraph of the model to styled runs for the shaper, and the
//! colours and lines painted with them.

use std::collections::HashMap;

use ed_model::doc::{
    Anchor, CharFormat, Doc, Inline, NOTE_NUMBER, NoteId, OBJECT, PageField, PageNumbers,
    ParaFormat, Paragraph, Underline, VerticalAlign, format_number,
};
use ed_text::{FontMatch, ObjectBox, RunStyle, Shaper, StyledRun};

use super::look::Under;
use super::objects::object_box;
use super::review::{Markup, NoteLabels};
use super::signs::{self, SYMBOL, has_signs, is_sign_font};
use super::underline::UnderlineLook;

/// Points to pixels at 96 per inch.
pub(crate) const PX_PER_PT: f32 = 96.0 / 72.0;
/// Twips (1/20 pt) to pixels.
pub(crate) fn twips(t: i32) -> f32 {
    t as f32 * PX_PER_PT / 20.0
}
/// Half-points to pixels.
pub(crate) fn half_points(h: u32) -> f32 {
    h as f32 * PX_PER_PT / 2.0
}
/// English Metric Units to pixels.
pub(crate) fn emu(e: i64) -> f32 {
    e as f32 / 9525.0
}

/// What an object character shows.
#[derive(Clone, Debug, PartialEq)]
pub enum ObjectKind {
    /// Key into the document's media.
    Image(String),
    /// Content kept whole: a grey box with this label.
    Opaque(String),
    /// Text that is not in the document, such as a page number, drawn in
    /// the run's format.
    Text(ed_text::ShapedText),
    /// Takes no room and is not shown: where a comment or bookmark is, or
    /// text that the chosen view of the changes leaves out.
    Marker,
    /// A picture, chart or shape, drawn after the text.
    Drawing,
    Equation(std::sync::Arc<super::equation::EquationBox>),
}

/// How a run is painted, beside the [`RunStyle`] it was shaped with.
#[derive(Clone, Debug, PartialEq)]
pub struct Paint {
    /// 0xRRGGBB
    pub color: u32,
    pub underline: bool,
    pub double_underline: bool,
    /// Only with [`Self::underline`].
    pub underline_look: UnderlineLook,
    pub strike: bool,
    pub double_strike: bool,
    pub highlight: Option<u32>,
    /// Baseline shift upwards, for superscript and subscript.
    pub raise: f32,
    pub look: Option<std::sync::Arc<ed_model::slides::LetterLook>>,
    pub object: Option<ObjectKind>,
    pub changed: Option<Changed>,
}

/// A tracked change of a run.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Changed {
    /// The colour of who inserted it.
    Inserted(u32),
    Deleted(u32),
    /// Only its formatting changed, or changes only have a bar.
    Formatted,
    /// Its formatting would change if a proposal were accepted.
    Reformed,
}

impl Changed {
    pub fn color(self) -> Option<u32> {
        match self {
            Changed::Inserted(c) | Changed::Deleted(c) => Some(c),
            Changed::Formatted | Changed::Reformed => None,
        }
    }

    /// Whether it is no change yet, only proposed.
    pub fn is_proposed(self) -> bool {
        self == Changed::Reformed || self.color() == Some(super::proposals::PROPOSED)
    }
}

/// What fields and notes in a paragraph show.
pub(crate) struct Shown<'a> {
    /// Page number and page count.
    pub page: (usize, usize),
    pub numbers: PageNumbers,
    pub notes: &'a NoteLabels,
    /// The note the paragraph is in.
    pub note: Option<NoteId>,
    pub markup: &'a Markup,
    /// The colour of text without one of its own.
    pub ink: Option<u32>,
}

/// A page's number as its section writes it.
pub(crate) fn page_label(number: usize, look: PageNumbers) -> String {
    format_number(u32::try_from(number).unwrap_or(u32::MAX), &look.format())
}

/// Fonts asked for and how they were matched, kept per document.
#[derive(Default)]
pub struct FontCache {
    matches: HashMap<String, FontMatch>,
    pub(crate) equations: super::equation::Equations,
}

impl FontCache {
    pub fn get<S: Shaper>(&mut self, shaper: &S, name: &str) -> FontMatch {
        *self
            .matches
            .entry(name.to_string())
            .or_insert_with(|| shaper.match_font(name))
    }

    /// Whether a font has the letters of Devanagari itself.
    pub fn has_devanagari<S: Shaper>(&mut self, shaper: &S, name: &str) -> bool {
        const KNOWN: [&str; 8] = [
            "devanagari",
            "nirmala",
            "mangal",
            "kalimati",
            "kokila",
            "aparajita",
            "utsaah",
            "sanskrit",
        ];
        let lower = name.to_lowercase();
        if KNOWN.iter().any(|known| lower.contains(known)) {
            return true;
        }
        let found = self.get(shaper, name);
        // Letters that a font lacks come from the one that stands in for all.
        let drawn_in = |family| {
            let mut style = RunStyle::new(10.0);
            style.family = family;
            let len = "क".len();
            let shaped = shaper.shape_runs("क", &[StyledRun { len, style }]);
            shaped.runs.first().map(|run| run.font)
        };
        !found.substituted && drawn_in(found.family) != drawn_in(ed_text::FamilyId::DEFAULT)
    }

    /// Names of fonts that were drawn with a stand-in, sorted. Those with
    /// a stand-in of the same widths, symbol fonts, which hold bullets drawn
    /// from Unicode instead, and empty names do not count.
    pub fn substituted(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .matches
            .iter()
            .filter(|(_, m)| m.substituted && !m.metric_compatible)
            .filter(|(n, _)| !n.trim().is_empty() && !is_sign_font(n))
            .map(|(n, _)| n.clone())
            .collect();
        v.sort();
        v
    }

    pub fn clear(&mut self) {
        self.matches.clear();
        self.equations.clear();
    }
}

pub fn is_devanagari(c: char) -> bool {
    matches!(c, '\u{0900}'..='\u{097F}' | '\u{A8E0}'..='\u{A8FF}' | '\u{1CD0}'..='\u{1CFF}')
}

/// Characters that take the complex-script properties, as Office gives them
/// to Devanagari. Spaces, digits and signs do not, not even between two such
/// words; what joins letters goes with what precedes it.
pub fn is_complex(c: char, previous: bool) -> bool {
    is_devanagari(c) || previous && matches!(c, '\u{300}'..='\u{36F}' | '\u{200C}' | '\u{200D}')
}

/// `f`, where it says no more than the document's defaults, as the table's
/// style has it: defaults are below table styles, all others above.
macro_rules! from_table {
    ($f:ident, $direct:ident, $defaults:expr, $under:expr, $($field:ident)*) => {$(
        if $under.$field.is_some()
            && $direct.$field.is_none()
            && $f.$field == $defaults.$field
        {
            $f.$field = $under.$field.clone();
        }
    )*};
}

fn resolve_char(
    doc: &Doc,
    para: &ParaFormat,
    direct: &CharFormat,
    under: Option<&Under>,
) -> CharFormat {
    let mut f = doc.resolve_char(para, direct);
    if let Some(u) = under {
        from_table!(f, direct, doc.defaults.chars, u.chars,
            bold bold_cs italic italic_cs color size size_cs font font_cs);
    }
    f
}

pub(crate) fn resolve_para(doc: &Doc, direct: &ParaFormat, under: Option<&Under>) -> ParaFormat {
    let mut f = doc.resolve_para(direct);
    if let Some(u) = under {
        from_table!(f, direct, doc.defaults.para, u.para,
            align space_before space_after line_spacing);
    }
    f
}

/// The runs of a paragraph, with one [`Paint`] per run.
pub(crate) struct Runs {
    pub runs: Vec<StyledRun>,
    pub paints: Vec<Paint>,
    /// Style of the paragraph mark: for an empty paragraph, its list
    /// label and the cursor height.
    pub mark: (RunStyle, Paint),
}

const NO_ROOM: ObjectBox = ObjectBox {
    width: 0.0,
    ascent: 0.0,
    descent: 0.0,
};

/// Builds the runs of `para`. `max_width` limits pictures.
pub(crate) fn build<S: Shaper>(
    doc: &Doc,
    shaper: &S,
    fonts: &mut FontCache,
    para: &Paragraph,
    max_width: f32,
    shown: &Shown,
    under: Option<&Under>,
) -> Runs {
    let text = &para.text.text;
    let para_format = shown.markup.para_format(&para.format);
    let mut runs: Vec<StyledRun> = Vec::new();
    let mut paints: Vec<Paint> = Vec::new();
    let mut push = |len: usize, style: RunStyle, paint: Paint| {
        if len == 0 {
            return;
        }
        if let (Some(last), Some(lp)) = (runs.last_mut(), paints.last())
            && last.style == style
            && *lp == paint
            && style.object.is_none()
        {
            last.len += len;
            return;
        }
        runs.push(StyledRun { len, style });
        paints.push(paint);
    };
    let mut at = 0;
    let mut object = 0;
    let mut complex = false;
    for span in &para.text.spans {
        let end = (at + span.len).min(text.len());
        let format = shown.markup.format(&span.format);
        let resolved = resolve_char(doc, para_format, format, under);
        let eff = doc.effective_char(&resolved);
        let (latin, mut latin_paint) = style_of(shaper, fonts, &eff, false);
        let (cs, mut cs_paint) = style_of(shaper, fonts, &eff, true);
        latin_paint.changed = shown.markup.changed(&span.format);
        cs_paint.changed = latin_paint.changed;
        if let Some(ink) = shown
            .ink
            .filter(|_| eff.color.is_none() && eff.link.is_none())
        {
            (latin_paint.color, cs_paint.color) = (ink, ink);
        }
        if shown.markup.hides(&span.format) {
            let nothing = ObjectBox {
                width: 0.0,
                ascent: 0.0,
                descent: 0.0,
            };
            let style = RunStyle {
                object: Some(nothing),
                ..latin
            };
            let paint = Paint {
                object: Some(ObjectKind::Marker),
                highlight: None,
                ..latin_paint.clone()
            };
            push(end - at, style, paint);
            object += text[at..end].matches(OBJECT).count();
            at = end;
            continue;
        }
        let words_in = |(shown, style): (String, RunStyle)| {
            let len = shown.len();
            let shaped = shaper.shape_runs(&shown, &[StyledRun { len, style }]);
            let bx = ObjectBox {
                width: shaped.width,
                ascent: shaped.ascent,
                descent: shaped.descent,
            };
            (bx, ObjectKind::Text(shaped))
        };
        let words = |shown: &str| words_in((shown.to_string(), latin));
        let mut piece_start = at;
        let mut piece_complex = None;
        for (i, c) in text[at..end].char_indices() {
            let i = at + i;
            if c == OBJECT {
                if let Some(pc) = piece_complex.take() {
                    let (s, p) = if pc {
                        (cs, &cs_paint)
                    } else {
                        (latin, &latin_paint)
                    };
                    push(i - piece_start, s, p.clone());
                }
                let (bx, kind) = match para.text.objects.get(object) {
                    Some(o @ (Inline::Image(_) | Inline::Shape(_))) => match o.placement() {
                        Some(_) => (NO_ROOM, ObjectKind::Marker),
                        None => (object_box(o, max_width), ObjectKind::Drawing),
                    },
                    Some(Inline::Opaque(o)) if o.page_field().is_some() => {
                        words(&match o.page_field() {
                            Some(PageField::PageCount) => shown.page.1.to_string(),
                            _ => page_label(shown.page.0, shown.numbers),
                        })
                    }
                    Some(o) if o.is_marker() || o.is_field_edge() => (
                        ObjectBox {
                            width: 0.0,
                            ascent: 0.0,
                            descent: 0.0,
                        },
                        ObjectKind::Marker,
                    ),
                    Some(o @ Inline::Opaque(q))
                        if q.kind == NOTE_NUMBER || matches!(o.anchor(), Some(Anchor::Note(_))) =>
                    {
                        let note = match o.anchor() {
                            Some(Anchor::Note(id)) => Some(id),
                            _ => shown.note,
                        };
                        let label = note.and_then(|n| shown.notes.get(&n));
                        words(label.map_or("*", String::as_str))
                    }
                    Some(Inline::Opaque(o)) if o.is_equation() => {
                        let format = || resolve_para(doc, para_format, under);
                        let at = super::equation::Place::new(text, i, max_width, format);
                        fonts.equations.shown(shaper, o, latin.size, at)
                    }
                    Some(Inline::Opaque(o)) if o.kind == SYMBOL => {
                        words_in(signs::inserted(shaper, fonts, o, latin))
                    }
                    // A field of a merge that is one object, as Word writes them.
                    Some(Inline::Opaque(o)) if o.kind == "field" && !o.text.trim().is_empty() => {
                        words(&o.text)
                    }
                    Some(Inline::Opaque(o)) => {
                        let label = opaque_label(&o.kind, &o.text);
                        let size = latin.size * 0.85;
                        let w = shaper.shape(&label, size).width + 8.0;
                        (
                            ObjectBox {
                                width: w,
                                ascent: latin.size * 0.95,
                                descent: latin.size * 0.25,
                            },
                            ObjectKind::Opaque(label),
                        )
                    }
                    Some(Inline::Control(c)) => {
                        words(if c.text.is_empty() { " " } else { &c.text })
                    }
                    Some(Inline::Watermark(_)) | None => (
                        ObjectBox {
                            width: latin.size * 0.5,
                            ascent: latin.size * 0.8,
                            descent: 0.0,
                        },
                        ObjectKind::Opaque(String::new()),
                    ),
                };
                object += 1;
                let style = RunStyle {
                    object: Some(bx),
                    ..latin
                };
                let paint = Paint {
                    object: Some(kind),
                    ..latin_paint.clone()
                };
                push(OBJECT.len_utf8(), style, paint);
                piece_start = i + OBJECT.len_utf8();
                continue;
            }
            complex = eff.complex || is_complex(c, complex);
            match piece_complex {
                Some(pc) if pc == complex => {}
                Some(pc) => {
                    let (s, p) = if pc {
                        (cs, &cs_paint)
                    } else {
                        (latin, &latin_paint)
                    };
                    push(i - piece_start, s, p.clone());
                    piece_start = i;
                    piece_complex = Some(complex);
                }
                None => {
                    piece_start = i;
                    piece_complex = Some(complex);
                }
            }
        }
        if let Some(pc) = piece_complex {
            let (s, p) = if pc {
                (cs, &cs_paint)
            } else {
                (latin, &latin_paint)
            };
            push(end - piece_start, s, p.clone());
        }
        at = end;
    }
    let mark = mark_style(doc, shaper, fonts, para, under);
    Runs { runs, paints, mark }
}

/// The paragraph mark's style: the last run's, or the paragraph style's.
fn mark_style<S: Shaper>(
    doc: &Doc,
    shaper: &S,
    fonts: &mut FontCache,
    para: &Paragraph,
    under: Option<&Under>,
) -> (RunStyle, Paint) {
    let direct = para
        .text
        .spans
        .last()
        .map(|s| s.format.clone())
        .unwrap_or_default();
    let eff = doc.effective_char(&resolve_char(doc, &para.format, &direct, under));
    style_of(shaper, fonts, &eff, eff.complex)
}

/// Style of a list label: the paragraph mark's, with the level's own
/// character formatting on top.
pub(crate) fn label_style<S: Shaper>(
    doc: &Doc,
    shaper: &S,
    fonts: &mut FontCache,
    para: &Paragraph,
    resolved: &ParaFormat,
    ink: Option<u32>,
) -> (RunStyle, Paint) {
    let first = para
        .text
        .spans
        .first()
        .map(|s| s.format.clone())
        .unwrap_or_default();
    let mut f = doc.resolve_char(&para.format, &first);
    if let Some(level) = resolved
        .list
        .and_then(|n| doc.list_level(n, resolved.list_level.unwrap_or(0)))
    {
        f = f.overlay(&level.chars);
    }
    f.underline = None;
    f.strike = None;
    let eff = doc.effective_char(&f);
    let (mut style, mut paint) = style_of(shaper, fonts, &eff, false);
    if let Some(ink) = ink.filter(|_| eff.color.is_none()) {
        paint.color = ink;
    }
    if level_font(doc, resolved).is_some_and(|n| is_sign_font(&n) && !has_signs(shaper, fonts, &n))
    {
        style.family = fonts.get(shaper, "Carlito").family;
    }
    (style, paint)
}

pub(super) fn level_font(doc: &Doc, resolved: &ParaFormat) -> Option<String> {
    let level = doc.list_level(resolved.list?, resolved.list_level.unwrap_or(0))?;
    match &level.chars.font {
        Some(ed_model::doc::FontRef::Name(n)) => Some(n.clone()),
        _ => None,
    }
}

pub(crate) fn opaque_label(kind: &str, text: &str) -> String {
    let text: String = text.chars().take(40).collect();
    if text.trim().is_empty() {
        kind.to_string()
    } else {
        format!("{kind}: {text}")
    }
}

pub fn style_of<S: Shaper>(
    shaper: &S,
    fonts: &mut FontCache,
    eff: &ed_model::doc::EffectiveChar,
    complex: bool,
) -> (RunStyle, Paint) {
    let (name, bold, italic, size) = if complex {
        (&eff.font_cs, eff.bold_cs, eff.italic_cs, eff.size_cs)
    } else {
        (&eff.font, eff.bold, eff.italic, eff.size)
    };
    let mut size = half_points(size.clamp(2, 3276));
    let mut raise = 0.0;
    match eff.vertical {
        VerticalAlign::Baseline => {}
        VerticalAlign::Superscript => {
            raise = size * 0.33;
            size *= 0.65;
        }
        VerticalAlign::Subscript => {
            raise = -size * 0.14;
            size *= 0.65;
        }
    }
    raise += half_points(eff.raise.unsigned_abs().min(3276)) * eff.raise.signum() as f32;
    let family = fonts.get(shaper, name).family;
    let (underline, double_underline) = match &eff.underline {
        Underline::None => (false, false),
        Underline::Double => (true, true),
        _ => (true, false),
    };
    let underline_look = UnderlineLook::of(&eff.underline);
    let color = match eff.color {
        Some(c) => c,
        None if eff.link.is_some() => 0x0563C1,
        None => 0,
    };
    (
        RunStyle {
            family,
            bold,
            italic,
            size,
            object: None,
            // Scripts such as Devanagari are always set with all their rules.
            kern: complex || (eff.kern > 0 && eff.size >= eff.kern),
            ligatures: complex || eff.ligatures,
            // At most as much as Office takes.
            spacing: eff.spacing.clamp(-158_400, 158_400) as f32 / 100.0 * 96.0 / 72.0,
        },
        Paint {
            color,
            underline,
            double_underline,
            underline_look,
            strike: eff.strike,
            double_strike: eff.double_strike,
            highlight: eff.highlight,
            raise,
            look: eff.look.clone(),
            object: None,
            changed: None,
        },
    )
}
