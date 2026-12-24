//! Pages as display lists.

mod annotations;
mod paint;
mod parts;
mod pictures;
mod text;

use std::borrow::Cow;
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use ed_render::{Blend, DisplayList, FontId, Glyph, Item, Layer, PathCmd};

use crate::canvas::{self, Canvas, Stop, Stroke, TOLERANCE};
use crate::color::ColorSpace;
use crate::document::{Document, Page, Rect};
use crate::font::Shown;
use crate::function::Function;
use crate::glyphs::{DrawFont, FontRequest, FontSource, Outline, Type3};
use crate::image::{Bitmap, Loaded, Loader, Picture, Unsupported};
use crate::matrix::{IDENTITY, Matrix, apply, invert, multiply};
use crate::object::{Dict, Object, Stream};
use crate::parse::{Parser, Token};
use crate::path::{Cap, Clip, Join, Pen, Seg, bounds, contains, rect_path};
use crate::raster::{Painter, Surface, union};
use crate::resources::{Cache, Resources, cached};
use crate::shading::{Shading, color};
use crate::text::inline_data;
use crate::{Error, filter, xref};

use paint::{KnownMask, Pattern, PatternPaint, SoftMask};
use parts::Marked;
pub use parts::{Figure, PageParts, TextPart};

/// How deep forms, patterns and Type 3 glyphs may lie in one another.
const MAX_DEPTH: usize = 12;
const MAX_SAVED_STATES: usize = 4096;
const MAX_OPERANDS: usize = 1024;
/// Text of one colour is gathered into items up to this size, so that the app
/// can still leave out what is not on the screen.
const MAX_TEXT_PATH: usize = 2000;
const MAX_RUN: usize = 200;

/// A page as the app paints it.
#[derive(Clone, Debug, Default)]
pub struct PageView {
    /// Size in pixels: the crop box, turned as the page asks, times the scale.
    pub width: f32,
    pub height: f32,
    pub list: DisplayList,
    /// The pictures of the list's items by their `media` key.
    pub pictures: BTreeMap<String, Picture>,
    /// Drawing stopped at one of the [`crate::Limits`]; the rest is missing.
    pub truncated: bool,
    /// Fonts that are not in the file. Their text is drawn with the fonts the
    /// caller gave in their place, or is missing.
    pub substitutes: Vec<FontRequest>,
    /// What the page uses but the list shows differently or not at all.
    pub unsupported: Vec<&'static str>,
}

/// Draws the pages of a document. Keeps fonts and pictures between pages, so
/// one renderer should serve a document for as long as it is open.
pub struct Renderer {
    document: Arc<Document>,
    /// Layers that are switched off.
    hidden: HashSet<u32>,
    source: Option<FontSource>,
    /// All fonts met so far, and where the font objects are in that list.
    fonts: Vec<Arc<DrawFont>>,
    font_numbers: HashMap<u32, usize>,
    first_font: Option<u32>,
    /// Pictures made from XObjects, by the key of their items.
    pictures: HashMap<String, Picture>,
    picture_bytes: usize,
}

impl Renderer {
    pub fn new(document: Arc<Document>) -> Self {
        Self {
            hidden: hidden_layers(&document),
            document,
            source: None,
            fonts: Vec::new(),
            font_numbers: HashMap::new(),
            first_font: None,
            pictures: HashMap::new(),
            picture_bytes: 0,
        }
    }

    /// Sets where fonts come from that are not embedded.
    pub fn with_fonts(mut self, source: FontSource) -> Self {
        self.source = Some(source);
        self
    }

    /// Gives upright text as [`Item::Glyphs`] instead of paths, so that the
    /// app can use its glyph cache. The font ids count from `first_font`;
    /// [`Renderer::outline`] has the outlines.
    pub fn with_glyph_runs(mut self, first_font: FontId) -> Self {
        self.first_font = Some(first_font.0);
        self
    }

    /// The outline of a glyph in an [`Item::Glyphs`] of a page drawn before,
    /// as `ed_text::Shaper::outline` gives it.
    pub fn outline(&self, font: FontId, glyph: u32, size: f32) -> Vec<PathCmd> {
        let mut cmds = Vec::new();
        let index = font.0.checked_sub(self.first_font.unwrap_or(0));
        let font = index.and_then(|index| self.fonts.get(index as usize));
        if let Some(outline) = font.and_then(|font| font.known_outline(glyph)) {
            let size = f64::from(size);
            let matrix = [size, 0.0, 0.0, -size, 0.0, 0.0];
            let path = outline.path.iter().map(|seg| seg.map(matrix));
            canvas::append(&mut cmds, path, true);
        }
        cmds
    }

    /// Paints a page on white paper without a screen, for thumbnails and
    /// pictures of pages.
    pub fn paint(&self, view: &PageView) -> Picture {
        let side = |v: f32| (v.round() as usize).clamp(1, 1 << 14);
        let mut surface = Surface::new(side(view.width), side(view.height), [1.0; 4]);
        let outlines = |font, glyph, size| self.outline(font, glyph, size);
        let mut painter = Painter::new(&view.pictures, &outlines);
        painter.paint(&mut surface, &view.list.items, IDENTITY);
        pictures::picture(surface.bitmap())
    }

