//! Shapes, text boxes, groups and pictures over the cells: a drawing of the
//! sheet as a shape of `ed-slides`, which draws and changes it, and back.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use ed_editor::picture::{picture_size, picture_type};
use ed_model::doc::{CharFormat, Media, Opaque, Theme};
use ed_model::sheet::{DrawingKind, DrawingLink, LinkedTo, ShapePart, SheetDrawing};
use ed_model::slides::{
    Background, Crop, Layout, LevelStyle, LinkTarget, ListStyle, Master, Picture, Presentation,
    Shape, ShapeId, ShapeKind, Slide, SlideSize, Transform,
};
use ed_pptx::{SingleLink, read_single, write_single};
use ed_render::{DisplayList, Item, PathCmd, Scale};
use ed_slides::{NewShape, SlideEditor, SlideScene};
use ed_text::{FontId, FontMatch, ShapedText, Shaper, StyledRun};

use crate::book::Book;
use crate::chart_view::ListPainter;

/// Whoever has the fonts lends them for a moment.
pub trait Lend {
    fn lend<T>(&self, f: impl FnOnce(&dyn Shaper) -> T) -> T;
}

impl Lend for Rc<RefCell<dyn ListPainter>> {
    fn lend<T>(&self, f: impl FnOnce(&dyn Shaper) -> T) -> T {
        f(self.borrow().shaper())
    }
}

impl Lend for &dyn Shaper {
    fn lend<T>(&self, f: impl FnOnce(&dyn Shaper) -> T) -> T {
        f(*self)
    }
}

/// Borrowed fonts as a shaper of one's own.
#[derive(Clone)]
pub struct Lent<L>(pub L);

impl<L: Lend> Shaper for Lent<L> {
    fn shape(&self, text: &str, size: f32) -> ShapedText {
        self.0.lend(|s| s.shape(text, size))
    }

    fn graphemes(&self, text: &str) -> Vec<usize> {
        self.0.lend(|s| s.graphemes(text))
    }

    fn line_breaks(&self, text: &str) -> Vec<usize> {
        self.0.lend(|s| s.line_breaks(text))
    }

    fn word_at(&self, text: &str, at: usize) -> Range<usize> {
        self.0.lend(|s| s.word_at(text, at))
    }

    fn outline(&self, font: FontId, glyph: u32, size: f32) -> Vec<PathCmd> {
        self.0.lend(|s| s.outline(font, glyph, size))
    }

    fn shape_runs(&self, text: &str, runs: &[StyledRun]) -> ShapedText {
        self.0.lend(|s| s.shape_runs(text, runs))
    }

    fn match_font(&self, name: &str) -> FontMatch {
        self.0.lend(|s| s.match_font(name))
    }

    fn origin(&self, font: FontId) -> Option<ed_text::FontOrigin> {
        self.0.lend(|s| s.origin(font))
    }

    fn share_above(&self, font: FontId) -> Option<f32> {
        self.0.lend(|s| s.share_above(font))
    }
}

/// Some objects of a sheet on a slide of their own, where they are changed.
pub type Stage<L = Rc<RefCell<dyn ListPainter>>> = SlideEditor<Lent<L>>;

pub(crate) type MediaMap = BTreeMap<String, Media>;

/// Largest side of a stage; what is further out is still drawn.
const STAGE: i64 = 51_206_400;

/// The name of a picture among the media: the place of its file, which
/// stays while the media hold it.
fn picture_key(bytes: &Arc<[u8]>) -> String {
    format!("{:x}-{:x}", bytes.as_ptr() as usize, bytes.len())
}

fn add_picture(media: &mut MediaMap, bytes: &Arc<[u8]>) -> String {
    let key = picture_key(bytes);
    media.entry(key.clone()).or_insert_with(|| Media {
        content_type: picture_type(bytes).map_or("", |t| t.0).to_owned(),
        bytes: bytes.clone(),
    });
    key
}

/// A whole picture, neither a video nor a sound.
fn still(media: String) -> Picture {
    Picture {
        media,
        crop: Crop::default(),
        clip: None,
    }
}

