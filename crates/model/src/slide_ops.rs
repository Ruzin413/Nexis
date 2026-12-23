//! Presentation operations: [`Document`] and [`Inspect`] for
//! [`Presentation`].
//!
//! Every operation returns its exact inverse. Operations that create slides
//! or shapes carry the new ids, so redoing one or accepting a suggestion
//! makes the same ids again.

use std::collections::HashMap;

use crate::doc::{CharFormat, CharProp, Emu, RichText, Span, Theme};
use crate::history::Document;
use crate::slides::*;
use crate::suggest::Inspect;

mod arrange;
mod comments;
mod headers;
mod masters;
mod pages;
mod placed;
mod sections;
mod size;

pub use arrange::*;
pub use pages::{LayoutPage, MasterPage, MasterPages};
pub use size::{Rescale, Resized};

#[derive(Clone, Debug, PartialEq)]
// Lists of operations are short, and the long ones are of small variants.
#[allow(clippy::large_enum_variant)]
pub enum SlideOp {
    /// Inserts a slide at `index` into `section` (which must be `None`
    /// exactly when there are no sections).
    InsertSlide {
        index: usize,
        section: Option<usize>,
        id: SlideId,
        slide: Box<Slide>,
    },
    DeleteSlide {
        id: SlideId,
    },
    /// Moves a slide so that it ends at `index`, in `section`.
    MoveSlide {
        id: SlideId,
        index: usize,
        section: Option<usize>,
    },
    SetBackground {
        slide: SlideId,
        background: Background,
    },
    SetHidden {
        slide: SlideId,
        hidden: bool,
    },
    /// Inserts a shape at `index` in drawing order (0 is at the back).
    InsertShape {
        slide: SlideId,
        index: usize,
        shape: Box<Shape>,
    },
    DeleteShape {
        slide: SlideId,
        shape: ShapeId,
    },
    /// Moves a shape to `index` in drawing order.
    ReorderShape {
        slide: SlideId,
        shape: ShapeId,
        index: usize,
    },
    /// Moves, resizes or rotates a shape; `None` returns a placeholder to
    /// its layout's position.
    SetTransform {
        slide: SlideId,
        shape: ShapeId,
        transform: Option<Transform>,
    },
    SetFill {
        slide: SlideId,
        shape: ShapeId,
        fill: Option<Fill>,
    },
    SetOutline {
        slide: SlideId,
        shape: ShapeId,
        outline: Option<Outline>,
    },
    InsertText {
        at: TextPos,
        text: RichText,
    },
    DeleteText {
        at: TextPos,
        len: usize,
    },
    /// Changes properties of the text in `at .. at + len`.
    FormatText {
        at: TextPos,
        len: usize,
        props: Vec<CharProp>,
    },
    /// Gives the text from `at` on exactly these runs, as far as they reach.
    SetSpans {
        at: TextPos,
        spans: Vec<Span>,
    },
    FormatParagraph {
        loc: TextLoc,
        para: usize,
        props: Vec<SlideParaProp>,
    },
    SetParaFormat {
        loc: TextLoc,
        para: usize,
        format: SlideParaFormat,
    },
    /// Sets the formatting of a paragraph's mark.
    SetParaEnd {
        loc: TextLoc,
        para: usize,
        end: CharFormat,
    },
    /// Moves the text after `at` into a new paragraph that follows. The new
    /// paragraph gets `format` (paragraph and mark), or the split one's.
    SplitParagraph {
        at: TextPos,
        format: Option<Box<(SlideParaFormat, CharFormat)>>,
    },
    /// Appends paragraph `para + 1` to `para` and removes it.
    JoinParagraph {
        loc: TextLoc,
        para: usize,
    },
    /// Replaces a shape's or cell's whole text; `None` removes a shape's
    /// text (a cell always has text).
    SetText {
        loc: TextLoc,
        body: Option<Box<TextBody>>,
    },
    /// Gives a slide this list of comments.
    SetComments {
        slide: SlideId,
        comments: Vec<Comment>,
    },
    /// Sets the speaker notes, one paragraph per line; `None` removes the
    /// notes page.
    SetNotes {
        slide: SlideId,
        notes: Option<String>,
    },
    /// Sets a background with what it holds; see
    /// [`SlideOp::fill_background`].
    SetBackgroundDetail {
        slide: SlideId,
        background: Background,
        detail: Option<FillDetail>,
    },
    /// Sets a fill with what it holds; see [`SlideOp::fill_shape`].
    SetFillDetail {
        slide: SlideId,
        shape: ShapeId,
        fill: Option<Fill>,
        detail: Option<FillDetail>,
    },
    SetShadow {
        slide: SlideId,
        shape: ShapeId,
        shadow: Option<ShadowSetting>,
    },
    /// Removes shapes, then inserts others in order, each at its final
    /// index: grouping and ungrouping.
    ReplaceShapes {
        slide: SlideId,
        remove: Vec<ShapeId>,
        insert: Vec<(usize, Shape)>,
    },
    SetCrop {
        slide: SlideId,
        shape: ShapeId,
        crop: Crop,
    },
    /// Another picture in the same place, or another clip behind it.
    SetPicture {
        slide: SlideId,
        shape: ShapeId,
        picture: Box<Picture>,
    },
    /// Every animation of the slide, in order.
    SetAnimations {
        slide: SlideId,
        animations: Vec<Animation>,
    },
    SetTransition {
        slide: SlideId,
        transition: Option<Transition>,
    },
    SetLink {
        slide: SlideId,
        shape: ShapeId,
        link: Option<ShapeLink>,
    },
    /// Another outline for an ordinary shape, or other adjust values.
    SetForm {
        slide: SlideId,
        shape: ShapeId,
        geometry: Geometry,
        form: Form,
    },
    /// The text that stands for a shape for those who cannot see it.
    SetDescription {
        slide: SlideId,
        shape: ShapeId,
        text: String,
    },
    /// What a shape takes from its theme.
    SetStyle {
        slide: SlideId,
        shape: ShapeId,
        style: Option<Box<ShapeStyle>>,
    },
    /// The name of a shape, and whether it is hidden.
    SetName {
        slide: SlideId,
        shape: ShapeId,
        name: String,
        hidden: bool,
    },
    /// Gives a chart another look or other numbers. `chart` is its part in
    /// the file and `data` the workbook behind it.
    SetChart {
        slide: SlideId,
        shape: ShapeId,
        chart: Option<ChartPart>,
        data: Option<ChartPart>,
    },
    /// Replaces a table's grid: rows, columns and cells.
    SetTable {
        slide: SlideId,
        shape: ShapeId,
        table: Box<SlideTable>,
    },
    /// Gives a master, and every slide made from it, other theme colours
    /// and fonts.
    SetTheme {
        master: MasterId,
        theme: Box<Theme>,
    },
    /// Whether title slides go without date, footer and number.
    SetNoTitleFooters(bool),
    /// Another slide size; see [`Presentation::resize_op`].
    Resize(Box<Resized>),
    /// The slide's layout and nothing else; see
    /// [`Presentation::layout_ops`].
    SetLayout {
        slide: SlideId,
        layout: LayoutId,
    },
    /// Every section, in order. Together they hold all slides, or there are
    /// none.
    SetSections(Vec<Section>),
    /// Changes masters and layouts, adds layouts and takes them away; see
    /// [`Presentation::take_master_deck`].
    SetPages(Box<MasterPages>),
    /// How the presentation is shown, with its custom shows.
    SetShow(Box<ShowSettings>),
}