    /// Goes on with a changed version of the document, or with another one.
    /// Fonts and pictures of a version are kept for the next.
    pub fn set_document(&mut self, document: Arc<Document>) {
        self.hidden = hidden_layers(&document);
        if !self.document.has_same_file(&document) {
            // The fonts stay in the list, so that glyph ids stay valid.
            self.font_numbers.clear();
            self.pictures.clear();
            self.picture_bytes = 0;
        }
        self.document = document;
    }

    /// A point of the picture of a page, in pixels from its top left corner,
    /// in the units of the page. Text, annotations and fields have their
    /// positions in those.
    pub fn to_page(&self, index: usize, scale: f64, point: [f64; 2]) -> Result<[f64; 2], Error> {
        let page = self.document.page(index)?;
        let (matrix, ..) = placement(&self.document, &page, scale);
        let back = invert(matrix).unwrap_or(IDENTITY);
        Ok(apply(back, point[0], point[1]))
    }

    /// The opposite of [`Renderer::to_page`].
    pub fn to_view(&self, index: usize, scale: f64, point: [f64; 2]) -> Result<[f64; 2], Error> {
        self.document.to_view(index, scale, point)
    }

    pub fn document(&self) -> &Arc<Document> {
        &self.document
    }

    /// Draws the page at `index`, counted from 0. `scale` is the size of a
    /// PDF unit (1/72 inch) in pixels.
    pub fn page(&mut self, index: usize, scale: f64) -> Result<PageView, Error> {
        self.draw(index, scale, None)
    }

    /// Draws a page. With `texts` its text goes there instead.
    fn draw(
        &mut self,
        index: usize,
        scale: f64,
        texts: Option<(&mut Vec<TextPart>, &mut Vec<Figure>)>,
    ) -> Result<PageView, Error> {
        let document = self.document.clone();
        let page = document.page(index)?;
        let content = document.page_content(&page)?;
        let (base, width, height) = placement(&document, &page, scale);
        let limits = document.limits();
        let mut drawer = Drawer {
            document: &document,
            renderer: self,
            canvas: Canvas::new(limits.path_points),
            operators: 0,
            decoded: limits.decoded_bytes.saturating_sub(content.len()),
            forms: HashMap::new(),
            state: State::new(base, width, height),
            saved: Vec::new(),
            path: Vec::new(),
            point: [0.0; 2],
            pending_clip: None,
            marked: Vec::new(),
            texts: texts.is_some().then(Vec::new),
            figures: Vec::new(),
            unsupported: BTreeSet::new(),
            glyphs: 0,
            used_fonts: BTreeSet::new(),
            procedures: HashMap::new(),
            text_matrix: IDENTITY,
            line_matrix: IDENTITY,
            text_clip: Vec::new(),
            pattern_text: Vec::new(),
            color_locked: false,
            last_text: None,
            page: index,
            pictures: BTreeMap::new(),
            made_pictures: 0,
            depth: 0,
            base,
            page_rect: Rect {
                x0: 0.0,
                y0: 0.0,
                x1: width,
                y1: height,
            },
            masks: Vec::new(),
        };
        let resources = Rc::new(PageResources::new(page.resources.clone()));
        let mut truncated = drawer.run(&content, &resources).is_err();
        let figures = std::mem::take(&mut drawer.figures);
        truncated |= drawer.draw_annotations(&page, base).is_err();
        drawer.drop_unused_pictures();
        if let (Some(to), Some(found)) = (texts, drawer.texts.take()) {
            (*to.0, *to.1) = (found, figures);
        }
        let requests = drawer.used_fonts.iter();
        let requests = requests.filter_map(|&font| drawer.renderer.fonts[font].request.clone());
        Ok(PageView {
            substitutes: requests.collect(),
            pictures: drawer.pictures,
            width: width as f32,
            height: height as f32,
            truncated,
            unsupported: drawer.unsupported.into_iter().collect(),
            list: DisplayList {
                items: drawer.canvas.items,
            },
        })
    }
}

impl Document {
    /// As [`Renderer::to_view`], for all who only have the document.
    pub fn to_view(&self, index: usize, scale: f64, point: [f64; 2]) -> Result<[f64; 2], Error> {
        let page = self.page(index)?;
        let (matrix, ..) = placement(self, &page, scale);
        Ok(apply(matrix, point[0], point[1]))
    }
}