impl Book {
    /// The colors of the workbook as shapes and the color lists want them:
    /// dark before light, with those of links.
    pub fn object_theme(&self) -> Theme {
        (*self.workbook().design()).clone()
    }
}

/// The shape a drawing is. A chart is a box that only has a place.
pub(crate) fn shape_of(d: &SheetDrawing, theme: &Theme, media: &mut MediaMap) -> Shape {
    let mut shape = match &d.kind {
        DrawingKind::Shape(part) => {
            let links: Vec<SingleLink> = part
                .links
                .iter()
                .map(|l| {
                    let (target, external) = match &l.target {
                        LinkedTo::Picture(bytes) => (add_picture(media, bytes), false),
                        LinkedTo::Url(url) => (url.clone(), true),
                    };
                    SingleLink {
                        id: l.id.clone(),
                        target,
                        external,
                    }
                })
                .collect();
            read_single(&part.xml, &links, theme)
        }
        DrawingKind::Picture(bytes) => {
            let media = add_picture(media, bytes);
            Shape::new(ShapeId(0), "", ShapeKind::Picture(still(media)))
        }
        DrawingKind::Chart(_) | DrawingKind::Other => {
            let raw = Opaque {
                kind: "chart".into(),
                text: String::new(),
                raw: "".into(),
            };
            Shape::new(ShapeId(0), "", ShapeKind::Opaque(raw))
        }
    };
    shape.name.clone_from(&d.name);
    shape.description.clone_from(&d.description);
    shape
}

/// A picture that is shown whole and upright, as its file is.
fn plain_picture(s: &Shape) -> Option<&str> {
    let ShapeKind::Picture(p) = &s.kind else {
        return None;
    };
    let t = s.transform.unwrap_or_default();
    let plain = p.crop == Crop::default()
        && (t.rotation, t.flip_h, t.flip_v) == (0, false, false)
        && s.origin.is_none()
        && s.fill.is_none()
        && s.outline.is_none()
        && s.shadow.is_none()
        && s.link.is_none();
    plain.then_some(&p.media)
}

/// What a sheet keeps of a shape.
pub(crate) fn kind_of(
    shape: &Shape,
    old: Option<&DrawingKind>,
    theme: &Theme,
    media: &MediaMap,
) -> Result<DrawingKind, String> {
    if let Some(DrawingKind::Chart(_) | DrawingKind::Other) = old {
        return Ok(old.cloned().unwrap_or(DrawingKind::Other));
    }
    if let Some(m) = plain_picture(shape).and_then(|key| media.get(key)) {
        return Ok(DrawingKind::Picture(m.bytes.clone()));
    }
    let mut links = Vec::new();
    if let Some(DrawingKind::Shape(part)) = old {
        for l in &part.links {
            let (target, external) = match &l.target {
                LinkedTo::Picture(bytes) => (picture_key(bytes), false),
                LinkedTo::Url(url) => (url.clone(), true),
            };
            links.push(SingleLink {
                id: l.id.clone(),
                target,
                external,
            });
        }
    }
    let xml = write_single(shape, &mut links, theme).map_err(|e| e.to_string())?;
    let link = |l: SingleLink| {
        let target = match l.external {
            true => LinkedTo::Url(l.target),
            false => LinkedTo::Picture(media.get(&l.target)?.bytes.clone()),
        };
        Some(DrawingLink { id: l.id, target })
    };
    Ok(DrawingKind::Shape(ShapePart {
        xml: xml.into(),
        links: links.into_iter().filter_map(link).collect(),
    }))
}

