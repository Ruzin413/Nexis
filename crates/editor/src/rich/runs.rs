//! From a paragraph of the model to styled runs for the shaper, and the
//! colours and lines painted with them.

use std::collections::HashMap;

use ed_model::doc::{
    Anchor, CharFormat, Doc, Inline, NOTE_NUMBER, NoteId, OBJECT, PageField, ParaFormat, Paragraph,
    Underline, VerticalAlign,
};
use ed_text::{FontMatch, ObjectBox, RunStyle, Shaper, StyledRun};

use super::look::Under;
use super::review::{NoteLabels, author_color};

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
    /// Takes no room and is not shown: where a comment or bookmark is.
    Marker,
}

/// How a run is painted, beside the [`RunStyle`] it was shaped with.
#[derive(Clone, Debug, PartialEq)]
pub struct Paint {
    /// 0xRRGGBB
    pub color: u32,
    pub underline: bool,
    pub double_underline: bool,
    pub strike: bool,
    pub double_strike: bool,
    pub highlight: Option<u32>,
    /// Baseline shift upwards, for superscript and subscript.
    pub raise: f32,
    pub object: Option<ObjectKind>,
    pub changed: Option<Changed>,
}

/// A tracked change of a run.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Changed {
    /// The colour of who inserted it.
    Inserted(u32),
    Deleted(u32),
    /// Only its formatting changed.
    Formatted,
}

impl Changed {
    fn of(f: &CharFormat) -> Option<Changed> {
        if let Some(r) = &f.deleted {
            Some(Changed::Deleted(author_color(&r.author)))
        } else if let Some(r) = &f.inserted {
            Some(Changed::Inserted(author_color(&r.author)))
        } else {
            f.change.is_some().then_some(Changed::Formatted)
        }
    }

    pub fn color(self) -> Option<u32> {
        match self {
            Changed::Inserted(c) | Changed::Deleted(c) => Some(c),
            Changed::Formatted => None,
        }
    }
}

/// What fields and notes in a paragraph show.
pub(crate) struct Shown<'a> {
    /// Page number and page count.
    pub page: (usize, usize),
    pub notes: &'a NoteLabels,
    /// The note the paragraph is in.
    pub note: Option<NoteId>,
}

/// Fonts asked for and how they were matched, kept per document.
#[derive(Default)]
pub struct FontCache {
    matches: HashMap<String, FontMatch>,
}

impl FontCache {
    pub fn get<S: Shaper>(&mut self, shaper: &S, name: &str) -> FontMatch {
        *self
            .matches
            .entry(name.to_string())
            .or_insert_with(|| shaper.match_font(name))
    }

    /// Names of fonts that were drawn with a stand-in, sorted. Symbol
    /// fonts, which hold bullets drawn from Unicode instead, and empty
    /// names do not count.
    pub fn substituted(&self) -> Vec<String> {
        let symbol = |n: &str| {
            ["Symbol", "Wingdings"]
                .iter()
                .any(|s| s.eq_ignore_ascii_case(n))
        };
        let mut v: Vec<String> = self
            .matches
            .iter()
            .filter(|(n, m)| m.substituted && !n.trim().is_empty() && !symbol(n))
            .map(|(n, _)| n.clone())
            .collect();
        v.sort();
        v
    }

    pub fn clear(&mut self) {
        self.matches.clear();
    }
}

pub fn is_devanagari(c: char) -> bool {
    matches!(c, '\u{0900}'..='\u{097F}' | '\u{A8E0}'..='\u{A8FF}' | '\u{1CD0}'..='\u{1CFF}')
}

/// Characters that take the complex-script properties, as Word gives them
/// to Devanagari. Neutral characters go with what precedes them.
pub fn is_complex(c: char, previous: bool) -> bool {
    if is_devanagari(c) {
        return true;
    }
    if c.is_alphanumeric() {
        return false;
    }
    previous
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

/// The size an image is shown at: its own, scaled down to `max_width`.
pub(crate) fn image_box(width: i64, height: i64, max_width: f32) -> ObjectBox {
    let (mut w, mut h) = (emu(width).max(1.0), emu(height).max(1.0));
    if w > max_width && max_width > 0.0 {
        h *= max_width / w;
        w = max_width;
    }
    ObjectBox {
        width: w,
        ascent: h,
        descent: 0.0,
    }
}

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
        let resolved = resolve_char(doc, &para.format, &span.format, under);
        let eff = doc.effective_char(&resolved);
        let (latin, mut latin_paint) = style_of(shaper, fonts, &eff, false);
        let (cs, mut cs_paint) = style_of(shaper, fonts, &eff, true);
        latin_paint.changed = Changed::of(&span.format);
        cs_paint.changed = latin_paint.changed;
        let words = |shown: &str| {
            let run = StyledRun {
                len: shown.len(),
                style: latin,
            };
            let shaped = shaper.shape_runs(shown, &[run]);
            let bx = ObjectBox {
                width: shaped.width,
                ascent: shaped.ascent,
                descent: shaped.descent,
            };
            (bx, ObjectKind::Text(shaped))
        };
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
                    Some(Inline::Image(img)) => (
                        image_box(img.width, img.height, max_width),
                        ObjectKind::Image(img.media.clone()),
                    ),
                    Some(Inline::Opaque(o)) if o.page_field().is_some() => {
                        let number = match o.page_field() {
                            Some(PageField::PageCount) => shown.page.1,
                            _ => shown.page.0,
                        };
                        words(&number.to_string())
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
                    Some(Inline::Shape(s)) => (
                        image_box(s.width, s.height, max_width),
                        ObjectKind::Opaque(opaque_label("shape", &s.description)),
                    ),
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
            complex = is_complex(c, complex);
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
    style_of(shaper, fonts, &eff, false)
}

/// Style of a list label: the paragraph mark's, with the level's own
/// character formatting on top.
pub(crate) fn label_style<S: Shaper>(
    doc: &Doc,
    shaper: &S,
    fonts: &mut FontCache,
    para: &Paragraph,
    resolved: &ParaFormat,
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
    let (mut style, paint) = style_of(shaper, fonts, &eff, false);
    if matches!(&level_font(doc, resolved), Some(n) if n.eq_ignore_ascii_case("Symbol") || n.eq_ignore_ascii_case("Wingdings"))
    {
        style.family = fonts.get(shaper, "Carlito").family;
    }
    (style, paint)
}

fn level_font(doc: &Doc, resolved: &ParaFormat) -> Option<String> {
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
    let family = fonts.get(shaper, name).family;
    let (underline, double_underline) = match &eff.underline {
        Underline::None => (false, false),
        Underline::Double => (true, true),
        _ => (true, false),
    };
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
        },
        Paint {
            color,
            underline,
            double_underline,
            strike: eff.strike,
            double_strike: eff.double_strike,
            highlight: eff.highlight,
            raise,
            object: None,
            changed: None,
        },
    )
}
