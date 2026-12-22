//! Text inside a shape or table cell: paragraphs laid out with the Word
//! editor's [`ParaLayout`] (shaping by runs, wrapping, alignment, list
//! labels, cursor stops), stacked, inset and anchored in the shape's box.
//!
//! Lengths are slide pixels: 96 per inch, so 9525 EMU each.

use ed_editor::rich::text::{Geometry, ObjectKind, Pages, Paint, ParaLayout, is_complex, style_of};
use ed_model::doc::{
    Align, CharFormat, EffectiveChar, Emu, Inline, LineSpacing, NumFormat, OBJECT, format_number,
};
use ed_model::slides::{
    Autofit, BodyProps, Bullet, LevelStyle, ListStyle, Master, Presentation, Shape, SlideId,
    SlideParaFormat, Spacing, TextAnchor, TextBody, TextLoc,
};
use ed_render::{Color, Item, Point, Rect};
use ed_text::{ObjectBox, RunStyle, Shaper, StyledRun};

use crate::Fonts;

/// EMU per slide pixel.
pub const EMU_PER_PX: f32 = 9525.0;

pub fn px(e: Emu) -> f32 {
    e as f32 / EMU_PER_PX
}

/// 0xRRGGBB as an opaque display colour.
pub fn color(rgb: u32) -> Color {
    Color(((rgb & 0xFF_FFFF) << 8) | 0xFF)
}

/// Where a body's formatting comes from.
#[derive(Clone, Copy)]
pub enum Source<'a> {
    /// Text of a slide's shape or table cell, which inherits through the
    /// layout and master.
    Slide(TextLoc),
    /// Text of a layout's or master's own shape drawn on a slide.
    Decoration {
        slide: SlideId,
        master: Option<&'a Master>,
        shape: &'a Shape,
    },
}

impl Source<'_> {
    fn slide(&self) -> SlideId {
        match self {
            Source::Slide(loc) => loc.slide,
            Source::Decoration { slide, .. } => *slide,
        }
    }

    fn levels(&self, pres: &Presentation, level: u8) -> Vec<LevelStyle> {
        let Source::Decoration { master, shape, .. } = self else {
            return Vec::new();
        };
        let mut out: Vec<LevelStyle> = Vec::new();
        let pick = |l: &ListStyle| l.level(level).cloned();
        out.extend(pick(&pres.default_text));
        if let Some(m) = master {
            out.extend(pick(&m.other_style));
        }
        if let Some(t) = shape.text() {
            out.extend(pick(&t.list_style));
        }
        out
    }

    fn para(&self, pres: &Presentation, direct: &SlideParaFormat) -> SlideParaFormat {
        match self {
            Source::Slide(loc) => pres.resolve_para(*loc, direct),
            Source::Decoration { .. } => {
                let level = direct.level.unwrap_or(0).min(8);
                let mut f = SlideParaFormat::default();
                for l in self.levels(pres, level) {
                    f = f.overlay(&l.para);
                }
                f.overlay(direct)
            }
        }
    }

    fn chars(&self, pres: &Presentation, level: u8, direct: &CharFormat) -> EffectiveChar {
        let f = match self {
            Source::Slide(loc) => pres.resolve_char(*loc, level, direct),
            Source::Decoration { shape, .. } => {
                let mut f = CharFormat::default();
                for l in self.levels(pres, level.min(8)) {
                    f = f.overlay(&l.chars);
                }
                if let Some(st) = &shape.style
                    && let Some(c) = &st.font_color
                {
                    f.color = Some(c.clone());
                }
                f.overlay(direct)
            }
        };
        let mut c = pres.effective_char(self.slide(), &f);
        if direct.link.is_some() {
            let link = ed_model::doc::Color::Theme {
                color: ed_model::doc::ThemeColor::Hyperlink,
                tint: None,
                shade: None,
            };
            c.color = Some(pres.rgb(self.slide(), &link));
            if c.underline == ed_model::doc::Underline::None {
                c.underline = ed_model::doc::Underline::Single;
            }
        }
        c
    }

    pub fn body_props(&self, pres: &Presentation) -> BodyProps {
        match self {
            Source::Slide(loc) if loc.cell.is_none() => pres.body_props(loc.slide, loc.shape),
            Source::Slide(loc) => {
                let own = pres.text(*loc).map(|t| t.props.clone()).unwrap_or_default();
                cell_defaults().overlay(&own)
            }
            Source::Decoration { shape, .. } => {
                let own = shape.text().map(|t| t.props.clone()).unwrap_or_default();
                shape_defaults().overlay(&own)
            }
        }
    }
}