/// Shapes on a slide, with text in 11 points unless it says otherwise, as
/// Excel has it. All of them are selected, in the given order.
pub(crate) fn stage<L: Lend>(
    fonts: L,
    theme: &Theme,
    shapes: Vec<Shape>,
    media: MediaMap,
) -> (Stage<L>, Vec<ShapeId>) {
    let mut pres = Presentation::new(SlideSize {
        width: STAGE,
        height: STAGE,
    });
    pres.media = media;
    let level = LevelStyle {
        chars: CharFormat {
            size: Some(22),
            size_cs: Some(22),
            ..CharFormat::default()
        },
        ..LevelStyle::default()
    };
    pres.default_text = ListStyle {
        levels: Box::new(std::array::from_fn(|_| Some(level.clone()))),
    };
    let master = pres.add_master(Master::new(theme.clone()));
    let layout = pres.add_layout(Layout {
        name: String::new(),
        kind: None,
        master,
        background: Background::Inherit,
        shapes: Vec::new(),
        show_master_shapes: false,
        color_map: None,
        source: None,
    });
    let mut ids = Vec::new();
    if let Ok(layout) = layout {
        let mut slide = Slide::new(layout);
        for mut s in shapes {
            pres.renew_shape_ids(&mut s);
            ids.push(s.id);
            slide.shapes.push(s);
        }
        // Only an id in use is refused, and these are new.
        let _ = pres.push_slide(slide);
    }
    let mut stage = SlideEditor::new(Lent(fonts), pres);
    stage.select_shapes(ids.clone());
    (stage, ids)
}

/// The shapes that are on a stage now, from back to front.
pub(crate) fn staged<L: Lend>(stage: &Stage<L>) -> &[Shape] {
    let slide = stage.current_slide();
    let slide = slide.and_then(|id| stage.presentation().slide(id));
    slide.map_or(&[], |s| &s.shapes)
}

/// What a scene of a stage draws, without the paper.
pub(crate) fn ink(scene: &SlideScene, zoom: f32) -> Vec<Item> {
    let from = scene.parts.first().map_or(0, |p| p.1.start);
    let items = scene.items.get(from..).unwrap_or(&[]);
    match zoom == 1.0 {
        true => items.to_vec(),
        false => Scale {
            s: zoom,
            dx: 0.0,
            dy: 0.0,
        }
        .items(items),
    }
}

/// The pictures that a list needs.
pub(crate) fn media_of(shape: &Shape, all: &MediaMap) -> MediaMap {
    let used = shape.media().into_iter();
    used.filter_map(|key| Some((key.to_owned(), all.get(key)?.clone())))
        .collect()
}

/// A drawing as it is printed: in the box its anchor has, `width` by
/// `height` at 96 dots per inch, with the corner at zero.
pub(crate) fn print(
    d: &SheetDrawing,
    theme: &Theme,
    size: (f32, f32),
    fonts: &dyn Shaper,
) -> (DisplayList, MediaMap) {
    let mut media = MediaMap::new();
    let mut shape = shape_of(d, theme, &mut media);
    let t = shape.transform.unwrap_or_default();
    let (width, height) = (emu(size.0), emu(size.1));
    let (x, y, width, height) = match on_side(t.rotation) {
        true => exchanged(0, 0, width, height),
        false => (0, 0, width, height),
    };
    shape.transform = Some(Transform {
        x,
        y,
        width,
        height,
        ..t
    });
    let used = media_of(&shape, &media);
    let (mut stage, _) = stage(fonts, theme, vec![shape], media);
    let items = stage.scene(0).map_or(Vec::new(), |s| ink(&s, 1.0));
    (DisplayList { items }, used)
}

pub(crate) fn emu(pixels: f32) -> i64 {
    (f64::from(pixels) * 9525.0).round() as i64
}

/// Whether the anchor of a shape with this rotation has its width and height
/// the other way round: Excel does so when it lies more on its side.
pub(crate) fn on_side(rotation: i32) -> bool {
    (2_700_000..8_100_000).contains(&rotation.rem_euclid(10_800_000))
}

/// A box with the same middle and its sides exchanged.
pub(crate) fn exchanged(x: i64, y: i64, w: i64, h: i64) -> (i64, i64, i64, i64) {
    (x + (w - h) / 2, y + (h - w) / 2, h, w)
}