impl SlideOp {
    /// Fills a slide's background with a gradient or a picture.
    pub fn fill_background(slide: SlideId, detail: FillDetail) -> SlideOp {
        SlideOp::SetBackgroundDetail {
            slide,
            background: Background::Other("".into()),
            detail: Some(detail),
        }
    }

    /// Fills a shape with a gradient or a picture.
    pub fn fill_shape(slide: SlideId, shape: ShapeId, detail: FillDetail) -> SlideOp {
        SlideOp::SetFillDetail {
            slide,
            shape,
            fill: Some(Fill::Other("".into())),
            detail: Some(detail),
        }
    }
}

/// A fill or background with its detail: `other` is its markup when it is
/// one the model keeps as markup.
fn check_fill(other: Option<&str>, detail: Option<&FillDetail>) -> Result<(), SlideError> {
    match (other, detail) {
        // A plain color with its opacity.
        (None, Some(d)) if d.one_color().is_some() => Ok(()),
        (None, Some(_)) => Err(SlideError::BadFill),
        (Some(""), None) => Err(SlideError::BadFill),
        _ => Ok(()),
    }
}

fn fill_markup(fill: Option<&Fill>) -> Option<&str> {
    match fill {
        Some(Fill::Other(raw)) => Some(raw),
        _ => None,
    }
}

fn background_markup(b: &Background) -> Option<&str> {
    match b {
        Background::Other(raw) => Some(raw),
        _ => None,
    }
}

impl Document for Presentation {
    type Op = SlideOp;
    type Error = SlideError;