fn shape_defaults() -> BodyProps {
    BodyProps {
        anchor: Some(TextAnchor::Top),
        inset_left: Some(91_440),
        inset_top: Some(45_720),
        inset_right: Some(91_440),
        inset_bottom: Some(45_720),
        wrap: Some(true),
        autofit: Some(Autofit::None),
        rotation: Some(0),
        vertical: Some("horz".into()),
    }
}

fn cell_defaults() -> BodyProps {
    shape_defaults()
}

/// One laid-out paragraph.
#[derive(Clone, Debug)]
pub struct ParaBox {
    /// Its text as laid out: the model's text, objects included.
    pub text: String,
    pub layout: ParaLayout,
    /// Left edge of the paragraph's column and its top, slide pixels.
    pub x: f32,
    pub y: f32,
}

impl ParaBox {
    pub fn height(&self) -> f32 {
        self.layout.height
    }
}

/// Text laid out in a box. The box is unrotated; a turned shape turns its
/// text with it.
#[derive(Clone, Debug)]
pub struct TextBox {
    /// Where the text is in the model; `None` for decorations and prompts.
    pub loc: Option<TextLoc>,
    /// The shape's or cell's box.
    pub frame: Rect,
    /// Inside the insets.
    pub inner: Rect,
    pub paras: Vec<ParaBox>,
    /// Of all paragraphs together.
    pub height: f32,
}

impl TextBox {
    /// The paragraph and line nearest to `p`, and the cursor stop on it
    /// nearest to `p.x`, as (paragraph, offset).
    pub fn hit(&self, p: Point) -> (usize, usize) {
        let Some(first) = self.paras.first() else {
            return (0, 0);
        };
        let mut k = 0;
        for (i, b) in self.paras.iter().enumerate() {
            if p.y >= b.y {
                k = i;
            }
        }
        if p.y < first.y {
            k = 0;
        }
        let b = &self.paras[k];
        let line = b.layout.line_at_y(p.y - b.y);
        let (off, _) = b.layout.hit(&b.text, line, p.x - b.x);
        (k, off)
    }

    /// The caret's place for `offset` in paragraph `para`: top and height
    /// of its line, and its x, slide pixels.
    pub fn caret(&self, para: usize, offset: usize, upstream: bool) -> Option<Rect> {
        let b = self.paras.get(para)?;
        let k = b.layout.line_index(offset, upstream);
        let line = b.layout.lines.get(k)?;
        let x = b.x + b.layout.line_x(&b.text, k, offset);
        Some(Rect::new(x, b.y + line.top, 1.0, line.height))
    }

    /// Rectangles covering `start..end` of paragraph `para`, line by line;
    /// `past_end` adds a little for the paragraph mark.
    pub fn span_rects(&self, para: usize, start: usize, end: usize, past_end: bool) -> Vec<Rect> {
        let mut out = Vec::new();
        let Some(b) = self.paras.get(para) else {
            return out;
        };
        let count = b.layout.lines.len();
        for (k, line) in b.layout.lines.iter().enumerate() {
            let (a, e) = (start.max(line.start), end.min(line.end));
            let mark = past_end && k + 1 == count;
            if a < e || mark && start <= line.end {
                let (x0, x1) = if a < e {
                    (
                        b.layout.line_x(&b.text, k, a),
                        b.layout.line_x(&b.text, k, e),
                    )
                } else {
                    let x = b.layout.line_x(&b.text, k, line.end.min(end.max(start)));
                    (x, x)
                };
                let extra = if mark { 5.0 } else { 0.0 };
                out.push(Rect::new(
                    b.x + x0,
                    b.y + line.top,
                    x1 - x0 + extra,
                    line.height,
                ));
            }
        }
        out
    }
}

/// What to lay out and how.
pub struct Request<'a> {
    pub source: Source<'a>,
    pub body: &'a TextBody,
    pub frame: Rect,
    /// The slide's number, for slide-number fields.
    pub number: usize,
    /// A colour that replaces what the formatting gives, such as white
    /// header text in a styled table.
    pub color: Option<u32>,
    /// Bold on, as a table's header row has.
    pub bold: bool,
}

