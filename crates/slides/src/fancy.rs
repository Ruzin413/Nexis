//! Fancy Text: letters drawn as outlines, bent into a form, with a gradient,
//! a line around them or a shadow.

use std::sync::Arc;

use ed_editor::rich::text::is_devanagari;
use ed_model::doc::{Align, CharFormat, CharProp, Color, RichText};
use ed_model::slide_ops::SlideOp;
use ed_model::slides::{
    Autofit, BodyProps, Fill, FillDetail, Gradient, GradientShape, GradientStop, LetterFill,
    LetterLook, Outline, Presentation, Shadow, ShadowSetting, Shape, ShapeKind, SlideError,
    SlideId, TextBody, TextLoc, Transform, Warp,
};
use ed_render::{Item, PathCmd, Point, Rect};
use ed_shapes::{Piece, TextLine, bend};
use ed_text::Shaper;

use crate::editor::{SlideEditor, View};
use crate::text::{EMU_PER_PX, TextBox, color, paint, px};
use crate::{fills, form};

/// The form the text of `body` is bent into, if this program knows it.
fn warp_of(props: &BodyProps) -> Option<(&Warp, &'static ed_shapes::Geometry)> {
    let w = props.warp.as_ref()?;
    // "textPlain" fills the box but does not bend.
    Some((w, ed_shapes::warp(&w.name)?))
}

/// Whether the text cannot be painted as plain glyphs.
pub(crate) fn is_fancy(props: &BodyProps, body: &TextBody) -> bool {
    let looks = |f: &CharFormat| f.look.is_some();
    let mut spans = body.paragraphs.iter().flat_map(|p| &p.text.spans);
    warp_of(props).is_some() || spans.any(|s| looks(&s.format))
}

/// How a letter is painted.
#[derive(Clone, PartialEq)]
struct Ink {
    rgb: u32,
    look: Option<Arc<LetterLook>>,
}

struct Letters {
    lines: Vec<TextLine>,
    /// One for each piece of a line.
    inks: Vec<Vec<Ink>>,
}

/// The letters of the text as outlines, those that belong together in one
/// piece.
fn letters<S: Shaper>(shaper: &S, body: &TextBody, tb: &TextBox) -> Letters {
    let mut out = Letters {
        lines: Vec::new(),
        inks: Vec::new(),
    };
    for (b, p) in tb.paras.iter().zip(&body.paragraphs) {
        let l = &b.layout;
        for (k, line) in l.lines.iter().enumerate() {
            let mut row = TextLine {
                baseline: b.y + line.top + line.baseline,
                ..TextLine::default()
            };
            let mut inks: Vec<Ink> = Vec::new();
            let mut deva = false;
            let from = l
                .shaped
                .clusters
                .partition_point(|c| c.text.start < line.start);
            for c in &l.shaped.clusters[from..] {
                if c.text.start >= line.end {
                    break;
                }
                let run = l
                    .shaped
                    .runs
                    .iter()
                    .find(|r| r.text.contains(&c.text.start));
                let Some((run, paint)) = run.and_then(|r| Some((r, l.paints.get(r.style)?))) else {
                    continue;
                };
                row.descent = row.descent.max(run.descent);
                let x = b.x + l.line_x(&b.text, k, c.text.start);
                let mut cmds = Vec::new();
                if paint.object.is_none() {
                    for g in &l.shaped.glyphs[c.glyphs.clone()] {
                        let at = Point::new(x + g.x - c.x, row.baseline - paint.raise + g.y);
                        let outline = shaper.outline(g.font, g.id, run.size).into_iter();
                        let place = |q: Point| Point::new(q.x + at.x, q.y + at.y);
                        cmds.extend(outline.map(|c| c.map(place)));
                    }
                }
                let look = p.text.format_at(c.text.start).and_then(|f| f.look.clone());
                let ink = Ink {
                    rgb: paint.color,
                    look,
                };
                let first = b.text[c.text.clone()].chars().next();
                let joins = first.is_some_and(is_devanagari);
                let end = x + c.advance;
                match row.pieces.last_mut() {
                    Some(last) if joins && deva && inks.last() == Some(&ink) => {
                        last.cmds.append(&mut cmds);
                        last.x.1 = end;
                    }
                    _ => {
                        row.pieces.push(Piece {
                            cmds,
                            x: (x, end),
                            bends: joins,
                        });
                        inks.push(ink);
                    }
                }
                deva = joins;
            }
            // Spaces at the end count for nothing where text is centered.
            while row.pieces.last().is_some_and(|p| p.cmds.is_empty()) {
                row.pieces.pop();
                inks.pop();
            }
            if !row.pieces.is_empty() {
                out.lines.push(row);
                out.inks.push(inks);
            }
        }
    }
    out
}