/// How Excel writes the look of a new shape.
const SHAPE_STYLE: &str = r#"<xdr:style><a:lnRef idx="2"><a:schemeClr val="accent1"><a:shade val="50000"/></a:schemeClr></a:lnRef><a:fillRef idx="1"><a:schemeClr val="accent1"/></a:fillRef><a:effectRef idx="0"><a:schemeClr val="accent1"/></a:effectRef><a:fontRef idx="minor"><a:schemeClr val="lt1"/></a:fontRef></xdr:style>"#;
const LINE_STYLE: &str = r#"<xdr:style><a:lnRef idx="1"><a:schemeClr val="accent1"/></a:lnRef><a:fillRef idx="0"><a:schemeClr val="accent1"/></a:fillRef><a:effectRef idx="0"><a:schemeClr val="accent1"/></a:effectRef><a:fontRef idx="minor"><a:schemeClr val="tx1"/></a:fontRef></xdr:style>"#;
const TEXT_STYLE: &str = r#"<xdr:style><a:lnRef idx="0"><a:scrgbClr r="0" g="0" b="0"/></a:lnRef><a:fillRef idx="0"><a:scrgbClr r="0" g="0" b="0"/></a:fillRef><a:effectRef idx="0"><a:scrgbClr r="0" g="0" b="0"/></a:effectRef><a:fontRef idx="minor"><a:schemeClr val="dk1"/></a:fontRef></xdr:style>"#;

const PLACE: &str = r#"<a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/></a:xfrm>"#;

fn text_box() -> String {
    format!(
        r#"<xdr:sp macro="" textlink=""><xdr:nvSpPr><xdr:cNvPr id="2" name=""/><xdr:cNvSpPr txBox="1"/></xdr:nvSpPr><xdr:spPr>{PLACE}<a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:solidFill><a:schemeClr val="lt1"/></a:solidFill><a:ln w="9525" cmpd="sng"><a:solidFill><a:schemeClr val="lt1"><a:shade val="50000"/></a:schemeClr></a:solidFill></a:ln></xdr:spPr>{TEXT_STYLE}<xdr:txBody><a:bodyPr vertOverflow="clip" horzOverflow="clip" wrap="square" rtlCol="0" anchor="t"/><a:lstStyle/><a:p><a:endParaRPr sz="1100"/></a:p></xdr:txBody></xdr:sp>"#
    )
}

fn preset(name: &str) -> String {
    format!(
        r#"<xdr:sp macro="" textlink=""><xdr:nvSpPr><xdr:cNvPr id="2" name=""/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr>{PLACE}<a:prstGeom prst="{name}"><a:avLst/></a:prstGeom></xdr:spPr>{SHAPE_STYLE}<xdr:txBody><a:bodyPr vertOverflow="clip" horzOverflow="clip" rtlCol="0" anchor="ctr"/><a:lstStyle/><a:p><a:pPr algn="ctr"/><a:endParaRPr sz="1100"/></a:p></xdr:txBody></xdr:sp>"#
    )
}