/// Lays out a text body in its frame.
pub fn lay_out<S: Shaper>(
    shaper: &S,
    fonts: &mut Fonts,
    pres: &Presentation,
    req: &Request<'_>,
) -> TextBox {
    let props = req.source.body_props(pres);
    let get = |v: Option<Emu>, d: Emu| px(v.unwrap_or(d));
    let (l, t, r, b) = (
        get(props.inset_left, 91_440),
        get(props.inset_top, 45_720),
        get(props.inset_right, 91_440),
        get(props.inset_bottom, 45_720),
    );
    let f = req.frame;
    let inner = Rect::new(
        f.x + l,
        f.y + t,
        (f.w - l - r).max(1.0),
        (f.h - t - b).max(0.0),
    );
    let (font_scale, line_cut) = match props.autofit {
        Some(Autofit::Shrink {
            font_scale,
            line_reduction,
        }) => (
            font_scale
                .map_or(1.0, |s| s as f32 / 100_000.0)
                .clamp(0.01, 1.0),
            line_reduction
                .map_or(0.0, |s| s as f32 / 100_000.0)
                .clamp(0.0, 0.9),
        ),
        _ => (1.0, 0.0),
    };
    let wrap = props.wrap != Some(false);
    let mut paras = Vec::with_capacity(req.body.paragraphs.len());
    let mut numbers: [u32; 9] = [0; 9];
    let mut y = 0.0f32;
    for (i, p) in req.body.paragraphs.iter().enumerate() {
        let fmt = req.source.para(pres, &p.format);
        let level = fmt.level.unwrap_or(0).min(8);
        let char_of = |direct: &CharFormat| {
            let mut e = req.source.chars(pres, level, direct);
            if let Some(c) = req.color {
                e.color = Some(c);
            }
            if req.bold {
                e.bold = true;
                e.bold_cs = true;
            }
            e
        };
        let built = build_runs(shaper, fonts, p, &char_of, font_scale, req.number);
        // Numbering counts consecutive numbered paragraphs at a level.
        let label = match &fmt.bullet {
            Some(Bullet::AutoNumber { scheme, start }) if !p.text.is_empty() => {
                let n = &mut numbers[usize::from(level)];
                *n = if *n == 0 { *start } else { *n + 1 };
                Some(number_label(scheme, *n))
            }
            Some(Bullet::Char(c)) if !p.text.is_empty() => Some(bullet_char(c)),
            _ => None,
        };
        if !matches!(fmt.bullet, Some(Bullet::AutoNumber { .. })) {
            numbers[usize::from(level)] = 0;
        }
        for n in numbers.iter_mut().skip(usize::from(level) + 1) {
            *n = 0;
        }
        let first_size = built.label.0.size;
        let spacing = |s: Option<Spacing>| match s {
            Some(Spacing::Points(n)) => n.max(0) as f32 / 100.0 * 96.0 / 72.0,
            Some(Spacing::Percent(pc)) => pc.max(0) as f32 / 100_000.0 * first_size * 1.2,
            None => 0.0,
        };
        let geometry = Geometry {
            left: px(fmt.margin_left.unwrap_or(0)),
            right: 0.0,
            first: px(fmt.indent.unwrap_or(0)),
            align: fmt.align.clone().unwrap_or(Align::Left),
            before: if i == 0 {
                0.0
            } else {
                spacing(fmt.space_before)
            },
            after: spacing(fmt.space_after),
            spacing: match fmt.line_spacing.unwrap_or(Spacing::Percent(100_000)) {
                Spacing::Percent(pc) => {
                    let lines = pc as f32 / 100_000.0 * (1.0 - line_cut);
                    LineSpacing::Auto((lines * 240.0).round().max(1.0) as u32)
                }
                Spacing::Points(n) => LineSpacing::Exact((n / 5).max(1)),
            },
            tabs: Default::default(),
        };
        let width = if wrap { inner.w } else { 1.0e6 };
        let mut layout = ParaLayout::new(
            shaper,
            &p.text.text,
            &built.runs,
            built.paints,
            built.label,
            label,
            geometry,
            width,
        );
        if !wrap {
            let need = layout
                .geometry
                .left
                .max(layout.geometry.left + layout.geometry.first)
                + layout.shaped.width
                + 1.0;
            layout.wrap(&p.text.text, need.max(inner.w));
        }
        let h = layout.flow(0.0, &Pages::ENDLESS);
        paras.push(ParaBox {
            text: p.text.text.clone(),
            layout,
            x: 0.0,
            y,
        });
        y += h;
    }
    let height = y;
    let top = match props.anchor.unwrap_or(TextAnchor::Top) {
        TextAnchor::Middle => inner.y + (inner.h - height) / 2.0,
        TextAnchor::Bottom => inner.y + inner.h - height,
        _ => inner.y,
    };
    let left = if wrap {
        inner.x
    } else {
        // Unwrapped text keeps its alignment about the box.
        let widest = paras
            .iter()
            .map(|p| p.layout.wrap_width)
            .fold(inner.w, f32::max);
        match req
            .body
            .paragraphs
            .first()
            .map(|p| req.source.para(pres, &p.format).align)
        {
            Some(Some(Align::Center)) => inner.x + (inner.w - widest) / 2.0,
            Some(Some(Align::Right)) => inner.x + inner.w - widest,
            _ => inner.x,
        }
    };
    for p in &mut paras {
        p.x = left;
        p.y += top;
    }
    TextBox {
        loc: match req.source {
            Source::Slide(loc) => Some(loc),
            Source::Decoration { .. } => None,
        },
        frame: f,
        inner,
        paras,
        height,
    }
}