/// Draws the text of a shape laid out in `tb`.
pub(crate) fn paint_fancy<S: Shaper>(
    shaper: &S,
    pres: &Presentation,
    slide: SlideId,
    props: &BodyProps,
    body: &TextBody,
    tb: &TextBox,
    out: &mut Vec<Item>,
) {
    let mut letters = letters(shaper, body, tb);
    let bent = warp_of(props);
    if let Some((w, form)) = bent {
        let first = tb.paras.first();
        let align = match first.map(|p| &p.layout.geometry.align) {
            Some(Align::Center) => 0.5,
            Some(Align::Right) => 1.0,
            _ => 0.0,
        };
        let rows = bend(form, tb.inner, &w.adjusts, &letters.lines, align);
        for (line, row) in letters.lines.iter_mut().zip(rows) {
            for (p, cmds) in line.pieces.iter_mut().zip(row) {
                p.cmds = cmds;
            }
        }
    } else {
        // Marks, lines and list labels as always, without the letters.
        let mut rest = tb.clone();
        let paras = rest.paras.iter_mut();
        for line in paras.flat_map(|p| &mut p.layout.lines) {
            line.glyphs.clear();
        }
        paint(shaper, &rest, out);
    }
    // All letters of one kind are painted at once.
    let mut kinds: Vec<(Ink, Vec<PathCmd>)> = Vec::new();
    for (line, inks) in letters.lines.into_iter().zip(letters.inks) {
        for (p, ink) in line.pieces.into_iter().zip(inks) {
            match kinds.iter_mut().find(|k| k.0 == ink) {
                Some(k) => k.1.extend(p.cmds),
                None => kinds.push((ink, p.cmds)),
            }
        }
    }
    kinds.retain(|k| !k.1.is_empty());
    for (ink, cmds) in &kinds {
        cast(pres, slide, ink, cmds, out);
    }
    for (ink, cmds) in kinds {
        fill(pres, slide, &ink, cmds, out);
    }
}

fn cast(pres: &Presentation, slide: SlideId, ink: &Ink, cmds: &[PathCmd], out: &mut Vec<Item>) {
    let look = ink.look.as_ref();
    let Some(ShadowSetting::On(s)) = look.and_then(|l| l.shadow.as_ref()) else {
        return;
    };
    let (dx, dy) = fills::shadow_offset(s);
    let rgb = pres.rgb(slide, &s.color);
    let blur = px(s.blur).max(0.0);
    let alpha = s.alpha as f32 / 100_000.0;
    let moved = |c: &PathCmd| c.map(|p| Point::new(p.x + dx, p.y + dy));
    let path: Vec<PathCmd> = cmds.iter().map(moved).collect();
    // A soft edge is a few lines around the letters, each wider and fainter.
    let steps = if blur < 0.5 { 0 } else { 4 };
    let each = 1.0 - (1.0 - alpha).powf(1.0 / (steps + 1) as f32);
    for i in (1..=steps).rev() {
        out.push(Item::Path {
            cmds: path.clone(),
            color: fills::see_through(rgb, each),
            stroke: Some(blur * i as f32 / steps as f32),
        });
    }
    out.push(Item::Path {
        cmds: path,
        color: fills::see_through(rgb, if steps == 0 { alpha } else { each }),
        stroke: None,
    });
}

fn fill(pres: &Presentation, slide: SlideId, ink: &Ink, cmds: Vec<PathCmd>, out: &mut Vec<Item>) {
    let plain = LetterLook::default();
    let look = ink.look.as_deref().unwrap_or(&plain);
    match &look.fill {
        Some(LetterFill::None) => {}
        Some(LetterFill::Gradient(g)) => {
            let frame = ed_render::path_bounds(&cmds).unwrap_or(Rect::new(0.0, 0.0, 1.0, 1.0));
            let detail = FillDetail::Gradient(g.clone());
            fills::fill(pres, slide, &detail, &cmds, false, frame, out);
        }
        None => out.push(Item::Path {
            cmds: cmds.clone(),
            color: color(ink.rgb),
            stroke: None,
        }),
    }
    let Some(line) = &look.outline else { return };
    if let Some(Fill::Solid(c)) = &line.fill {
        let width = px(line.width.unwrap_or(9_525)).max(0.25);
        let c = color(pres.rgb(slide, c));
        form::line(
            &cmds,
            c,
            width,
            line.dash.as_deref(),
            Default::default(),
            out,
        );
    }
}

// ---- Styles and editing ----

/// A ready-made look of letters.
#[derive(Clone, Debug, PartialEq)]
pub struct FancyStyle {
    pub name: &'static str,
    pub color: Color,
    pub look: LetterLook,
}