/// From page units to pixels, and the size of the page in pixels.
fn placement(document: &Document, page: &Page, scale: f64) -> (Matrix, f64, f64) {
    let unit = document.lookup(&page.dict, "UserUnit").ok();
    let unit = unit.and_then(|unit| unit.as_number());
    let unit = unit.filter(|unit| (0.01..=1000.0).contains(unit));
    let s = scale.clamp(1e-3, 1e3) * unit.unwrap_or(1.0);
    let b = page.crop_box;
    let (width, height) = (b.width() * s, b.height() * s);
    match page.rotation {
        90 => ([0.0, s, s, 0.0, -b.y0 * s, -b.x0 * s], height, width),
        180 => ([-s, 0.0, 0.0, s, b.x1 * s, -b.y0 * s], width, height),
        270 => ([0.0, -s, -s, 0.0, b.y1 * s, b.x1 * s], height, width),
        _ => ([s, 0.0, 0.0, -s, -b.x0 * s, b.y1 * s], width, height),
    }
}

/// The optional content groups that are off when the document opens.
fn hidden_layers(document: &Document) -> HashSet<u32> {
    let lookup =
        |dict: &Object, key: &str| -> Option<Object> { document.lookup(dict.as_dict()?, key).ok() };
    let find = || {
        let properties = document.lookup(&document.catalog().ok()?, "OCProperties");
        let state = lookup(&properties.ok()?, "D")?;
        lookup(&state, "OFF")
    };
    let off = find().unwrap_or(Object::Null);
    let off = off.as_array().unwrap_or_default().iter();
    off.filter_map(|group| Some(group.as_reference()?.number))
        .collect()
}

#[derive(Clone)]
enum Paint {
    Color([f64; 3]),
    Pattern(Rc<PatternPaint>),
    /// Leaves no mark.
    Nothing,
}

#[derive(Clone)]
struct Ink {
    space: Rc<ColorSpace>,
    paint: Paint,
    alpha: f64,
}

impl Ink {
    fn set_space(&mut self, space: Rc<ColorSpace>) {
        let initial = space.initial();
        self.space = space;
        self.set(&initial);
    }

    fn set(&mut self, values: &[f64]) {
        self.paint = if self.space.is_invisible() {
            Paint::Nothing
        } else {
            Paint::Color(self.space.rgb(values))
        };
    }
}

#[derive(Clone)]
struct State {
    matrix: Matrix,
    clip: Clip,
    fill: Ink,
    stroke: Ink,
    blend: Blend,
    mask: Option<Rc<SoftMask>>,
    pen: Pen,
    dash: Rc<(Vec<f64>, f64)>,
    /// Index in [`Renderer::fonts`].
    font: Option<usize>,
    size: f64,
    char_space: f64,
    word_space: f64,
    /// Horizontal scaling.
    stretch: f64,
    leading: f64,
    rise: f64,
    mode: i64,
}

impl State {
    fn new(matrix: Matrix, width: f64, height: f64) -> Self {
        let black = Ink {
            space: Rc::new(ColorSpace::Gray),
            paint: Paint::Color([0.0; 3]),
            alpha: 1.0,
        };
        Self {
            matrix,
            clip: Clip {
                rect: Rect {
                    x0: 0.0,
                    y0: 0.0,
                    x1: width,
                    y1: height,
                },
                shape: None,
            },
            fill: black.clone(),
            stroke: black,
            blend: Blend::Normal,
            mask: None,
            pen: Pen {
                width: 1.0,
                cap: Cap::Butt,
                join: Join::Miter,
                miter_limit: 10.0,
            },
            dash: Rc::default(),
            font: None,
            size: 0.0,
            char_space: 0.0,
            word_space: 0.0,
            stretch: 1.0,
            leading: 0.0,
            rise: 0.0,
            mode: 0,
        }
    }
}

/// Resources with what was already looked up in them.
struct PageResources {
    lookup: Resources,
    objects: Cache<Rc<XObject>>,
    states: Cache<Rc<Dict>>,
    spaces: Cache<Rc<ColorSpace>>,
    patterns: Cache<Rc<Pattern>>,
    shadings: Cache<Rc<Shading>>,
    hidden: Cache<bool>,
    fonts: Cache<usize>,
}

impl PageResources {
    fn new(dict: Dict) -> Self {
        Self {
            lookup: Resources::new(dict),
            objects: Cache::default(),
            states: Cache::default(),
            spaces: Cache::default(),
            patterns: Cache::default(),
            shadings: Cache::default(),
            hidden: Cache::default(),
            fonts: Cache::default(),
        }
    }
}

enum XObject {
    Form(Form),
    Image(Image),
    Nothing,
}

struct Image {
    /// The object number, unless it is an inline image.
    number: Option<u32>,
    dict: Dict,
    data: ImageData,
    /// The pixels, once they were needed.
    loaded: OnceCell<Option<Loaded>>,
}

enum ImageData {
    Stream(Stream),
    Inline(Vec<u8>),
}

struct Form {
    content: Vec<u8>,
    matrix: Matrix,
    bounds: Option<Rect>,
    /// `None`: uses those of the page.
    resources: Option<Rc<PageResources>>,
    /// Is painted as a whole, so that its alpha counts once.
    group: bool,
    /// A group whose blend modes do not see what is below it.
    isolated: bool,
    /// The colour space of the group.
    space: Option<ColorSpace>,
    /// Uses the colour that is set when it is drawn.
    uncolored: bool,
}

