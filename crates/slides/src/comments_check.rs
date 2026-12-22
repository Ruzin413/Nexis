//! The accessibility check: what makes slides hard to follow with a screen
//! reader or poor eyesight, each with something that puts it right.

use std::collections::HashMap;

use ed_model::doc::{CharProp, Color, EffectiveChar, Inline, OBJECT};
use ed_model::slide_ops::SlideOp;
use ed_model::slides::{
    Background, Paint, Placeholder, PlaceholderKind, Presentation, Shape, ShapeId, ShapeKind,
    SlideError, SlideId, TextBody, TextLoc, Transform,
};
use ed_text::Shaper;

use crate::editor::SlideEditor;
use crate::scene::background_rgb;

#[derive(Clone, Debug, PartialEq)]
pub enum IssueKind {
    /// The slide has no title, or an empty one.
    NoTitle,
    /// Another slide before has the same title.
    SameTitle(String),
    /// A picture, chart or the like without alternative text.
    NoDescription,
    /// Text in this colour on that, by how many times as light.
    LowContrast { text: u32, back: u32, ratio: f32 },
    /// Read in the order the shapes are drawn, text comes before what is
    /// above it.
    ReadingOrder,
    /// A table whose first row is not marked as its headings.
    NoHeaderRow,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Issue {
    pub slide: SlideId,
    pub shape: Option<ShapeId>,
    pub kind: IssueKind,
}

/// Relative luminance after WCAG 2.
fn luminance(rgb: u32) -> f32 {
    let part = |shift: u32| {
        let c = (rgb >> shift & 0xFF) as f32 / 255.0;
        if c <= 0.03928 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0)
}

/// How many times as light one colour is as the other, from 1 to 21.
pub fn contrast(a: u32, b: u32) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn is_title(s: &Shape) -> bool {
    let kind = s.placeholder.as_ref().map(|p| &p.kind);
    matches!(
        kind,
        Some(PlaceholderKind::Title | PlaceholderKind::CenteredTitle)
    )
}

fn blank(t: Option<&TextBody>) -> bool {
    let empty = |s: &str| s.chars().all(|c| c.is_whitespace() || c == OBJECT);
    t.is_none_or(|t| {
        t.paragraphs.iter().all(|p| {
            empty(&p.text.text)
                && !p
                    .text
                    .objects
                    .iter()
                    .any(|o| matches!(o, Inline::Opaque(_)))
        })
    })
}

/// Marked in the file as saying nothing.
fn is_decoration(s: &Shape) -> bool {
    let origin = s.origin.as_deref().unwrap_or_default();
    origin.find(":decorative ").is_some_and(|at| {
        origin[at..].starts_with(r#":decorative "#) && {
            let tag = origin[at..].split('>').next().unwrap_or_default();
            tag.contains(r#"val="1""#) || tag.contains(r#"val="true""#)
        }
    })
}

fn needs_description(s: &Shape) -> bool {
    let shows = match &s.kind {
        ShapeKind::Picture(_) => true,
        // Said by the parts of a group; ink and the like are not.
        ShapeKind::Opaque(o) => {
            s.group.is_none() && !matches!(o.kind.as_str(), "table" | "unknown")
        }
        _ => false,
    };
    shows && s.description.trim().is_empty() && !is_decoration(s)
}

/// What is read aloud on a slide, with its place.
fn read_aloud(pres: &Presentation, slide: SlideId, s: &Shape) -> Option<Transform> {
    let footer = s.placeholder.as_ref().is_some_and(|p| p.kind.is_footer());
    let says = match &s.kind {
        ShapeKind::Auto(_) => !blank(s.text()),
        _ => true,
    };
    (says && !footer).then(|| pres.shape_transform(slide, s.id))?
}

fn overlap(a: &Transform, b: &Transform) -> bool {
    a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
}

/// Whether `a` is wholly above `b` and shares some of its width.
fn above(a: &Transform, b: &Transform) -> bool {
    a.y + a.height <= b.y && a.x < b.x + b.width && b.x < a.x + a.width
}

/// The shapes in the order they are best read: the title, then down the
/// slide. Shapes that cover each other stay in order, as they would look
/// different. `None` when the order does as it is.
fn better_order(pres: &Presentation, slide: SlideId) -> Option<Vec<ShapeId>> {
    let shapes = &pres.slide(slide)?.shapes;
    let read: Vec<Option<Transform>> = shapes.iter().map(|s| read_aloud(pres, slide, s)).collect();
    let titles: Vec<bool> = shapes.iter().map(is_title).collect();
    let comes_first = |i: usize, j: usize| match (&read[i], &read[j]) {
        (Some(a), Some(b)) => (titles[i] && !titles[j]) || (!titles[j] && above(a, b)),
        _ => false,
    };
    let n = shapes.len();
    let wrong = |order: &[usize]| {
        let pairs = (0..n).flat_map(|i| (i + 1..n).map(move |j| (i, j)));
        pairs
            .filter(|(i, j)| comes_first(order[*j], order[*i]))
            .count()
    };
    let now: Vec<usize> = (0..n).collect();
    let wrong_now = wrong(&now);
    if wrong_now == 0 {
        return None;
    }
    let place: Vec<Option<Transform>> = shapes
        .iter()
        .map(|s| pres.shape_transform(slide, s.id))
        .collect();
    let covers = |i: usize, j: usize| match (&place[i], &place[j]) {
        (Some(a), Some(b)) => overlap(a, b),
        _ => true,
    };
    let mut left = now;
    let mut order = Vec::with_capacity(n);
    while !left.is_empty() {
        let free = |k: &usize| !left[..*k].iter().any(|i| covers(*i, left[*k]));
        // A shape that says nothing stays as far back as it was.
        let key = |k: &usize| {
            let i = left[*k];
            let t = place[i].unwrap_or_default();
            (read[i].is_some(), !titles[i], t.y, t.x)
        };
        let k = (0..left.len()).filter(free).min_by_key(key)?;
        order.push(left.remove(k));
    }
    (wrong(&order) < wrong_now).then(|| order.iter().map(|i| shapes[*i].id).collect())
}

/// What is behind a shape's text, if it is one colour.
fn behind(pres: &Presentation, slide: SlideId, shape: ShapeId, index: usize) -> Option<u32> {
    let plain = |id: ShapeId| match pres.shape_fill(slide, id) {
        Paint::Solid(c) => Some(Some(c)),
        Paint::None => Some(None),
        Paint::Other => None,
    };
    if let Some(c) = plain(shape)? {
        return Some(c);
    }
    // The nearest shape below that the text is on.
    let at = pres.shape_transform(slide, shape)?;
    for s in pres.slide(slide)?.shapes[..index].iter().rev() {
        let Some(t) = pres
            .shape_transform(slide, s.id)
            .filter(|t| overlap(t, &at))
        else {
            continue;
        };
        if !matches!(s.kind, ShapeKind::Auto(_)) {
            return None;
        }
        if let Some(c) = plain(s.id)? {
            let inside = t.x <= at.x
                && t.y <= at.y
                && t.x + t.width >= at.x + at.width
                && t.y + t.height >= at.y + at.height;
            return inside.then_some(c);
        }
    }
    let one_color = match pres.background(slide) {
        Background::Solid(_) | Background::Inherit => true,
        // A reference to the theme's plain fill.
        Background::Other(raw) => {
            pres.background_detail(slide).is_none() && raw.contains(r#"idx="1001""#)
        }
    };
    one_color.then(|| background_rgb(pres, slide))
}

/// The hardest to read of a shape's text.
fn low_contrast(pres: &Presentation, loc: TextLoc, back: u32) -> Option<IssueKind> {
    let body = pres.text(loc)?;
    let mut worst: Option<IssueKind> = None;
    let mut least = f32::MAX;
    for (i, p) in body.paragraphs.iter().enumerate() {
        let mut at = 0;
        for span in &p.text.spans {
            let start = at;
            at += span.len;
            let text = p.text.text.get(start..at).unwrap_or_default();
            if text.trim().is_empty() {
                continue;
            }
            let Ok(c) = pres.char_format(loc.at(i, at)) else {
                continue;
            };
            if let Some(ratio) = too_low(&c, back).filter(|r| *r < least) {
                least = ratio;
                worst = Some(IssueKind::LowContrast {
                    text: text_color(&c),
                    back,
                    ratio,
                });
            }
        }
    }
    worst
}

fn text_color(c: &EffectiveChar) -> u32 {
    c.color.unwrap_or(0) & 0xFF_FFFF
}

/// The contrast of text on `back` when WCAG 2 (level AA) asks for more;
/// large text, from 18 points or 14 in bold, needs less.
fn too_low(c: &EffectiveChar, back: u32) -> Option<f32> {
    let large = c.size >= 36 || (c.bold && c.size >= 28);
    let ratio = contrast(text_color(c), back);
    (ratio < if large { 3.0 } else { 4.5 }).then_some(ratio)
}

/// What to look at on one slide, but for titles used twice.
pub fn check_slide(pres: &Presentation, slide: SlideId) -> Vec<Issue> {
    let mut out = Vec::new();
    let Some(s) = pres.slide(slide) else {
        return out;
    };
    let mut add = |shape, kind| out.push(Issue { slide, shape, kind });
    let title = s.shapes.iter().find(|x| is_title(x));
    if title.is_none_or(|t| blank(t.text())) {
        add(title.map(|t| t.id), IssueKind::NoTitle);
    }
    for (i, x) in s.shapes.iter().enumerate() {
        x.visit(&mut |x| {
            if needs_description(x) {
                add(Some(x.id), IssueKind::NoDescription);
            }
        });
        if let Some(t) = x.table()
            && t.rows.len() > 1
            && !t.options.iter().any(|o| o == "firstRow")
        {
            add(Some(x.id), IssueKind::NoHeaderRow);
        }
        if !blank(x.text())
            && let Some(back) = behind(pres, slide, x.id, i)
            && let Some(kind) = low_contrast(pres, TextLoc::shape(slide, x.id), back)
        {
            add(Some(x.id), kind);
        }
    }
    if better_order(pres, slide).is_some() {
        add(None, IssueKind::ReadingOrder);
    }
    out
}

/// What to look at in the whole presentation, slide by slide.
pub fn check(pres: &Presentation) -> Vec<Issue> {
    let mut titles: HashMap<String, usize> = HashMap::new();
    let mut out = Vec::new();
    for &slide in pres.slide_ids() {
        out.extend(check_slide(pres, slide));
        let title = pres.slide(slide).and_then(|s| s.title());
        let title = title.map(|t| t.trim().to_string());
        if let Some(t) = title.filter(|t| !t.is_empty()) {
            let used = titles.entry(t.clone()).or_default();
            *used += 1;
            if *used > 1 {
                let shapes = &pres.slide(slide).expect("listed").shapes;
                let shape = shapes.iter().find(|s| is_title(s)).map(|s| s.id);
                out.push(Issue {
                    slide,
                    shape,
                    kind: IssueKind::SameTitle(t),
                });
            }
        }
    }
    out
}

impl<S: Shaper> SlideEditor<S> {
    /// Shows what an issue is about.
    pub fn show_issue(&mut self, issue: &Issue) {
        if let Some(i) = self.presentation().slide_index(issue.slide) {
            self.go_to(i);
        }
        self.select_shapes(issue.shape.into_iter().collect());
    }

    /// Puts one issue right, as one undo step. A missing title gets a place
    /// with the caret in it; a missing description needs
    /// [`SlideEditor::describe`].
    pub fn fix_issue(&mut self, issue: &Issue) -> Result<(), SlideError> {
        self.show_issue(issue);
        let slide = issue.slide;
        if self.presentation().slide(slide).is_none() {
            return Ok(());
        }
        let shape = issue.shape;
        match &issue.kind {
            IssueKind::NoTitle => self.fix_title(slide, shape),
            IssueKind::NoDescription => Ok(()),
            IssueKind::SameTitle(title) => {
                let Some(shape) = shape else { return Ok(()) };
                let used = self.titles_like(title);
                let n = (2..).find(|n| !used.contains(&format!("{title} ({n})")));
                let loc = TextLoc::shape(slide, shape);
                let Some(body) = self.presentation().text(loc) else {
                    return Ok(());
                };
                let last = body.paragraphs.len().saturating_sub(1);
                let end = body.paragraphs.get(last).map_or(0, |p| p.text.len());
                self.edit_text_at(loc.at(last, end));
                self.paste_text(&format!(" ({})", n.unwrap_or(2)), None)
            }
            IssueKind::LowContrast { back, .. } => {
                let Some(shape) = shape else { return Ok(()) };
                self.fix_contrast(TextLoc::shape(slide, shape), *back)
            }
            IssueKind::ReadingOrder => {
                let Some(order) = better_order(self.presentation(), slide) else {
                    return Ok(());
                };
                let ops = order
                    .iter()
                    .enumerate()
                    .map(|(index, id)| SlideOp::ReorderShape {
                        slide,
                        shape: *id,
                        index,
                    });
                let ops = ops.collect();
                self.edit("Reading order", None, ops, |_, v| v.clone())
            }
            IssueKind::NoHeaderRow => {
                let table = shape.and_then(|x| self.presentation().shape(slide, x)?.table());
                let (Some(shape), Some(mut table)) = (shape, table.cloned()) else {
                    return Ok(());
                };
                table.options.push("firstRow".into());
                let op = SlideOp::SetTable {
                    slide,
                    shape,
                    table: Box::new(table),
                };
                self.edit("Header row", None, vec![op], |_, v| v.clone())
            }
        }
    }

    fn titles_like(&self, title: &str) -> Vec<String> {
        let pres = self.presentation();
        let titles = pres
            .slide_ids()
            .iter()
            .filter_map(|s| pres.slide(*s)?.title());
        titles.filter(|t| t.trim().starts_with(title)).collect()
    }

    fn fix_title(&mut self, slide: SlideId, shape: Option<ShapeId>) -> Result<(), SlideError> {
        if let Some(shape) = shape {
            self.edit_text_at(TextLoc::shape(slide, shape).at(0, 0));
            return Ok(());
        }
        let pres = &self.deck.pres;
        let layout = pres.slide(slide).and_then(|s| pres.layouts.get(&s.layout));
        let like = layout.and_then(|l| l.shapes.iter().find(|s| is_title(s)));
        let placeholder = like.and_then(|s| s.placeholder.clone());
        let size = pres.size;
        let place = Transform::new(
            size.width / 20,
            size.height / 40,
            size.width * 9 / 10,
            size.height / 8,
        );
        let id = self.deck.pres.new_shape_id();
        let mut new = Shape::text_box(id, place, "");
        new.name = format!("Title {}", id.0);
        if placeholder.is_some() {
            new.transform = None;
        }
        new.placeholder = Some(placeholder.unwrap_or(Placeholder {
            kind: PlaceholderKind::Title,
            index: 0,
        }));
        if let ShapeKind::Auto(a) = &mut new.kind {
            a.text_box = false;
        }
        let op = SlideOp::InsertShape {
            slide,
            index: 0,
            shape: Box::new(new),
        };
        self.edit("Add title", None, vec![op], |_, v| v.clone())?;
        self.edit_text_at(TextLoc::shape(slide, id).at(0, 0));
        Ok(())
    }

    /// Black or white for the text that is hard to read on `back`.
    fn fix_contrast(&mut self, loc: TextLoc, back: u32) -> Result<(), SlideError> {
        let ink = match contrast(0xFF_FFFF, back) > contrast(0, back) {
            true => 0xFF_FFFF,
            false => 0,
        };
        let pres = self.presentation();
        let mut ops = Vec::new();
        for (i, p) in pres
            .text(loc)
            .iter()
            .flat_map(|b| b.paragraphs.iter().enumerate())
        {
            let mut at = 0;
            for span in &p.text.spans {
                let start = at;
                at += span.len;
                let now = pres.char_format(loc.at(i, at));
                if now.is_ok_and(|c| too_low(&c, back).is_some()) {
                    ops.push(SlideOp::FormatText {
                        at: loc.at(i, start),
                        len: span.len,
                        props: vec![CharProp::Color(Some(Color::Rgb(ink)))],
                    });
                }
            }
        }
        self.edit("Text colour", None, ops, |_, v| v.clone())
    }

    /// The alternative text of the one selected shape.
    pub fn description(&self) -> Option<&str> {
        let [id] = self.selected_shapes() else {
            return None;
        };
        let slide = self.presentation().slide(self.current_slide()?)?;
        slide.find_shape(*id).map(|s| s.description.as_str())
    }

    /// Gives the one selected shape its alternative text.
    pub fn describe(&mut self, text: &str) -> Result<(), SlideError> {
        let (Some(slide), [shape]) = (self.current_slide(), self.selected_shapes()) else {
            return Ok(());
        };
        let text: String = text
            .trim()
            .chars()
            .filter(|c| ed_model::slides::slide_char(*c))
            .collect();
        if self.description() == Some(text.as_str()) {
            return Ok(());
        }
        let op = SlideOp::SetDescription {
            slide,
            shape: *shape,
            text,
        };
        self.edit("Alternative text", None, vec![op], |_, v| v.clone())
    }
}

#[cfg(test)]
#[path = "comments_check_tests.rs"]
mod tests;