/// The styles of the gallery, in the colors of the theme.
pub fn styles() -> Vec<FancyStyle> {
    use ed_model::doc::ThemeColor as T;
    let theme = |color, change| Color::Theme {
        color,
        tint: (change > 0).then_some(255 - change as u8),
        shade: (change < 0).then_some((255 + change) as u8),
    };
    let plain = |c| theme(c, 0i32);
    let line = |c: Color, points: f32| Outline {
        width: Some((points * 12_700.0) as i64),
        fill: Some(Fill::Solid(c)),
        ..Outline::default()
    };
    let shadow = |c: Color, alpha: u32, blur: f32, distance: f32| {
        ShadowSetting::On(Shadow {
            color: c,
            alpha,
            blur: (blur * 12_700.0) as i64,
            distance: (distance * 12_700.0) as i64,
            direction: 2_700_000,
        })
    };
    let down = |stops: Vec<Color>| {
        let last = (stops.len() - 1).max(1) as u32;
        let stop = |(i, c)| GradientStop::new(i as u32 * 100_000 / last, c);
        LetterFill::Gradient(Gradient {
            stops: stops.into_iter().enumerate().map(stop).collect(),
            shape: GradientShape::Linear { angle: 5_400_000 },
        })
    };
    let black = || Color::Rgb(0);
    let mut out = Vec::new();
    let mut add = |name, color, look| out.push(FancyStyle { name, color, look });
    let none = LetterLook::default;
    for (name, c) in [
        ("Text color, soft shadow", T::Text1),
        ("Accent 1, soft shadow", T::Accent1),
        ("Accent 2, soft shadow", T::Accent2),
    ] {
        let look = LetterLook {
            shadow: Some(shadow(black(), 40_000, 3.0, 3.0)),
            ..none()
        };
        add(name, plain(c), look);
    }
    for (name, c) in [
        ("White, line in accent 1", T::Accent1),
        ("White, line in accent 2", T::Accent2),
    ] {
        let look = LetterLook {
            outline: Some(line(plain(c), 1.0)),
            shadow: Some(shadow(plain(c), 100_000, 0.0, 3.0)),
            ..none()
        };
        add(name, plain(T::Background1), look);
    }
    for (name, c) in [
        ("Gradient in accent 1", T::Accent1),
        ("Gradient in accent 2", T::Accent2),
        ("Gradient in accent 4", T::Accent4),
        ("Gradient in accent 6", T::Accent6),
    ] {
        let look = LetterLook {
            fill: Some(down(vec![theme(c, 120), plain(c), theme(c, -100)])),
            ..none()
        };
        add(name, plain(c), look);
    }
    for (name, c) in [
        ("Only a line, text color", T::Text1),
        ("Only a line, accent 1", T::Accent1),
        ("Only a line, accent 5", T::Accent5),
    ] {
        let look = LetterLook {
            fill: Some(LetterFill::None),
            outline: Some(line(plain(c), 1.25)),
            ..none()
        };
        add(name, plain(c), look);
    }
    for (name, c) in [
        ("Accent 1, dark hard shadow", T::Accent1),
        ("Accent 4, dark hard shadow", T::Accent4),
        ("Accent 6, dark hard shadow", T::Accent6),
    ] {
        let look = LetterLook {
            outline: Some(line(plain(T::Background1), 0.75)),
            shadow: Some(shadow(theme(c, -110), 100_000, 0.0, 3.0)),
            ..none()
        };
        add(name, plain(c), look);
    }
    out
}

/// The size of new Fancy Text in half-points.
const SIZE: u32 = 108;
/// What new Fancy Text says until something else is typed.
const WORDS: &str = "Your text here";