    fn apply(&mut self, op: &SlideOp) -> Result<SlideOp, SlideError> {
        match op {
            SlideOp::InsertSlide {
                index,
                section,
                id,
                slide,
            } => {
                self.insert_slide(*index, *section, *id, (**slide).clone())?;
                Ok(SlideOp::DeleteSlide { id: *id })
            }
            SlideOp::DeleteSlide { id } => {
                let (index, section, slide) = self.remove_slide(*id)?;
                Ok(SlideOp::InsertSlide {
                    index,
                    section,
                    id: *id,
                    slide: Box::new(slide),
                })
            }
            SlideOp::MoveSlide { id, index, section } => self.move_slide(*id, *index, *section),
            SlideOp::SetBackground { slide, background } => {
                let s = self.slide(*slide).ok_or(SlideError::NoSlide(*slide))?;
                // The same background again keeps what it holds.
                let detail = (s.background == *background)
                    .then(|| s.background_detail.clone())
                    .flatten();
                self.set_background(*slide, background, detail)
            }
            SlideOp::SetBackgroundDetail {
                slide,
                background,
                detail,
            } => self.set_background(*slide, background, detail.clone()),
            SlideOp::SetNotes { slide, notes } => {
                if let Some(c) = notes
                    .iter()
                    .flat_map(|n| n.chars())
                    .find(|c| !slide_char(*c))
                {
                    return Err(SlideError::BadChar(c));
                }
                let s = self.slide_mut(*slide)?;
                let old = std::mem::replace(&mut s.notes, notes.clone());
                Ok(SlideOp::SetNotes {
                    slide: *slide,
                    notes: old,
                })
            }
            SlideOp::SetComments { slide, comments } => {
                if let Some(c) = comments::bad_char(comments) {
                    return Err(SlideError::BadChar(c));
                }
                let s = self.slide_mut(*slide)?;
                let old = std::mem::replace(&mut s.comments, comments.clone());
                Ok(SlideOp::SetComments {
                    slide: *slide,
                    comments: old,
                })
            }
            SlideOp::SetAnimations { slide, animations } => {
                if animations.len() > MAX_ANIMATIONS {
                    return Err(SlideError::BadIndex(animations.len()));
                }
                animations.iter().try_for_each(Animation::check)?;
                let s = self.slide_mut(*slide)?;
                Ok(SlideOp::SetAnimations {
                    slide: *slide,
                    animations: std::mem::replace(&mut s.animations, animations.clone()),
                })
            }
            SlideOp::SetTransition { slide, transition } => {
                let sound = transition.as_ref().and_then(|t| t.sound.as_ref());
                if let Some(key) = sound.and_then(TransitionSound::media)
                    && !self.media.contains_key(key)
                {
                    return Err(SlideError::NoMedia(key.into()));
                }
                let s = self.slide_mut(*slide)?;
                let old = std::mem::replace(&mut s.transition, transition.clone());
                Ok(SlideOp::SetTransition {
                    slide: *slide,
                    transition: old,
                })
            }
            SlideOp::SetHidden { slide, hidden } => {
                let s = self.slide_mut(*slide)?;
                let old = std::mem::replace(&mut s.hidden, *hidden);
                Ok(SlideOp::SetHidden {
                    slide: *slide,
                    hidden: old,
                })
            }
            SlideOp::InsertShape {
                slide,
                index,
                shape,
            } => self.insert_shape(*slide, *index, shape),
            SlideOp::DeleteShape { slide, shape } => {
                let s = self.slide_mut(*slide)?;
                let index = s
                    .shape_index(*shape)
                    .ok_or(SlideError::NoShape(*slide, *shape))?;
                let removed = s.shapes.remove(index);
                Ok(SlideOp::InsertShape {
                    slide: *slide,
                    index,
                    shape: Box::new(removed),
                })
            }
            SlideOp::ReorderShape {
                slide,
                shape,
                index,
            } => {
                let s = self.slide_mut(*slide)?;
                let from = s
                    .shape_index(*shape)
                    .ok_or(SlideError::NoShape(*slide, *shape))?;
                if *index >= s.shapes.len() {
                    return Err(SlideError::BadIndex(*index));
                }
                let x = s.shapes.remove(from);
                s.shapes.insert(*index, x);
                Ok(SlideOp::ReorderShape {
                    slide: *slide,
                    shape: *shape,
                    index: from,
                })
            }
            SlideOp::SetTransform {
                slide,
                shape,
                transform,
            } => {
                if let Some(t) = transform
                    && (t.width < 0 || t.height < 0)
                {
                    return Err(SlideError::BadSize(t.width, t.height));
                }
                let s = self.shape_mut(*slide, *shape)?;
                let old = std::mem::replace(&mut s.transform, *transform);
                Ok(SlideOp::SetTransform {
                    slide: *slide,
                    shape: *shape,
                    transform: old,
                })
            }
            SlideOp::SetFill { slide, shape, fill } => {
                let s = self.drawn_shape_mut(*slide, *shape)?;
                let detail = (s.fill == *fill).then(|| s.fill_detail.clone()).flatten();
                self.set_fill(*slide, *shape, fill, detail)
            }
            SlideOp::SetFillDetail {
                slide,
                shape,
                fill,
                detail,
            } => self.set_fill(*slide, *shape, fill, detail.clone()),
            SlideOp::SetShadow {
                slide,
                shape,
                shadow,
            } => {
                let s = self.drawn_shape_mut(*slide, *shape)?;
                let old = std::mem::replace(&mut s.shadow, shadow.clone());
                Ok(SlideOp::SetShadow {
                    slide: *slide,
                    shape: *shape,
                    shadow: old,
                })
            }
            SlideOp::SetCrop { slide, shape, crop } => {
                let sides = [(crop.left, crop.right), (crop.top, crop.bottom)];
                // Something of the picture must be left.
                if sides.iter().any(|(a, b)| a.saturating_add(*b) >= 100_000) {
                    return Err(SlideError::NotEditable(*shape));
                }
                let ShapeKind::Picture(p) = &mut self.shape_mut(*slide, *shape)?.kind else {
                    return Err(SlideError::NotEditable(*shape));
                };
                Ok(SlideOp::SetCrop {
                    slide: *slide,
                    shape: *shape,
                    crop: std::mem::replace(&mut p.crop, *crop),
                })
            }
            SlideOp::SetPicture {
                slide,
                shape,
                picture,
            } => {
                let c = &picture.crop;
                let sides = [(c.left, c.right), (c.top, c.bottom)];
                if sides.iter().any(|(a, b)| a.saturating_add(*b) >= 100_000)
                    || picture.clip.as_ref().is_some_and(|c| !c.check())
                {
                    return Err(SlideError::NotEditable(*shape));
                }
                let clip = picture.clip.as_deref().and_then(Clip::media);
                for key in [Some(picture.media.as_str()), clip].into_iter().flatten() {
                    if !self.media.contains_key(key) {
                        return Err(SlideError::NoMedia(key.into()));
                    }
                }
                let ShapeKind::Picture(p) = &mut self.shape_mut(*slide, *shape)?.kind else {
                    return Err(SlideError::NotEditable(*shape));
                };
                Ok(SlideOp::SetPicture {
                    slide: *slide,
                    shape: *shape,
                    picture: Box::new(std::mem::replace(p, (**picture).clone())),
                })
            }
            SlideOp::ReplaceShapes {
                slide,
                remove,
                insert,
            } => self.replace_shapes(*slide, remove, insert),
            SlideOp::SetLink { slide, shape, link } => {
                if let Some(l) = link {
                    l.check()?;
                }
                let s = self.shape_mut(*slide, *shape)?;
                if let ShapeKind::Opaque(o) = &s.kind
                    && matches!(o.kind.as_str(), "alternate content" | "ink" | "unknown")
                {
                    return Err(SlideError::NotEditable(*shape));
                }
                let old = std::mem::replace(&mut s.link, link.clone());
                Ok(SlideOp::SetLink {
                    slide: *slide,
                    shape: *shape,
                    link: old,
                })
            }
            SlideOp::SetForm {
                slide,
                shape,
                geometry,
                form,
            } => {
                let s = self.shape_mut(*slide, *shape)?;
                let drawn = form.custom.is_some() == (*geometry == Geometry::Custom);
                let ShapeKind::Auto(a) = &mut s.kind else {
                    return Err(SlideError::NotEditable(*shape));
                };
                // A line keeps being one in the file, and so does a shape.
                if !drawn || !form.check() {
                    return Err(SlideError::NotEditable(*shape));
                }
                Ok(SlideOp::SetForm {
                    slide: *slide,
                    shape: *shape,
                    geometry: std::mem::replace(&mut a.geometry, geometry.clone()),
                    form: std::mem::replace(&mut s.form, form.clone()),
                })
            }
            SlideOp::SetDescription { slide, shape, text } => {
                if let Some(c) = text.chars().find(|c| !slide_char(*c)) {
                    return Err(SlideError::BadChar(c));
                }
                let s = self.shape_mut(*slide, *shape)?;
                Ok(SlideOp::SetDescription {
                    slide: *slide,
                    shape: *shape,
                    text: std::mem::replace(&mut s.description, text.clone()),
                })
            }
            SlideOp::SetStyle {
                slide,
                shape,
                style,
            } => {
                let s = self.shape_mut(*slide, *shape)?;
                if !matches!(s.kind, ShapeKind::Auto(_)) {
                    return Err(SlideError::NotEditable(*shape));
                }
                let old = std::mem::replace(&mut s.style, style.as_deref().cloned());
                Ok(SlideOp::SetStyle {
                    slide: *slide,
                    shape: *shape,
                    style: old.map(Box::new),
                })
            }
            SlideOp::SetName {
                slide,
                shape,
                name,
                hidden,
            } => {
                if let Some(c) = name.chars().find(|c| !slide_char(*c)) {
                    return Err(SlideError::BadChar(c));
                }
                let s = self.shape_mut(*slide, *shape)?;
                Ok(SlideOp::SetName {
                    slide: *slide,
                    shape: *shape,
                    name: std::mem::replace(&mut s.name, name.clone()),
                    hidden: std::mem::replace(&mut s.hidden, *hidden),
                })
            }
            SlideOp::SetChart {
                slide,
                shape,
                chart,
                data,
            } => {
                let s = self.shape_mut(*slide, *shape)?;
                if !matches!(&s.kind, ShapeKind::Opaque(o) if o.kind == "chart") {
                    return Err(SlideError::NotEditable(*shape));
                }
                Ok(SlideOp::SetChart {
                    slide: *slide,
                    shape: *shape,
                    chart: std::mem::replace(&mut s.chart, chart.clone()),
                    data: std::mem::replace(&mut s.chart_data, data.clone()),
                })
            }
            SlideOp::SetTable {
                slide,
                shape,
                table,
            } => {
                table.check()?;
                let s = self.shape_mut(*slide, *shape)?;
                let ShapeKind::Table(now) = &mut s.kind else {
                    return Err(SlideError::NotEditable(*shape));
                };
                let old = std::mem::replace(now, (**table).clone());
                Ok(SlideOp::SetTable {
                    slide: *slide,
                    shape: *shape,
                    table: Box::new(old),
                })
            }
            SlideOp::SetTheme { master, theme } => {
                let m = self
                    .masters
                    .get_mut(master)
                    .ok_or(SlideError::NoMaster(*master))?;
                let old = std::mem::replace(&mut m.theme, (**theme).clone());
                Ok(SlideOp::SetTheme {
                    master: *master,
                    theme: Box::new(old),
                })
            }
            SlideOp::SetOutline {
                slide,
                shape,
                outline,
            } => {
                let s = self.drawn_shape_mut(*slide, *shape)?;
                let old = std::mem::replace(&mut s.outline, outline.clone());
                Ok(SlideOp::SetOutline {
                    slide: *slide,
                    shape: *shape,
                    outline: old,
                })
            }
            SlideOp::InsertText { at, text } => {
                self.check_text_pos(*at)?;
                check_para(&SlidePara {
                    text: text.clone(),
                    ..SlidePara::default()
                })?;
                let p = self.para_mut(at.loc, at.para)?;
                p.text.insert(at.offset, text.clone());
                Ok(SlideOp::DeleteText {
                    at: *at,
                    len: text.len(),
                })
            }
            SlideOp::DeleteText { at, len } => {
                let end = self.check_range(*at, *len)?;
                let p = self.para_mut(at.loc, at.para)?;
                let removed = p.text.remove(at.offset..end);
                Ok(SlideOp::InsertText {
                    at: *at,
                    text: removed,
                })
            }
            SlideOp::FormatText { at, len, props } => {
                let end = self.check_range(*at, *len)?;
                let p = self.para_mut(at.loc, at.para)?;
                let old = p.text.slice(at.offset..end).spans;
                let mut new = old.clone();
                for s in &mut new {
                    for prop in props {
                        s.format.apply(prop);
                    }
                }
                replace_spans(&mut p.text, at.offset, end, new);
                Ok(SlideOp::SetSpans {
                    at: *at,
                    spans: old,
                })
            }
            SlideOp::SetSpans { at, spans } => {
                let len = spans
                    .iter()
                    .try_fold(0usize, |a, s| a.checked_add(s.len))
                    .ok_or(SlideError::BadOffset {
                        para: at.para,
                        offset: usize::MAX,
                    })?;
                let end = self.check_range(*at, len)?;
                let p = self.para_mut(at.loc, at.para)?;
                let mut edge = at.offset;
                for s in spans {
                    edge += s.len;
                    if s.len == 0 || !p.text.text.is_char_boundary(edge) {
                        return Err(SlideError::BadOffset {
                            para: at.para,
                            offset: edge,
                        });
                    }
                }
                let old = p.text.slice(at.offset..end).spans;
                replace_spans(&mut p.text, at.offset, end, spans.clone());
                Ok(SlideOp::SetSpans {
                    at: *at,
                    spans: old,
                })
            }
            SlideOp::FormatParagraph { loc, para, props } => {
                let p = self.para_mut(*loc, *para)?;
                let mut format = p.format.clone();
                for prop in props {
                    format.apply(prop);
                }
                check_level(format.level)?;
                let old = std::mem::replace(&mut p.format, format);
                Ok(SlideOp::SetParaFormat {
                    loc: *loc,
                    para: *para,
                    format: old,
                })
            }
            SlideOp::SetParaFormat { loc, para, format } => {
                check_level(format.level)?;
                let p = self.para_mut(*loc, *para)?;
                let old = std::mem::replace(&mut p.format, format.clone());
                Ok(SlideOp::SetParaFormat {
                    loc: *loc,
                    para: *para,
                    format: old,
                })
            }
            SlideOp::SetParaEnd { loc, para, end } => {
                let p = self.para_mut(*loc, *para)?;
                let old = std::mem::replace(&mut p.end, end.clone());
                Ok(SlideOp::SetParaEnd {
                    loc: *loc,
                    para: *para,
                    end: old,
                })
            }
            SlideOp::SplitParagraph { at, format } => {
                self.check_text_pos(*at)?;
                if let Some(f) = format {
                    check_level(f.0.level)?;
                }
                let body = self.text_mut(at.loc)?;
                let p = &mut body.paragraphs[at.para];
                let end = p.text.len();
                let tail = p.text.remove(at.offset..end);
                let (fmt, mark) = match format {
                    Some(f) => (f.0.clone(), f.1.clone()),
                    None => (p.format.clone(), p.end.clone()),
                };
                body.paragraphs.insert(
                    at.para + 1,
                    SlidePara {
                        text: tail,
                        format: fmt,
                        end: mark,
                    },
                );
                Ok(SlideOp::JoinParagraph {
                    loc: at.loc,
                    para: at.para,
                })
            }
            SlideOp::JoinParagraph { loc, para } => {
                let body = self.text_mut(*loc)?;
                if *para >= body.paragraphs.len() {
                    return Err(SlideError::NoParagraph(*loc, *para));
                }
                if *para + 1 >= body.paragraphs.len() {
                    return Err(SlideError::NothingToJoin(*para));
                }
                let second = body.paragraphs.remove(para + 1);
                let first = &mut body.paragraphs[*para];
                let len = first.text.len();
                first.text.append(second.text);
                Ok(SlideOp::SplitParagraph {
                    at: loc.at(*para, len),
                    format: Some(Box::new((second.format, second.end))),
                })
            }
            SlideOp::SetText { loc, body } => self.set_text(*loc, body.as_deref()),
            SlideOp::SetSections(all) => self.replace_sections(all),
            SlideOp::SetLayout { slide, layout } => {
                if !self.layouts.contains_key(layout) {
                    return Err(SlideError::NoLayout(*layout));
                }
                let s = self.slide_mut(*slide)?;
                Ok(SlideOp::SetLayout {
                    slide: *slide,
                    layout: std::mem::replace(&mut s.layout, *layout),
                })
            }
            SlideOp::Resize(to) => self.resize(to),
            SlideOp::SetPages(to) => self.set_pages(to),
            SlideOp::SetShow(to) => {
                to.check()?;
                let old = std::mem::replace(&mut self.show, (**to).clone());
                Ok(SlideOp::SetShow(Box::new(old)))
            }
            SlideOp::SetNoTitleFooters(on) => Ok(SlideOp::SetNoTitleFooters(std::mem::replace(
                &mut self.no_title_footers,
                *on,
            ))),
        }
    }
}