/// How many items there are, those in layers too.
fn count(items: &[Item]) -> usize {
    let of = |item: &Item| match item {
        Item::Layer(layer) => count(&layer.items),
        _ => 1,
    };
    items.iter().map(of).sum()
}

struct Drawer<'a> {
    document: &'a Document,
    renderer: &'a mut Renderer,
    canvas: Canvas,
    operators: usize,
    /// Bytes that may still be decoded.
    decoded: usize,
    forms: HashMap<u32, Option<Rc<XObject>>>,
    state: State,
    saved: Vec<State>,
    /// The path under construction, in pixels.
    path: Vec<Seg>,
    /// Its current point in user space.
    point: [f64; 2],
    /// The rule of a clip that takes effect after the next painting operator.
    pending_clip: Option<bool>,
    marked: Vec<Marked>,
    /// The text, when it is not to be drawn.
    texts: Option<Vec<TextPart>>,
    /// The forms that the page draws itself.
    figures: Vec<Figure>,
    unsupported: BTreeSet<&'static str>,
    glyphs: usize,
    used_fonts: BTreeSet<usize>,
    /// Type 3 glyphs, by font and code.
    procedures: HashMap<(usize, u32), Option<Rc<Form>>>,
    text_matrix: Matrix,
    line_matrix: Matrix,
    /// Glyphs that become a clip at the end of the text object.
    text_clip: Vec<Seg>,
    /// Glyphs to be filled with a pattern together.
    pattern_text: Vec<Seg>,
    /// Inside a glyph or pattern that has no colours of its own.
    color_locked: bool,
    /// The item that more text of the same colour may be added to.
    last_text: Option<usize>,
    page: usize,
    pictures: BTreeMap<String, Picture>,
    made_pictures: usize,
    /// How many forms are being drawn, one in another.
    depth: usize,
    /// From the units of the form or page being drawn to pixels.
    base: Matrix,
    page_rect: Rect,
    /// Soft masks by the number of their form.
    masks: Vec<(Option<u32>, KnownMask)>,
}

fn numbers<const N: usize>(operands: &[Object]) -> Option<[f64; N]> {
    let mut out = [0.0; N];
    for (index, value) in out.iter_mut().enumerate() {
        *value = operands.get(index)?.as_number()?;
    }
    Some(out)
}