impl<S: Shaper> SlideEditor<S> {
    /// Puts Fancy Text in the middle of the slide, or gives the selected
    /// text this style.
    pub fn insert_fancy(&mut self, style: &FancyStyle) -> Result<(), SlideError> {
        let Some(slide) = self.current_slide() else {
            return Ok(());
        };
        let selected = self.text_selection().filter(|(a, h)| a != h);
        if selected.is_some() {
            return self.set_fancy(style);
        }
        let id = self.deck.pres.new_shape_id();
        let format = CharFormat {
            size: Some(SIZE),
            bold: Some(true),
            color: Some(style.color.clone()),
            look: (!style.look.is_plain()).then(|| Arc::new(style.look.clone())),
            ..CharFormat::default()
        };
        let words = self.renderer.shaper().shape(WORDS, SIZE as f32 * 2.0 / 3.0);
        let emu = |v: f32| (v * EMU_PER_PX) as i64;
        let (w, h) = (
            emu(words.width * 1.08) + 182_880,
            emu(words.ascent + words.descent) + 91_440,
        );
        let size = self.deck.pres.size;
        let place = Transform::new((size.width - w) / 2, (size.height - h) / 2, w, h);
        let mut shape = Shape::text_box(id, place, "");
        shape.name = format!("Fancy Text {}", id.0);
        if let ShapeKind::Auto(a) = &mut shape.kind
            && let Some(body) = &mut a.text
        {
            body.props.wrap = Some(false);
            body.props.autofit = Some(Autofit::Resize);
            let p = &mut body.paragraphs[0];
            p.text = RichText::plain(WORDS, format.clone());
            p.end = format;
            p.format.align = Some(Align::Center);
        }
        let loc = TextLoc::shape(slide, id);
        let ops = vec![SlideOp::InsertShape {
            slide,
            index: self.deck.pres.slide(slide).map_or(0, |s| s.shapes.len()),
            shape: Box::new(shape),
        }];
        self.end_merge();
        self.edit("Insert Fancy Text", None, ops, move |_, v| View {
            shapes: vec![id],
            text: Some((loc.at(0, 0), loc.at(0, WORDS.len()))),
            ..v.clone()
        })?;
        self.reset_typing();
        Ok(())
    }

    /// Gives the selected text, or all text of the selected shapes, a color
    /// and look.
    pub fn set_fancy(&mut self, style: &FancyStyle) -> Result<(), SlideError> {
        let look = Some(Arc::new(style.look.clone()));
        self.format_chars(
            "Fancy Text",
            vec![
                CharProp::Color(Some(style.color.clone())),
                CharProp::Look(look),
            ],
        )
    }

    /// The look of the letters at the caret or of the selected shape.
    pub fn letter_look(&self) -> LetterLook {
        let at = match self.text_selection() {
            Some((a, h)) => match (a.para, a.offset) <= (h.para, h.offset) {
                true => a,
                false => h,
            },
            None => match (self.current_slide(), self.selected_shapes()) {
                (Some(slide), [id, ..]) => TextLoc::shape(slide, *id).at(0, 0),
                _ => return LetterLook::default(),
            },
        };
        let p = self.presentation().paragraph(at.loc, at.para);
        let look = p.and_then(|p| {
            let f = p
                .text
                .format_at(at.offset)
                .or(p.text.spans.last().map(|s| &s.format));
            f.unwrap_or(&p.end).look.clone()
        });
        look.map_or_else(LetterLook::default, |l| (*l).clone())
    }

    /// Changes one part of the look.
    pub fn change_look(&mut self, f: impl FnOnce(&mut LetterLook)) -> Result<(), SlideError> {
        let mut look = self.letter_look();
        f(&mut look);
        self.format_chars("Text Effects", vec![CharProp::Look(Some(Arc::new(look)))])
    }

    /// The selected shape whose text can be bent.
    fn bendable(&self) -> Option<TextLoc> {
        let slide = self.current_slide()?;
        let [id] = self.selected_shapes() else {
            return None;
        };
        let loc = TextLoc::shape(slide, *id);
        let shape = self.presentation().shape(slide, *id)?;
        let auto = matches!(shape.kind, ShapeKind::Auto(_)) && shape.group.is_none();
        let full = |b: &TextBody| b.paragraphs.iter().any(|p| !p.text.is_empty());
        (auto && self.presentation().text(loc).is_some_and(full)).then_some(loc)
    }

    pub fn can_bend(&self) -> bool {
        self.bendable().is_some()
    }

    /// The name of the form the selected text is bent into.
    pub fn warp(&self) -> Option<&str> {
        let body = self.presentation().text(self.bendable()?)?;
        body.props.warp.as_ref().map(|w| w.name.as_str())
    }

    /// Bends the text of the selected shape, or lets it be straight again.
    pub fn set_warp(&mut self, name: Option<&str>) -> Result<(), SlideError> {
        let Some(loc) = self.bendable() else {
            return Ok(());
        };
        let Some(body) = self.presentation().text(loc) else {
            return Ok(());
        };
        let mut body = body.clone();
        body.props.warp = name.map(Warp::new);
        let ops = vec![SlideOp::SetText {
            loc,
            body: Some(Box::new(body)),
        }];
        self.end_merge();
        self.edit("Bend Text", None, ops, |_, v| v.clone())?;
        self.end_merge();
        Ok(())
    }

    /// Text being typed is shown straight, so that the caret is in it.
    pub(crate) fn straight(&self) -> Option<TextLoc> {
        let loc = self.editing_text()?;
        let body = self.presentation().text(loc)?;
        body.props.warp.as_ref().map(|_| loc)
    }
}

#[cfg(test)]
#[path = "fancy_tests.rs"]
mod tests;