impl Presentation {
    fn set_background(
        &mut self,
        slide: SlideId,
        background: &Background,
        detail: Option<FillDetail>,
    ) -> Result<SlideOp, SlideError> {
        check_fill(background_markup(background), detail.as_ref())?;
        if let Some(d) = &detail {
            self.check_detail(d)?;
        }
        let s = self.slide_mut(slide)?;
        let background = std::mem::replace(&mut s.background, background.clone());
        let detail = std::mem::replace(&mut s.background_detail, detail);
        // `SetBackground` with the one that is there keeps its detail.
        let same = s.background == background;
        Ok(match detail {
            None if !same => SlideOp::SetBackground { slide, background },
            detail => SlideOp::SetBackgroundDetail {
                slide,
                background,
                detail,
            },
        })
    }

    fn set_fill(
        &mut self,
        slide: SlideId,
        shape: ShapeId,
        fill: &Option<Fill>,
        detail: Option<FillDetail>,
    ) -> Result<SlideOp, SlideError> {
        check_fill(fill_markup(fill.as_ref()), detail.as_ref())?;
        if let Some(d) = &detail {
            self.check_detail(d)?;
        }
        let s = self.drawn_shape_mut(slide, shape)?;
        let fill = std::mem::replace(&mut s.fill, fill.clone());
        let detail = std::mem::replace(&mut s.fill_detail, detail);
        // `SetFill` with the fill that is there keeps its detail.
        let same = s.fill == fill;
        Ok(match detail {
            None if !same => SlideOp::SetFill { slide, shape, fill },
            detail => SlideOp::SetFillDetail {
                slide,
                shape,
                fill,
                detail,
            },
        })
    }