impl Drawer<'_> {
    fn run(&mut self, content: &[u8], resources: &Rc<PageResources>) -> Result<(), Stop> {
        let mut parser = Parser::new(content, 0);
        let mut operands: Vec<Object> = Vec::new();
        loop {
            match parser.token() {
                Token::End => return Ok(()),
                Token::Keyword(word) if !matches!(word, b"true" | b"false" | b"null") => {
                    self.operators += 1;
                    if self.operators > self.document.limits().operators {
                        return Err(Stop);
                    }
                    match word {
                        b"BI" => {
                            if let Some(image) = self.inline_image(&mut parser, content) {
                                self.draw_image(&image, resources)?;
                            }
                        }
                        b"Do" => self.draw_object(&operands, resources)?,
                        b"Tj" | b"TJ" | b"'" | b"\"" => {
                            self.show_operator(word, &operands, resources)?;
                        }
                        _ => self.operator(word, &operands, resources)?,
                    }
                    operands.clear();
                }
                token => {
                    if let Ok(object) = parser.object_from(token, 0)
                        && operands.len() < MAX_OPERANDS
                    {
                        operands.push(object);
                    }
                }
            }
        }
    }

    fn operator(
        &mut self,
        word: &[u8],
        operands: &[Object],
        resources: &Rc<PageResources>,
    ) -> Result<(), Stop> {
        let first = operands.first().and_then(Object::as_number).unwrap_or(0.0);
        match word {
            b"q" => {
                if self.saved.len() >= MAX_SAVED_STATES {
                    return Err(Stop);
                }
                self.saved.push(self.state.clone());
            }
            b"Q" => {
                if let Some(state) = self.saved.pop() {
                    self.state = state;
                }
            }
            b"cm" => {
                if let Some(matrix) = numbers(operands) {
                    self.state.matrix = multiply(matrix, self.state.matrix);
                }
            }
            b"w" => self.state.pen.width = first.abs(),
            b"J" => self.state.pen.cap = cap(first),
            b"j" => self.state.pen.join = join(first),
            b"M" => self.state.pen.miter_limit = first.max(1.0),
            b"d" => self.set_dash(operands),
            b"gs" => self.graphics_state(operands, resources)?,

            b"m" | b"l" | b"c" | b"v" | b"y" | b"h" | b"re" => self.construct(word, operands)?,
            b"W" => self.pending_clip = Some(false),
            b"W*" => self.pending_clip = Some(true),
            b"n" => self.paint(None, false)?,
            b"f" | b"F" => self.paint(Some(false), false)?,
            b"f*" => self.paint(Some(true), false)?,
            b"S" => self.paint(None, true)?,
            b"B" => self.paint(Some(false), true)?,
            b"B*" => self.paint(Some(true), true)?,
            b"s" | b"b" | b"b*" => {
                self.construct(b"h", operands)?;
                let fill = (word != b"s").then_some(word == b"b*");
                self.paint(fill, true)?;
            }

            b"g" | b"G" | b"rg" | b"RG" | b"k" | b"K" | b"cs" | b"CS" | b"sc" | b"scn" | b"SC"
            | b"SCN"
                if self.color_locked => {}
            b"d1" => self.color_locked = true,
            b"g" => self.simple_color(false, ColorSpace::Gray, operands),
            b"G" => self.simple_color(true, ColorSpace::Gray, operands),
            b"rg" => self.simple_color(false, ColorSpace::Rgb, operands),
            b"RG" => self.simple_color(true, ColorSpace::Rgb, operands),
            b"k" => self.simple_color(false, ColorSpace::Cmyk, operands),
            b"K" => self.simple_color(true, ColorSpace::Cmyk, operands),
            b"cs" | b"CS" => {
                if let Some(space) = self.color_space(operands.first(), resources) {
                    self.ink(word == b"CS").set_space(space);
                }
            }
            b"sc" | b"scn" | b"SC" | b"SCN" => {
                let stroke = word[0] == b'S';
                if matches!(*self.ink(stroke).space, ColorSpace::Pattern(_)) {
                    self.set_pattern(stroke, operands, resources)?;
                } else {
                    let values: Vec<f64> = operands.iter().filter_map(Object::as_number).collect();
                    self.ink(stroke).set(&values);
                }
            }

            b"sh" => {
                if let Some(Object::Name(name)) = operands.first() {
                    self.shade(name, resources)?;
                }
            }

            b"BT" => {
                self.set_line(IDENTITY);
                self.text_clip.clear();
            }
            b"ET" => self.end_text(),
            b"Tm" => {
                if let Some(matrix) = numbers(operands) {
                    self.set_line(matrix);
                }
            }
            b"Tc" => self.state.char_space = first,
            b"Tw" => self.state.word_space = first,
            b"Tz" => self.state.stretch = first / 100.0,
            b"TL" => self.state.leading = first,
            b"Ts" => self.state.rise = first,
            b"Tr" => self.state.mode = first as i64,
            b"Tf" => {
                if let [Object::Name(name), size, ..] = operands {
                    self.state.font = self.font_by_name(name, resources);
                    self.state.size = size.as_number().unwrap_or(0.0);
                }
            }
            b"Td" | b"TD" => {
                let [x, y] = numbers(operands).unwrap_or_default();
                if word == b"TD" {
                    self.state.leading = -y;
                }
                self.move_line(x, y);
            }
            b"T*" => self.move_line(0.0, -self.state.leading),

            b"BMC" | b"BDC" => {
                if self.marked.len() >= MAX_SAVED_STATES {
                    return Err(Stop);
                }
                let marked = self.marked(word, operands, resources);
                self.marked.push(marked);
            }
            b"EMC" => {
                if let Some(marked) = self.marked.pop() {
                    self.show_as_drawn(&marked);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn ink(&mut self, stroke: bool) -> &mut Ink {
        if stroke {
            &mut self.state.stroke
        } else {
            &mut self.state.fill
        }
    }

    fn simple_color(&mut self, stroke: bool, space: ColorSpace, operands: &[Object]) {
        let values: Vec<f64> = operands.iter().filter_map(Object::as_number).collect();
        let ink = self.ink(stroke);
        ink.space = Rc::new(space);
        ink.set(&values);
    }

    fn color_space(
        &self,
        operand: Option<&Object>,
        resources: &PageResources,
    ) -> Option<Rc<ColorSpace>> {
        let object = operand?;
        let load = || {
            let space = ColorSpace::load(self.document, &resources.lookup, object);
            Ok::<_, Stop>(space.map(Rc::new))
        };
        cached(&resources.spaces, object.as_name()?, load).ok()?
    }

    /// Whether marked content belongs to a layer that is off.
    fn is_hidden(&self, operands: &[Object], resources: &PageResources) -> bool {
        let [Object::Name(tag), Object::Name(name), ..] = operands else {
            return false;
        };
        if tag != b"OC" || self.renderer.hidden.is_empty() {
            return false;
        }
        let hidden = cached(&resources.hidden, name, || {
            let layer = resources.lookup.find(self.document, "Properties", name);
            Ok::<_, Stop>(layer.map(|layer| self.is_off(&layer)))
        });
        hidden.ok().flatten().unwrap_or(false)
    }

    /// Whether an optional content group is off, or all of those that a
    /// membership dictionary lists.
    fn is_off(&self, layer: &Object) -> bool {
        let off = |group: &Object| {
            let group = group.as_reference();
            group.is_some_and(|group| self.renderer.hidden.contains(&group.number))
        };
        if off(layer) {
            return true;
        }
        let Ok(Object::Dict(dict)) = self.document.resolve(layer) else {
            return false;
        };
        match dict.get("OCGs") {
            Some(Object::Array(groups)) => !groups.is_empty() && groups.iter().all(off),
            Some(group) => off(group),
            None => false,
        }
    }

    fn set_dash(&mut self, operands: &[Object]) {
        let [Object::Array(pattern), rest @ ..] = operands else {
            return;
        };
        let pattern: Vec<f64> = pattern.iter().filter_map(Object::as_number).collect();
        let phase = rest.first().and_then(Object::as_number).unwrap_or(0.0);
        self.state.dash = if pattern.iter().any(|v| *v > 0.0) {
            Rc::new((pattern, phase))
        } else {
            Rc::default()
        };
    }

    fn graphics_state(
        &mut self,
        operands: &[Object],
        resources: &PageResources,
    ) -> Result<(), Stop> {
        let Some(Object::Name(name)) = operands.first() else {
            return Ok(());
        };
        let state = cached(&resources.states, name, || {
            let state = resources.lookup.find(self.document, "ExtGState", name);
            let state = state.and_then(|state| self.document.resolve(&state).ok());
            let Some(Object::Dict(mut dict)) = state else {
                return Ok(None);
            };
            for (key, value) in &mut dict.entries {
                if key != b"SMask"
                    && let Ok(resolved) = self.document.resolve(value)
                {
                    *value = resolved;
                }
            }
            Ok::<_, Stop>(Some(Rc::new(dict)))
        });
        let Some(dict) = state? else { return Ok(()) };
        for (key, value) in &dict.entries {
            let number = value.as_number();
            match (key.as_slice(), number) {
                (b"LW", Some(width)) => self.state.pen.width = width.abs(),
                (b"LC", Some(value)) => self.state.pen.cap = cap(value),
                (b"LJ", Some(value)) => self.state.pen.join = join(value),
                (b"ML", Some(limit)) => self.state.pen.miter_limit = limit.max(1.0),
                (b"ca", Some(alpha)) => self.state.fill.alpha = alpha.clamp(0.0, 1.0),
                (b"CA", Some(alpha)) => self.state.stroke.alpha = alpha.clamp(0.0, 1.0),
                (b"D", _) => self.set_dash(value.as_array().unwrap_or_default()),
                (b"Font", _) => {
                    if let [font, size, ..] = value.as_array().unwrap_or_default() {
                        self.state.font = self.font(font);
                        self.state.size = size.as_number().unwrap_or(0.0);
                    }
                }
                (b"SMask", _) => self.state.mask = self.soft_mask(value)?,
                (b"BM", _) => {
                    // Of several the first known one counts.
                    let one = std::slice::from_ref(value);
                    let mut modes = value.as_array().unwrap_or(one).iter();
                    let mode = modes.find_map(|mode| blend(mode.as_name()?));
                    self.state.blend = mode.unwrap_or_default();
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn construct(&mut self, word: &[u8], operands: &[Object]) -> Result<(), Stop> {
        if self.path.len() >= self.document.limits().path_points {
            return Err(Stop);
        }
        let matrix = self.state.matrix;
        let at = |x: f64, y: f64| apply(matrix, x, y);
        let seg = match word {
            b"m" => {
                let Some([x, y]) = numbers(operands) else {
                    return Ok(());
                };
                self.point = [x, y];
                // Of several moves in a row the last one counts.
                if matches!(self.path.last(), Some(Seg::Move(_))) {
                    self.path.pop();
                }
                self.path.push(Seg::Move(at(x, y)));
                return Ok(());
            }
            b"re" => {
                if let Some([x, y, w, h]) = numbers(operands) {
                    self.path.extend([
                        Seg::Move(at(x, y)),
                        Seg::Line(at(x + w, y)),
                        Seg::Line(at(x + w, y + h)),
                        Seg::Line(at(x, y + h)),
                        Seg::Close,
                    ]);
                    self.point = [x, y];
                }
                return Ok(());
            }
            b"h" => {
                if !matches!(self.path.last(), None | Some(Seg::Close)) {
                    self.path.push(Seg::Close);
                }
                return Ok(());
            }
            b"l" => numbers(operands).map(|[x, y]| {
                self.point = [x, y];
                Seg::Line(at(x, y))
            }),
            b"c" => numbers(operands).map(|[a, b, c, d, x, y]| {
                self.point = [x, y];
                Seg::Cubic(at(a, b), at(c, d), at(x, y))
            }),
            b"v" => numbers(operands).map(|[c, d, x, y]| {
                let [a, b] = std::mem::replace(&mut self.point, [x, y]);
                Seg::Cubic(at(a, b), at(c, d), at(x, y))
            }),
            _ => numbers(operands).map(|[a, b, x, y]| {
                self.point = [x, y];
                Seg::Cubic(at(a, b), at(x, y), at(x, y))
            }),
        };
        let Some(seg) = seg else { return Ok(()) };
        match self.path.last() {
            // A line without a start is a mistake that other readers skip.
            None => return Ok(()),
            Some(Seg::Close) => {
                let mut back = self.path.iter().rev();
                let start = back.find(|seg| matches!(seg, Seg::Move(_)));
                self.path.extend(start.copied());
            }
            _ => {}
        }
        self.path.push(seg);
        Ok(())
    }

    /// Ends the path: paints it and then uses it as a clip if asked to.
    fn paint(&mut self, fill: Option<bool>, stroke: bool) -> Result<(), Stop> {
        let mut path = std::mem::take(&mut self.path);
        if !path.iter().all(Seg::is_finite) {
            path.clear();
        }
        if let Some(even_odd) = fill {
            self.fill_path(&path, even_odd)?;
        }
        if stroke {
            self.stroke_path(&path)?;
        }
        if let Some(even_odd) = self.pending_clip.take() {
            let work = &mut self.canvas.work;
            self.state.clip.intersect(&path, even_odd, TOLERANCE, work);
        }
        path.clear();
        self.path = path;
        Ok(())
    }

    fn is_off_now(&self) -> bool {
        self.marked.iter().any(|marked| marked.hidden) || self.state.clip.is_empty()
    }

    fn draw_object(
        &mut self,
        operands: &[Object],
        resources: &Rc<PageResources>,
    ) -> Result<(), Stop> {
        let Some(Object::Name(name)) = operands.first() else {
            return Ok(());
        };
        let object = cached(&resources.objects, name, || {
            match resources.lookup.find(self.document, "XObject", name) {
                Some(object) => self.load_object(&object),
                None => Ok(None),
            }
        })?;
        match object.as_deref() {
            Some(XObject::Form(form)) if !self.is_off_now() => self.draw_form(form, resources),
            Some(XObject::Image(image)) if !self.is_off_now() => self.draw_image(image, resources),
            _ => Ok(()),
        }
    }

    fn draw_form(&mut self, form: &Form, resources: &Rc<PageResources>) -> Result<(), Stop> {
        if !form.group {
            return self.draw_content(form, form.matrix, resources);
        }
        let state = self.state.clone();
        let from = self.canvas.items.len();
        self.last_text = None;
        self.state.fill.alpha = 1.0;
        self.state.stroke.alpha = 1.0;
        self.state.blend = Blend::Normal;
        self.state.mask = None;
        self.draw_content(form, form.matrix, resources)?;
        self.state = state;
        let blends = |item: &Item| matches!(item, Item::Layer(l) if l.blend != Blend::Normal);
        if form.isolated && self.canvas.items[from..].iter().any(blends) {
            let items = self.canvas.items.split_off(from);
            self.canvas.items.push(Item::Layer(Layer {
                items,
                ..Layer::default()
            }));
        }
        let (alpha, blend) = (self.state.fill.alpha, self.state.blend);
        let mask = self.state.mask.clone();
        self.combine(from, alpha, blend, mask.as_ref())
    }

    /// Runs the content of a form, with `matrix` before the current one.
    fn draw_content(
        &mut self,
        form: &Form,
        matrix: Matrix,
        resources: &Rc<PageResources>,
    ) -> Result<(), Stop> {
        if self.depth >= MAX_DEPTH {
            return Ok(());
        }
        self.depth += 1;
        // A form keeps its changes to itself, also when its q and Q do not
        // match.
        let state = self.state.clone();
        let saved = std::mem::take(&mut self.saved);
        let path = std::mem::take(&mut self.path);
        let marked = std::mem::take(&mut self.marked);
        let text_clip = std::mem::take(&mut self.text_clip);
        let pattern_text = std::mem::take(&mut self.pattern_text);
        let text = (self.text_matrix, self.line_matrix, self.color_locked);
        self.state.matrix = multiply(matrix, state.matrix);
        let base = std::mem::replace(&mut self.base, self.state.matrix);
        let drawn = self.canvas.items.len();
        if let Some(bounds) = &form.bounds {
            self.clip_to(bounds);
        }
        if !self.state.clip.is_empty() {
            self.color_locked |= form.uncolored;
            let own = form.resources.as_ref().unwrap_or(resources);
            self.run(&form.content, own)?;
        }
        if let Some(bounds) = form.bounds.as_ref().filter(|_| self.depth == 1) {
            let corners = [
                (bounds.x0, bounds.y0),
                (bounds.x1, bounds.y0),
                (bounds.x0, bounds.y1),
                (bounds.x1, bounds.y1),
            ];
            let corners = corners.map(|(x, y)| apply(self.base, x, y));
            let least = |axis: usize| corners.iter().map(|p| p[axis]).fold(f64::MAX, f64::min);
            let most = |axis: usize| corners.iter().map(|p| p[axis]).fold(f64::MIN, f64::max);
            self.figures.push(Figure {
                area: [least(0), least(1), most(0), most(1)],
                drawn: count(self.canvas.items.get(drawn..).unwrap_or_default()),
            });
        }
        self.state = state;
        self.saved = saved;
        self.path = path;
        self.marked = marked;
        self.text_clip = text_clip;
        self.pattern_text = pattern_text;
        self.base = base;
        (self.text_matrix, self.line_matrix, self.color_locked) = text;
        self.pending_clip = None;
        self.depth -= 1;
        Ok(())
    }

    /// Clips to a rectangle in user space.
    fn clip_to(&mut self, rect: &Rect) {
        let path = rect_path(rect).map(|seg| seg.map(self.state.matrix));
        let work = &mut self.canvas.work;
        self.state.clip.intersect(&path, false, TOLERANCE, work);
    }

    fn load_object(&mut self, object: &Object) -> Result<Option<Rc<XObject>>, Stop> {
        let number = object.as_reference().map(|reference| reference.number);
        if let Some(object) = number.and_then(|number| self.forms.get(&number)) {
            return Ok(object.clone());
        }
        let loaded = match self.document.resolve(object) {
            Ok(Object::Stream(stream)) => {
                let get = |key| {
                    self.document
                        .lookup(&stream.dict, key)
                        .unwrap_or(Object::Null)
                };
                if stream
                    .dict
                    .get("OC")
                    .is_some_and(|layer| self.is_off(layer))
                {
                    None
                } else if get("Subtype").is_name("Form") {
                    let content = self.decode(&stream)?;
                    content.map(|content| XObject::Form(self.form(&stream.dict, content)))
                } else if get("Subtype").is_name("Image") {
                    Some(XObject::Image(Image {
                        number,
                        dict: stream.dict.clone(),
                        data: ImageData::Stream(stream),
                        loaded: OnceCell::new(),
                    }))
                } else {
                    None
                }
            }
            _ => None,
        };
        let loaded = loaded.map(Rc::new);
        if let Some(number) = number {
            self.forms.insert(number, loaded.clone());
        }
        Ok(loaded)
    }

    fn decode(&mut self, stream: &Stream) -> Result<Option<Vec<u8>>, Stop> {
        match self.document.decode_data(stream, self.decoded, 0) {
            Ok(data) => {
                self.decoded -= data.len();
                Ok(Some(data))
            }
            Err(Error::LimitExceeded(_)) => Err(Stop),
            Err(_) => Ok(None),
        }
    }

    fn form(&self, dict: &Dict, content: Vec<u8>) -> Form {
        let get = |key| self.document.lookup(dict, key).unwrap_or(Object::Null);
        let matrix = self.document.numbers_of(&get("Matrix"), 6);
        let group = get("Group");
        let resources = match get("Resources") {
            Object::Dict(dict) => Some(Rc::new(PageResources::new(dict))),
            _ => None,
        };
        let of_group = |key| {
            let value = group
                .as_dict()
                .map(|group| self.document.lookup(group, key));
            value.and_then(Result::ok).unwrap_or(Object::Null)
        };
        let is_group = of_group("S").is_name("Transparency");
        let space = of_group("CS");
        let space = resources
            .as_ref()
            .filter(|_| space != Object::Null)
            .and_then(|own| ColorSpace::load(self.document, &own.lookup, &space));
        Form {
            content,
            matrix: matrix
                .and_then(|matrix| Matrix::try_from(matrix).ok())
                .unwrap_or(IDENTITY),
            bounds: self.document.rect(&get("BBox")),
            resources,
            group: is_group,
            isolated: of_group("I") == Object::Bool(true),
            space,
            uncolored: false,
        }
    }
}

fn cap(value: f64) -> Cap {
    match value as i64 {
        1 => Cap::Round,
        2 => Cap::Square,
        _ => Cap::Butt,
    }
}

fn join(value: f64) -> Join {
    match value as i64 {
        1 => Join::Round,
        2 => Join::Bevel,
        _ => Join::Miter,
    }
}

fn blend(name: &[u8]) -> Option<Blend> {
    Some(match name {
        b"Normal" | b"Compatible" => Blend::Normal,
        b"Multiply" => Blend::Multiply,
        b"Screen" => Blend::Screen,
        b"Overlay" => Blend::Overlay,
        b"Darken" => Blend::Darken,
        b"Lighten" => Blend::Lighten,
        b"ColorDodge" => Blend::ColorDodge,
        b"ColorBurn" => Blend::ColorBurn,
        b"HardLight" => Blend::HardLight,
        b"SoftLight" => Blend::SoftLight,
        b"Difference" => Blend::Difference,
        b"Exclusion" => Blend::Exclusion,
        b"Hue" => Blend::Hue,
        b"Saturation" => Blend::Saturation,
        b"Color" => Blend::Color,
        b"Luminosity" => Blend::Luminosity,
        _ => return None,
    })
}