fn line(name: &str, arrows: [bool; 2]) -> String {
    let name = if name == "line" {
        "straightConnector1"
    } else {
        name
    };
    let end = |tag, on| match on {
        true => format!(r#"<a:{tag} type="triangle"/>"#),
        false => String::new(),
    };
    let ends = end("headEnd", arrows[0]) + &end("tailEnd", arrows[1]);
    let ends = match ends.is_empty() {
        true => ends,
        false => format!("<a:ln>{ends}</a:ln>"),
    };
    format!(
        r#"<xdr:cxnSp macro=""><xdr:nvCxnSpPr><xdr:cNvPr id="2" name=""/><xdr:cNvCxnSpPr/></xdr:nvCxnSpPr><xdr:spPr>{PLACE}<a:prstGeom prst="{name}"><a:avLst/></a:prstGeom>{ends}</xdr:spPr>{LINE_STYLE}</xdr:cxnSp>"#
    )
}

/// A new shape in the look Excel gives new ones, and what to call it.
pub(crate) fn new_shape(
    kind: NewShape,
    theme: &Theme,
    fonts: impl Lend,
) -> Option<(Shape, String)> {
    let read = |xml: String| read_single(&xml, &[], theme);
    let named = |preset| ed_shapes::label(preset).unwrap_or("Shape").to_owned();
    Some(match kind {
        NewShape::TextBox => (read(text_box()), "TextBox".into()),
        NewShape::Rect => (read(preset("rect")), "Rectangle".into()),
        NewShape::RoundRect => (read(preset("roundRect")), named("roundRect")),
        NewShape::Ellipse => (read(preset("ellipse")), "Oval".into()),
        NewShape::Line => (read(line("line", [false; 2])), "Straight Connector".into()),
        NewShape::Form { preset, arrows } if kind.is_line() => {
            (read(line(preset, arrows)), "Connector".into())
        }
        NewShape::Form { preset: name, .. } => (read(preset(name)), named(name)),
        NewShape::Icon(name) => {
            let (mut stage, _) = stage(fonts, theme, Vec::new(), MediaMap::new());
            let area = ed_render::Rect::new(0.0, 0.0, 96.0, 96.0);
            stage.insert_shape(NewShape::Icon(name), area).ok()?;
            let label = ed_shapes::icon(name)?.label();
            (staged(&stage).first()?.clone(), format!("Icon {label}"))
        }
    })
}

/// A picture file as a shape and its size in pixels, or why not.
pub(crate) fn new_picture(
    bytes: Vec<u8>,
    media: &mut MediaMap,
) -> Result<(Shape, (u32, u32)), String> {
    if picture_type(&bytes).is_none() {
        return Err("This is not a picture that can be shown.".into());
    }
    let size = picture_size(&bytes).unwrap_or((400, 300));
    let media = add_picture(media, &bytes.into());
    let shape = Shape::new(ShapeId(0), "", ShapeKind::Picture(still(media)));
    Ok((shape, size))
}

/// Links that lead into the workbook start with `#`; those of slides do not
/// exist here.
pub(crate) fn link_of(shape: &Shape) -> Option<&str> {
    match &shape.link.as_ref()?.target {
        LinkTarget::Url(url) => Some(url),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed_model::sheet::{Anchor, CellRef, Corner};
    use ed_text::FakeShaper;

    fn drawing(kind: DrawingKind) -> SheetDrawing {
        let zero = Corner {
            cell: CellRef { row: 0, col: 0 },
            dx: 0,
            dy: 0,
        };
        let anchor = Anchor::Cells {
            from: zero,
            to: zero,
            sized: true,
        };
        SheetDrawing::new("One", anchor, kind)
    }

    fn fake() -> FakeShaper {
        FakeShaper
    }

    fn sized(mut s: Shape, w: i64, h: i64) -> Shape {
        let t = s.transform.unwrap_or_default();
        s.transform = Some(Transform {
            width: w,
            height: h,
            ..t
        });
        s
    }

    #[test]
    fn shapes_lie_on_their_side_where_excel_says_so() {
        // Read from files of Excel 365: 30 and 135 degrees keep the box, 45,
        // 90 and 134 exchange its sides.
        let side = |degrees: i32| on_side(degrees * 60_000);
        assert_eq!(
            [0, 30, 45, 90, 134, 135, 180, 225, 270, 314, 315].map(side),
            [
                false, false, true, true, true, false, false, true, true, true, false
            ]
        );
        // The box Excel gave for 200 by 60 points at (100, 200), turned 90.
        assert_eq!(
            exchanged(1_270_000, 2_540_000, 2_540_000, 762_000),
            (2_159_000, 1_651_000, 762_000, 2_540_000)
        );
    }

    #[test]
    fn a_new_shape_is_kept_as_excel_writes_it() {
        let (theme, shaper) = (Theme::default(), fake());
        let fonts: &dyn Shaper = &shaper;
        let kind = NewShape::Form {
            preset: "star5",
            arrows: [false; 2],
        };
        let (shape, name) = new_shape(kind, &theme, fonts).unwrap();
        assert_eq!(name, ed_shapes::label("star5").unwrap());
        let kept = kind_of(
            &sized(shape, 952_500, 952_500),
            None,
            &theme,
            &MediaMap::new(),
        );
        let DrawingKind::Shape(part) = kept.unwrap() else {
            panic!("not a shape")
        };
        assert!(part.xml.contains(r#"prst="star5""#));
        assert!(
            part.xml
                .contains(r#"<a:fillRef idx="1"><a:schemeClr val="accent1"/>"#)
        );
        assert!(part.xml.contains(r#"<a:ext cx="952500" cy="952500"/>"#));
        // It is blue, the first accent color, and has an outline.
        let d = drawing(DrawingKind::Shape(part));
        let (list, _) = print(&d, &theme, (100.0, 100.0), fonts);
        let blue = theme.colors[4] << 8 | 0xff;
        let filled =
            |i: &Item| matches!(i, Item::Path { color, stroke: None, .. } if color.0 == blue);
        assert!(list.items.iter().any(filled), "{:?}", list.items);
    }

    #[test]
    fn arrows_go_to_the_ends_that_were_asked_for() {
        let (theme, shaper) = (Theme::default(), fake());
        let fonts: &dyn Shaper = &shaper;
        let kind = NewShape::Form {
            preset: "line",
            arrows: [false, true],
        };
        let (shape, _) = new_shape(kind, &theme, fonts).unwrap();
        let ends = shape.outline.unwrap().ends;
        assert_eq!(ends.start.kind, ed_shapes::EndKind::None);
        assert_eq!(ends.end.kind, ed_shapes::EndKind::Triangle);
    }

    #[test]
    fn a_picture_stays_a_file_until_it_is_turned() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend(64u32.to_be_bytes());
        png.extend(48u32.to_be_bytes());
        let theme = Theme::default();
        let mut media = MediaMap::new();
        let (shape, size) = new_picture(png.clone(), &mut media).unwrap();
        assert_eq!(size, (64, 48));
        let kept = kind_of(&sized(shape.clone(), 9525, 9525), None, &theme, &media).unwrap();
        assert_eq!(kept, DrawingKind::Picture(png.clone().into()));
        let mut turned = sized(shape, 9525, 9525);
        turned.transform.as_mut().unwrap().rotation = 5_400_000;
        let DrawingKind::Shape(part) = kind_of(&turned, Some(&kept), &theme, &media).unwrap()
        else {
            panic!("not a shape")
        };
        assert!(
            part.xml.starts_with(r#"<xdr:pic macro="">"#),
            "{}",
            part.xml
        );
        assert_eq!(part.links.len(), 1);
        assert_eq!(part.links[0].target, LinkedTo::Picture(png.into()));
        // And back.
        let mut again = MediaMap::new();
        let back = shape_of(&drawing(DrawingKind::Shape(part)), &theme, &mut again);
        assert_eq!(back.transform.unwrap().rotation, 5_400_000);
        assert_eq!(again.len(), 1);
        assert!(new_picture(b"no picture".to_vec(), &mut again).is_err());
    }

    #[test]
    fn text_typed_on_a_stage_is_kept_in_the_shape() {
        let (theme, shaper) = (Theme::default(), fake());
        let fonts: &dyn Shaper = &shaper;
        let (shape, _) = new_shape(NewShape::TextBox, &theme, fonts).unwrap();
        let shape = sized(shape, 1_905_000, 952_500);
        let (mut stage, ids) = stage(fonts, &theme, vec![shape], MediaMap::new());
        let loc = ed_model::slides::TextLoc::shape(stage.current_slide().unwrap(), ids[0]);
        stage.edit_text_at(loc.at(0, 0));
        stage.type_text("नमस्ते sheet").unwrap();
        let kept = kind_of(&staged(&stage)[0], None, &theme, &MediaMap::new()).unwrap();
        let DrawingKind::Shape(part) = &kept else {
            panic!("not a shape")
        };
        assert!(part.xml.contains("नमस्ते sheet"), "{}", part.xml);
        // In 11 points, as Excel writes new text.
        assert!(part.xml.contains(r#"sz="1100""#), "{}", part.xml);
        let back = shape_of(&drawing(kept), &theme, &mut MediaMap::new());
        assert_eq!(back.text().unwrap().to_plain(), "नमस्ते sheet");
    }
}