    fn move_slide(
        &mut self,
        id: SlideId,
        index: usize,
        section: Option<usize>,
    ) -> Result<SlideOp, SlideError> {
        let (old_index, old_section, slide) = self.remove_slide(id)?;
        match self.insert_slide(index, section, id, slide.clone()) {
            Ok(()) => Ok(SlideOp::MoveSlide {
                id,
                index: old_index,
                section: old_section,
            }),
            Err(e) => {
                self.insert_slide(old_index, old_section, id, slide)
                    .expect("putting a slide back where it was");
                Err(e)
            }
        }
    }

    fn insert_shape(
        &mut self,
        slide: SlideId,
        index: usize,
        shape: &Shape,
    ) -> Result<SlideOp, SlideError> {
        self.check_shape(shape)?;
        let s = self.slides.get(&slide).ok_or(SlideError::NoSlide(slide))?;
        if s.shape(shape.id).is_some() {
            return Err(SlideError::IdInUse(shape.id.0));
        }
        if index > s.shapes.len() {
            return Err(SlideError::BadIndex(index));
        }
        self.reserve_shape(shape);
        self.slide_mut(slide)?.shapes.insert(index, shape.clone());
        Ok(SlideOp::DeleteShape {
            slide,
            shape: shape.id,
        })
    }