struct Built {
    runs: Vec<StyledRun>,
    paints: Vec<Paint>,
    /// The style a list label and an empty paragraph take.
    label: (RunStyle, Paint),
}

fn build_runs<S: Shaper>(
    shaper: &S,
    fonts: &mut Fonts,
    p: &ed_model::slides::SlidePara,
    char_of: &dyn Fn(&CharFormat) -> EffectiveChar,
    scale: f32,
    number: usize,
) -> Built {
    let text = &p.text.text;
    let mut runs: Vec<StyledRun> = Vec::new();
    let mut paints: Vec<Paint> = Vec::new();
    let scaled = |(mut s, p): (RunStyle, Paint)| {
        s.size *= scale;
        (s, p)
    };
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
    let mut first: Option<(RunStyle, Paint)> = None;
    for span in &p.text.spans {
        let end = (at + span.len).min(text.len());
        let eff = char_of(&span.format);
        let latin = scaled(style_of(shaper, fonts, &eff, false));
        let cs = scaled(style_of(shaper, fonts, &eff, true));
        if first.is_none() {
            first = Some(latin.clone());
        }
        let mut piece_start = at;
        let mut piece_complex: Option<bool> = None;
        let pick = |c: bool| if c { &cs } else { &latin };
        for (i, ch) in text[at..end].char_indices() {
            let i = at + i;
            if ch == OBJECT {
                if let Some(pc) = piece_complex.take() {
                    let (s, pt) = pick(pc);
                    push(i - piece_start, *s, pt.clone());
                }
                let shown = match p.text.objects.get(object) {
                    Some(Inline::Opaque(o)) if o.raw.contains("slidenum") => number.to_string(),
                    Some(Inline::Opaque(o)) => o.text.clone(),
                    _ => String::new(),
                };
                object += 1;
                let shaped = shaper.shape(&shown, latin.0.size);
                let style = RunStyle {
                    object: Some(ObjectBox {
                        width: shaped.width.max(1.0),
                        ascent: shaped.ascent.max(latin.0.size * 0.8),
                        descent: shaped.descent.max(latin.0.size * 0.2),
                    }),
                    ..latin.0
                };
                let paint = Paint {
                    object: Some(ObjectKind::Opaque(shown)),
                    ..latin.1.clone()
                };
                push(OBJECT.len_utf8(), style, paint);
                piece_start = i + OBJECT.len_utf8();
                continue;
            }
            complex = is_complex(ch, complex);
            match piece_complex {
                Some(pc) if pc == complex => {}
                Some(pc) => {
                    let (s, pt) = pick(pc);
                    push(i - piece_start, *s, pt.clone());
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
            let (s, pt) = pick(pc);
            push(end - piece_start, *s, pt.clone());
        }
        at = end;
    }
    let label = match first {
        Some(f) if !text.is_empty() => f,
        _ => scaled(style_of(shaper, fonts, &char_of(&p.end), false)),
    };
    Built {
        runs,
        paints,
        label,
    }
}

/// Bullets from symbol fonts as the Unicode characters they draw.
fn bullet_char(c: &str) -> String {
    c.chars()
        .map(|c| match c {
            '\u{F0B7}' => '•',
            '\u{F0A7}' | '\u{F06E}' => '▪',
            '\u{F0D8}' => '➢',
            '\u{F0FC}' => '✓',
            '\u{F076}' => '❖',
            c => c,
        })
        .collect()
}

/// The label of item `n` in a PowerPoint numbering scheme such as
/// `arabicPeriod` or `romanLcParenR`.
pub fn number_label(scheme: &str, n: u32) -> String {
    let (format, rest) = [
        ("alphaLc", NumFormat::LowerLetter),
        ("alphaUc", NumFormat::UpperLetter),
        ("arabic", NumFormat::Decimal),
        ("romanLc", NumFormat::LowerRoman),
        ("romanUc", NumFormat::UpperRoman),
        ("hindiNumParen", NumFormat::Devanagari),
    ]
    .into_iter()
    .find_map(|(p, f)| scheme.strip_prefix(p).map(|r| (f, r)))
    .unwrap_or((NumFormat::Decimal, "Period"));
    let v = format_number(n, &format);
    match rest {
        "ParenBoth" => format!("({v})"),
        "ParenR" | "R" => format!("{v})"),
        "Plain" | "" => v,
        "Minus" => format!("- {v}"),
        _ => format!("{v}."),
    }
}

/// Draws laid-out text: highlights, glyphs, labels, fields, underlines.
pub fn paint<S: Shaper>(shaper: &S, tb: &TextBox, out: &mut Vec<Item>) {
    for b in &tb.paras {
        let l = &b.layout;
        let text = &b.text;
        for (k, line) in l.lines.iter().enumerate() {
            let y = b.y + line.top;
            let baseline = y + line.baseline;
            let x = |off: usize| b.x + l.line_x(text, k, off);
            for r in &l.shaped.runs {
                let (a, e) = (r.text.start.max(line.start), r.text.end.min(line.end));
                if a >= e {
                    continue;
                }
                let Some(paint) = l.paints.get(r.style) else {
                    continue;
                };
                if let Some(h) = paint.highlight {
                    out.push(Item::Rect {
                        rect: Rect::new(x(a), y, x(e) - x(a), line.height),
                        color: color(h),
                    });
                }
                if let Some(ObjectKind::Opaque(shown)) = &paint.object {
                    let shaped = shaper.shape(shown, r.size);
                    if !shaped.glyphs.is_empty() {
                        out.push(Item::Glyphs {
                            origin: Point::new(x(a), baseline - paint.raise),
                            size: r.size,
                            color: color(paint.color),
                            glyphs: shaped.glyphs,
                        });
                    }
                }
                if paint.underline || paint.strike || paint.double_strike {
                    let visible = if e == line.end {
                        a + text[a..e].trim_end().len()
                    } else {
                        e
                    };
                    if visible > a {
                        let (x0, x1) = (x(a), x(visible));
                        let w = (r.size / 18.0).max(0.5);
                        let c = color(paint.color);
                        let base = baseline - paint.raise;
                        let mut rule = |yy: f32| {
                            out.push(Item::Line {
                                from: Point::new(x0, yy),
                                to: Point::new(x1, yy),
                                width: w,
                                color: c,
                            })
                        };
                        if paint.underline {
                            let uy = base + (r.size * 0.12).max(1.0);
                            rule(uy);
                            if paint.double_underline {
                                rule(uy + 2.0 * w);
                            }
                        }
                        if paint.strike {
                            rule(base - r.size * 0.27);
                        }
                        if paint.double_strike {
                            rule(base - r.size * 0.22);
                            rule(base - r.size * 0.32);
                        }
                    }
                }
            }
            for g in &line.glyphs {
                let c = l.paints.get(g.paint).map_or(0, |p| p.color);
                out.push(Item::Glyphs {
                    origin: Point::new(b.x, baseline),
                    size: g.size,
                    color: color(c),
                    glyphs: g.glyphs.clone(),
                });
            }
            if k == 0
                && let Some(label) = &l.label
                && !label.shaped.glyphs.is_empty()
            {
                out.push(Item::Glyphs {
                    origin: Point::new(b.x + l.label_x(), baseline),
                    size: label.style.size,
                    color: color(label.paint.color),
                    glyphs: label.shaped.glyphs.clone(),
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbering_schemes() {
        assert_eq!(number_label("arabicPeriod", 3), "3.");
        assert_eq!(number_label("arabicParenR", 12), "12)");
        assert_eq!(number_label("romanUcPeriod", 4), "IV.");
        assert_eq!(number_label("alphaLcParenBoth", 2), "(b)");
        assert_eq!(number_label("arabicPlain", 7), "7");
        assert_eq!(number_label("hindiNumParenR", 12), "१२)");
        assert_eq!(number_label("somethingNew", 5), "5.");
    }
}