    fn shape_mut(&mut self, slide: SlideId, shape: ShapeId) -> Result<&mut Shape, SlideError> {
        self.slide_mut(slide)?
            .shapes
            .iter_mut()
            .find_map(|s| s.find_mut(shape))
            .ok_or(SlideError::NoShape(slide, shape))
    }

    /// A shape whose own fill and outline can change.
    fn drawn_shape_mut(
        &mut self,
        slide: SlideId,
        shape: ShapeId,
    ) -> Result<&mut Shape, SlideError> {
        let s = self.shape_mut(slide, shape)?;
        match s.kind {
            ShapeKind::Auto(_) | ShapeKind::Picture(_) => Ok(s),
            _ => Err(SlideError::NotEditable(shape)),
        }
    }

    fn text_mut(&mut self, loc: TextLoc) -> Result<&mut TextBody, SlideError> {
        let shape = self.shape_mut(loc.slide, loc.shape)?;
        let body = match (&mut shape.kind, loc.cell) {
            (ShapeKind::Auto(a), None) => a.text.as_mut(),
            (ShapeKind::Table(t), Some((r, c))) => t
                .rows
                .get_mut(r)
                .and_then(|row| row.cells.get_mut(c))
                .map(|cell| &mut cell.text),
            _ => None,
        };
        body.ok_or(SlideError::NoText(loc))
    }

    fn para_mut(&mut self, loc: TextLoc, para: usize) -> Result<&mut SlidePara, SlideError> {
        self.text_mut(loc)?
            .paragraphs
            .get_mut(para)
            .ok_or(SlideError::NoParagraph(loc, para))
    }

    /// Checks `at .. at + len` and returns its end.
    fn check_range(&self, at: TextPos, len: usize) -> Result<usize, SlideError> {
        let p = self.check_text_pos(at)?;
        at.offset
            .checked_add(len)
            .filter(|e| p.text.text.is_char_boundary(*e))
            .ok_or(SlideError::BadOffset {
                para: at.para,
                offset: at.offset.saturating_add(len),
            })
    }

    fn set_text(&mut self, loc: TextLoc, body: Option<&TextBody>) -> Result<SlideOp, SlideError> {
        if let Some(b) = body {
            b.check()?;
        }
        let shape = self.shape_mut(loc.slide, loc.shape)?;
        let old = match (&mut shape.kind, loc.cell) {
            (ShapeKind::Auto(a), None) => std::mem::replace(&mut a.text, body.cloned()),
            (ShapeKind::Table(t), Some((r, c))) => {
                let cell = t
                    .rows
                    .get_mut(r)
                    .and_then(|row| row.cells.get_mut(c))
                    .ok_or(SlideError::NoText(loc))?;
                let body = body.ok_or(SlideError::EmptyBody)?;
                Some(std::mem::replace(&mut cell.text, body.clone()))
            }
            _ => return Err(SlideError::NoText(loc)),
        };
        Ok(SlideOp::SetText {
            loc,
            body: old.map(Box::new),
        })
    }

    // -----------------------------------------------------------------------
    // Operations for common edits

    /// A new slide from a layout at `index`: it gets the layout's
    /// placeholders except date, footer and slide number, empty and in the
    /// layout's place.
    pub fn add_slide(&mut self, layout: LayoutId, index: usize) -> Result<SlideOp, SlideError> {
        let l = self
            .layouts
            .get(&layout)
            .ok_or(SlideError::NoLayout(layout))?;
        if index > self.order.len() {
            return Err(SlideError::BadIndex(index));
        }
        let placeholders: Vec<(String, Placeholder, Option<TextBody>)> = l
            .shapes
            .iter()
            .filter_map(|s| {
                let p = s.placeholder.as_ref()?;
                (!p.kind.is_footer()).then(|| {
                    // The layout's body props and list style stay inherited.
                    let text = TextBody::default();
                    (s.name.clone(), p.clone(), Some(text))
                })
            })
            .collect();
        let mut slide = Slide::new(layout);
        for (name, ph, text) in placeholders {
            let id = self.new_shape_id();
            let mut shape = Shape::new(
                id,
                &name,
                ShapeKind::Auto(AutoShape {
                    geometry: Geometry::Rect,
                    text,
                    text_box: false,
                    connector: false,
                }),
            );
            shape.placeholder = Some(ph);
            slide.shapes.push(shape);
        }
        let id = self.new_slide_id();
        Ok(SlideOp::InsertSlide {
            index,
            section: self.section_for_insert(index),
            id,
            slide: Box::new(slide),
        })
    }

    /// A copy of a slide, right after it and in its section. The copy's
    /// shapes get new ids; it keeps the original's source so a writer can
    /// copy what the model does not hold.
    pub fn duplicate_slide(&mut self, id: SlideId) -> Result<SlideOp, SlideError> {
        let index = self.slide_index(id).ok_or(SlideError::NoSlide(id))?;
        let mut slide = self.slides[&id].clone();
        let mut ids = HashMap::new();
        for s in &mut slide.shapes {
            let ids = &mut ids;
            s.visit_mut(&mut |s| {
                let new = self.new_shape_id();
                ids.insert(std::mem::replace(&mut s.id, new), new);
            });
        }
        slide.renew_animations(&ids);
        comments::renew_ids(&mut slide.comments);
        let new = self.new_slide_id();
        Ok(SlideOp::InsertSlide {
            index: index + 1,
            section: self.section_of(index),
            id: new,
            slide: Box::new(slide),
        })
    }

    /// Moves a slide to `index`, joining the section of the slide it then
    /// follows (the first section at the start).
    pub fn move_slide_op(&self, id: SlideId, index: usize) -> Result<SlideOp, SlideError> {
        let from = self.slide_index(id).ok_or(SlideError::NoSlide(id))?;
        if index >= self.order.len() {
            return Err(SlideError::BadIndex(index));
        }
        let section = if self.sections.is_empty() {
            None
        } else {
            // Sections without the moving slide.
            let mut lens: Vec<usize> = self.sections.iter().map(Section::len).collect();
            if let Some(s) = self.section_of(from) {
                lens[s] -= 1;
            }
            Some(match index.checked_sub(1) {
                None => 0,
                Some(prev) => {
                    let mut at = 0;
                    let mut pick = lens.len() - 1;
                    for (i, len) in lens.iter().enumerate() {
                        at += len;
                        if prev < at {
                            pick = i;
                            break;
                        }
                    }
                    pick
                }
            })
        };
        Ok(SlideOp::MoveSlide { id, index, section })
    }
}

/// Replaces the runs of `text[start..end]` with `spans` and normalises.
fn replace_spans(text: &mut RichText, start: usize, end: usize, spans: Vec<Span>) {
    let mut out = Vec::with_capacity(text.spans.len() + spans.len() + 2);
    let mut at = 0;
    let mut inserted = false;
    for s in std::mem::take(&mut text.spans) {
        let (a, b) = (at, at + s.len);
        if a < start {
            out.push(Span {
                len: b.min(start) - a,
                format: s.format.clone(),
            });
        }
        if b > start && !inserted {
            out.extend(spans.iter().cloned());
            inserted = true;
        }
        if b > end {
            out.push(Span {
                len: b - a.max(end),
                format: s.format,
            });
        }
        at = b;
    }
    if !inserted {
        out.extend(spans);
    }
    text.spans = out;
    text.normalize();
}

// ---------------------------------------------------------------------------
// Suggestions

/// What a presentation operation reads or changes.
#[derive(Clone, Debug, PartialEq)]
pub enum SlideTarget {
    /// The slide order and the sections.
    Order,
    /// A slide's own properties: layout, background, hidden, notes,
    /// transition.
    Slide(SlideId),
    /// The order of a slide's shapes.
    ShapeOrder(SlideId),
    /// A shape whole, its text included.
    Shape(SlideId, ShapeId),
}

#[derive(Clone, Debug, PartialEq)]
pub enum SlideValue {
    Order(Vec<SlideId>, Vec<Section>),
    /// The slide without its shapes.
    Slide(Option<Box<Slide>>),
    ShapeOrder(Option<Vec<ShapeId>>),
    Shape(Option<Box<Shape>>),
}

impl Inspect for Presentation {
    type Target = SlideTarget;
    type Value = SlideValue;

    fn targets(&self, op: &SlideOp) -> Vec<SlideTarget> {
        use SlideTarget as T;
        match op {
            SlideOp::InsertSlide { id, .. } => vec![T::Order, T::Slide(*id)],
            SlideOp::DeleteSlide { id } => {
                let mut v = vec![T::Order, T::Slide(*id), T::ShapeOrder(*id)];
                if let Some(s) = self.slide(*id) {
                    v.extend(s.shapes.iter().map(|x| T::Shape(*id, x.id)));
                }
                v
            }
            SlideOp::MoveSlide { .. }
            | SlideOp::SetNoTitleFooters(_)
            | SlideOp::SetShow(_)
            | SlideOp::SetSections(_) => vec![T::Order],
            SlideOp::SetPages(_) => {
                let slides = self.order.iter().map(|id| T::Slide(*id));
                std::iter::once(T::Order).chain(slides).collect()
            }
            SlideOp::Resize(to) => {
                let mut v = vec![T::Order];
                for (id, shapes) in &to.slides {
                    v.push(T::Slide(*id));
                    v.extend(shapes.iter().map(|s| T::Shape(*id, s.id)));
                }
                v
            }
            SlideOp::SetBackground { slide, .. }
            | SlideOp::SetBackgroundDetail { slide, .. }
            | SlideOp::SetNotes { slide, .. }
            | SlideOp::SetComments { slide, .. }
            | SlideOp::SetAnimations { slide, .. }
            | SlideOp::SetTransition { slide, .. }
            | SlideOp::SetLayout { slide, .. }
            | SlideOp::SetHidden { slide, .. } => {
                vec![T::Slide(*slide)]
            }
            SlideOp::ReplaceShapes {
                slide,
                remove,
                insert,
            } => {
                let mut v = vec![T::ShapeOrder(*slide)];
                let ids = remove.iter().copied().chain(insert.iter().map(|x| x.1.id));
                v.extend(ids.map(|id| T::Shape(*slide, id)));
                v
            }
            SlideOp::InsertShape { slide, shape, .. } => {
                vec![T::ShapeOrder(*slide), T::Shape(*slide, shape.id)]
            }
            SlideOp::DeleteShape { slide, shape } => {
                vec![T::ShapeOrder(*slide), T::Shape(*slide, *shape)]
            }
            SlideOp::ReorderShape { slide, .. } => vec![T::ShapeOrder(*slide)],
            SlideOp::SetTransform { slide, shape, .. }
            | SlideOp::SetFill { slide, shape, .. }
            | SlideOp::SetFillDetail { slide, shape, .. }
            | SlideOp::SetShadow { slide, shape, .. }
            | SlideOp::SetCrop { slide, shape, .. }
            | SlideOp::SetPicture { slide, shape, .. }
            | SlideOp::SetLink { slide, shape, .. }
            | SlideOp::SetForm { slide, shape, .. }
            | SlideOp::SetDescription { slide, shape, .. }
            | SlideOp::SetName { slide, shape, .. }
            | SlideOp::SetStyle { slide, shape, .. }
            | SlideOp::SetTable { slide, shape, .. }
            | SlideOp::SetChart { slide, shape, .. }
            | SlideOp::SetOutline { slide, shape, .. } => vec![T::Shape(*slide, *shape)],
            // It changes how every slide of the master looks.
            SlideOp::SetTheme { master, .. } => {
                let of_master = |id: &&SlideId| {
                    let layout = self.slide(**id).and_then(|s| self.layouts.get(&s.layout));
                    layout.is_some_and(|l| l.master == *master)
                };
                self.order
                    .iter()
                    .filter(of_master)
                    .map(|id| T::Slide(*id))
                    .collect()
            }
            SlideOp::InsertText { at, .. }
            | SlideOp::DeleteText { at, .. }
            | SlideOp::FormatText { at, .. }
            | SlideOp::SetSpans { at, .. }
            | SlideOp::SplitParagraph { at, .. } => vec![T::Shape(at.loc.slide, at.loc.shape)],
            SlideOp::FormatParagraph { loc, .. }
            | SlideOp::SetParaFormat { loc, .. }
            | SlideOp::SetParaEnd { loc, .. }
            | SlideOp::JoinParagraph { loc, .. }
            | SlideOp::SetText { loc, .. } => vec![T::Shape(loc.slide, loc.shape)],
        }
    }

    fn read(&self, target: &SlideTarget) -> SlideValue {
        match target {
            SlideTarget::Order => SlideValue::Order(self.order.clone(), self.sections.clone()),
            SlideTarget::Slide(id) => SlideValue::Slide(self.slide(*id).map(|s| {
                Box::new(Slide {
                    shapes: Vec::new(),
                    ..s.clone()
                })
            })),
            SlideTarget::ShapeOrder(id) => SlideValue::ShapeOrder(
                self.slide(*id)
                    .map(|s| s.shapes.iter().map(|x| x.id).collect()),
            ),
            SlideTarget::Shape(slide, shape) => {
                SlideValue::Shape(self.shape(*slide, *shape).cloned().map(Box::new))
            }
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod arrange_tests;
