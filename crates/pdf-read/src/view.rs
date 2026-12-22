//! Pages as display lists.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use ed_render::{Color, DisplayList, FontId, Glyph, Item, PathCmd};

use crate::canvas::{self, Canvas, Stop, Stroke, TOLERANCE};
use crate::color::ColorSpace;
use crate::document::{Document, Page, Rect};
use crate::glyphs::{DrawFont, FontRequest, FontSource, Outline, Type3};
use crate::image::{Bitmap, Loaded, Loader, Picture, Unsupported};
use crate::matrix::{IDENTITY, Matrix, apply, invert, multiply};
use crate::object::{Dict, Object, Stream};
use crate::parse::{Parser, Token};
use crate::path::{self, Cap, Clip, Join, Pen, Seg, bounds, contains, coverage, rect_path};
use crate::resources::{Cache, Resources, cached};
use crate::text::inline_data;
use crate::{Error, filter, xref};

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

    pub fn document(&self) -> &Arc<Document> {
        &self.document
    }

    /// Draws the page at `index`, counted from 0. `scale` is the size of a
    /// PDF unit (1/72 inch) in pixels.
    pub fn page(&mut self, index: usize, scale: f64) -> Result<PageView, Error> {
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
            unsupported: BTreeSet::new(),
            glyphs: 0,
            used_fonts: BTreeSet::new(),
            procedures: HashMap::new(),
            text_matrix: IDENTITY,
            line_matrix: IDENTITY,
            text_clip: Vec::new(),
            color_locked: false,
            last_text: None,
            page: index,
            pictures: BTreeMap::new(),
        };
        let resources = Rc::new(PageResources::new(page.resources.clone()));
        let truncated = drawer.run(&content, &resources, 0).is_err();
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
    /// Alpha of the transparency groups around.
    group_alpha: f64,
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
            group_alpha: 1.0,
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
            hidden: Cache::default(),
            fonts: Cache::default(),
        }
    }
}

enum XObject {
    Form(Form),
    Image(Image),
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
    /// Uses the colour that is set when it is drawn.
    uncolored: bool,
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
    /// For each open marked content, whether its layer is off.
    marked: Vec<bool>,
    unsupported: BTreeSet<&'static str>,
    glyphs: usize,
    used_fonts: BTreeSet<usize>,
    /// Type 3 glyphs, by font and code.
    procedures: HashMap<(usize, u32), Option<Rc<Form>>>,
    text_matrix: Matrix,
    line_matrix: Matrix,
    /// Glyphs that become a clip at the end of the text object.
    text_clip: Vec<Seg>,
    /// Inside a glyph or pattern that has no colours of its own.
    color_locked: bool,
    /// The item that more text of the same colour may be added to.
    last_text: Option<usize>,
    page: usize,
    pictures: BTreeMap<String, Picture>,
}

fn numbers<const N: usize>(operands: &[Object]) -> Option<[f64; N]> {
    let mut out = [0.0; N];
    for (index, value) in out.iter_mut().enumerate() {
        *value = operands.get(index)?.as_number()?;
    }
    Some(out)
}

impl Drawer<'_> {
    fn run(
        &mut self,
        content: &[u8],
        resources: &Rc<PageResources>,
        depth: usize,
    ) -> Result<(), Stop> {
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
                        b"Do" => self.draw_object(&operands, resources, depth)?,
                        b"Tj" | b"TJ" | b"'" | b"\"" => {
                            self.show_operator(word, &operands, resources, depth)?;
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
            b"gs" => self.graphics_state(operands, resources),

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
                    if matches!(*space, ColorSpace::Pattern) {
                        self.unsupported.insert("pattern");
                    }
                    self.ink(word == b"CS").set_space(space);
                }
            }
            b"sc" | b"scn" | b"SC" | b"SCN" => {
                let values: Vec<f64> = operands.iter().filter_map(Object::as_number).collect();
                self.ink(word[0] == b'S').set(&values);
            }

            b"sh" => {
                self.unsupported.insert("shading");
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
                let hidden = word == b"BDC" && self.is_hidden(operands, resources);
                if self.marked.len() >= MAX_SAVED_STATES {
                    return Err(Stop);
                }
                self.marked.push(hidden);
            }
            b"EMC" => {
                self.marked.pop();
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

    fn graphics_state(&mut self, operands: &[Object], resources: &PageResources) {
        let Some(Object::Name(name)) = operands.first() else {
            return;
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
        let Ok(Some(dict)) = state else { return };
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
                (b"SMask", _) if !value.is_name("None") => {
                    self.unsupported.insert("soft mask");
                }
                (b"BM", _) => {
                    let mode = value.as_array().and_then(<[Object]>::first);
                    let mode = mode.unwrap_or(value);
                    if !mode.is_name("Normal") && !mode.is_name("Compatible") {
                        self.unsupported.insert("blend mode");
                    }
                }
                _ => {}
            }
        }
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
        self.marked.contains(&true) || self.state.clip.is_empty()
    }

    fn fill_path(&mut self, path: &[Seg], even_odd: bool) -> Result<(), Stop> {
        if self.is_off_now() {
            return Ok(());
        }
        let state = &self.state;
        match &state.fill.paint {
            Paint::Color(rgb) => {
                let color = color(*rgb, state.fill.alpha * state.group_alpha);
                self.canvas.fill(path, even_odd, &state.clip, color)
            }
            Paint::Nothing => Ok(()),
        }
    }

    fn stroke_path(&mut self, path: &[Seg]) -> Result<(), Stop> {
        if self.is_off_now() {
            return Ok(());
        }
        let state = &self.state;
        let stroke = Stroke {
            pen: state.pen,
            dash: &state.dash.0,
            phase: state.dash.1,
            matrix: state.matrix,
        };
        match &state.stroke.paint {
            Paint::Color(rgb) => {
                let color = color(*rgb, state.stroke.alpha * state.group_alpha);
                self.canvas.stroke(path, &stroke, &state.clip, color)
            }
            Paint::Nothing => Ok(()),
        }
    }

    fn draw_object(
        &mut self,
        operands: &[Object],
        resources: &Rc<PageResources>,
        depth: usize,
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
            Some(XObject::Form(form)) if !self.is_off_now() => {
                self.draw_form(form, resources, depth)
            }
            Some(XObject::Image(image)) if !self.is_off_now() => self.draw_image(image, resources),
            _ => Ok(()),
        }
    }

    fn draw_form(
        &mut self,
        form: &Form,
        resources: &Rc<PageResources>,
        depth: usize,
    ) -> Result<(), Stop> {
        if depth >= MAX_DEPTH {
            return Ok(());
        }
        // A form keeps its changes to itself, also when its q and Q do not
        // match.
        let state = self.state.clone();
        let saved = std::mem::take(&mut self.saved);
        let path = std::mem::take(&mut self.path);
        let marked = std::mem::take(&mut self.marked);
        let text_clip = std::mem::take(&mut self.text_clip);
        let text = (self.text_matrix, self.line_matrix, self.color_locked);
        self.state.matrix = multiply(form.matrix, state.matrix);
        if form.group {
            self.state.group_alpha *= state.fill.alpha;
            self.state.fill.alpha = 1.0;
            self.state.stroke.alpha = 1.0;
        }
        if let Some(bounds) = &form.bounds {
            self.clip_to(bounds);
        }
        if !self.state.clip.is_empty() {
            self.color_locked |= form.uncolored;
            let own = form.resources.as_ref().unwrap_or(resources);
            self.run(&form.content, own, depth + 1)?;
        }
        self.state = state;
        self.saved = saved;
        self.path = path;
        self.marked = marked;
        self.text_clip = text_clip;
        (self.text_matrix, self.line_matrix, self.color_locked) = text;
        self.pending_clip = None;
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
                    match self.document.decode_data(&stream, self.decoded, 0) {
                        Ok(content) => {
                            self.decoded -= content.len();
                            Some(XObject::Form(self.form(&stream.dict, content)))
                        }
                        Err(Error::LimitExceeded(_)) => return Err(Stop),
                        Err(_) => None,
                    }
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

    fn form(&self, dict: &Dict, content: Vec<u8>) -> Form {
        let get = |key| self.document.lookup(dict, key).unwrap_or(Object::Null);
        let matrix = self.document.numbers_of(&get("Matrix"), 6);
        let group = get("Group");
        Form {
            content,
            matrix: matrix
                .and_then(|matrix| Matrix::try_from(matrix).ok())
                .unwrap_or(IDENTITY),
            bounds: self.document.rect(&get("BBox")),
            resources: match get("Resources") {
                Object::Dict(dict) => Some(Rc::new(PageResources::new(dict))),
                _ => None,
            },
            group: group.as_dict().is_some_and(|group| {
                let kind = self.document.lookup(group, "S");
                kind.is_ok_and(|kind| kind.is_name("Transparency"))
            }),
            uncolored: false,
        }
    }
}

/// The largest total size of the pictures kept between pages.
const MAX_KEPT_PICTURES: usize = 96 << 20;

/// Pictures.
impl Drawer<'_> {
    /// Reads `entries ID data EI`, where entries have short names.
    fn inline_image(&self, parser: &mut Parser, content: &[u8]) -> Option<Image> {
        let mut dict = Dict::default();
        loop {
            let key = match parser.token() {
                Token::Keyword(b"ID") => break,
                Token::Keyword(b"EI") | Token::End => return None,
                Token::Name(key) => key,
                _ => continue,
            };
            let key = match key.as_slice() {
                b"BPC" => b"BitsPerComponent".to_vec(),
                b"CS" => b"ColorSpace".to_vec(),
                b"D" => b"Decode".to_vec(),
                b"DP" => b"DecodeParms".to_vec(),
                b"F" => b"Filter".to_vec(),
                b"H" => b"Height".to_vec(),
                b"IM" => b"ImageMask".to_vec(),
                b"W" => b"Width".to_vec(),
                _ => key,
            };
            let value = parser.token();
            if matches!(value, Token::End) {
                return None;
            }
            dict.entries.push((key, parser.object_from(value, 0).ok()?));
        }
        let data = inline_data(parser, content).to_vec();
        Some(Image {
            number: None,
            dict,
            data: ImageData::Inline(data),
            loaded: OnceCell::new(),
        })
    }

    fn load_image(
        &mut self,
        image: &Image,
        resources: &PageResources,
        pixels: bool,
    ) -> Option<Loaded> {
        let document = self.document;
        let mut loader = Loader {
            document,
            resources: &resources.lookup,
            max_pixels: document.limits().picture_pixels,
            budget: &mut self.decoded,
        };
        let decode = |limit| match &image.data {
            ImageData::Stream(stream) => document.decode_at(stream, limit, 0),
            ImageData::Inline(data) => {
                let filters = xref::filters(&image.dict, "Filter", "DecodeParms", |object| {
                    document.resolve(object)
                })?;
                filter::decode(data, filters, limit)
            }
        };
        match loader.load(&image.dict, &decode, pixels) {
            Ok(loaded) => Some(loaded),
            Err(Unsupported(what)) => {
                self.unsupported.insert(what);
                None
            }
        }
    }

    /// Paints a picture on the unit square of user space. Items hold only
    /// upright pictures, so all others are turned here.
    fn draw_image(&mut self, image: &Image, resources: &Rc<PageResources>) -> Result<(), Stop> {
        if self.is_off_now() {
            return Ok(());
        }
        // From the picture, with its first row at the top, to pixels.
        let matrix = multiply([1.0, 0.0, 0.0, -1.0, 0.0, 1.0], self.state.matrix);
        let unit = Rect {
            x0: 0.0,
            y0: 0.0,
            x1: 1.0,
            y1: 1.0,
        };
        let corners = rect_path(&unit).map(|seg| seg.map(matrix));
        let area = bounds(&corners);
        let clip = self.state.clip.clone();
        let Some(visible) = clip.rect.intersection(&area) else {
            return Ok(());
        };
        if !corners.iter().all(Seg::is_finite) {
            return Ok(());
        }
        self.canvas.spend(1)?;
        let alpha = self.state.fill.alpha * self.state.group_alpha;
        let ink = match &self.state.fill.paint {
            Paint::Color(rgb) => Some(rgb.map(|v| (v * 255.0 + 0.5) as u8)),
            Paint::Nothing => None,
        };
        let [a, b, c, d, ..] = matrix;
        let small = 1e-3 * (a.abs() + b.abs() + c.abs() + d.abs());
        let turned = if b.abs() + c.abs() < small {
            Some((false, a < 0.0, d < 0.0))
        } else if a.abs() + d.abs() < small {
            Some((true, c < 0.0, b < 0.0))
        } else {
            None
        };
        let turned = turned.filter(|_| clip.shape.is_none());

        let stencil = self.document.lookup(&image.dict, "ImageMask") == Ok(Object::Bool(true));
        let tint = ink.filter(|_| stencil);
        if stencil && tint.is_none() {
            return Ok(());
        }
        let name = match image.number {
            Some(number) => format!("pdf-{number}"),
            None => format!("pdf-page{}-{}", self.page, self.pictures.len()),
        };
        let (key, rect) = if let Some(turn) = turned {
            let tint = tint.map(|[r, g, b]| format!("-{r:02x}{g:02x}{b:02x}"));
            let (turn_x, flip_x, flip_y) = turn;
            let key = format!(
                "{name}-{}{}{}-{:03}{}",
                u8::from(turn_x),
                u8::from(flip_x),
                u8::from(flip_y),
                (alpha * 100.0).round(),
                tint.unwrap_or_default()
            );
            if !self.reuse(&key) {
                let same = turn == (false, false, false) && alpha >= 1.0 && !stencil;
                if same && image.loaded.get().is_none() {
                    let loaded = self.load_image(image, resources, false);
                    let picture = match loaded {
                        Some(Loaded::Jpeg(data)) => Picture::Jpeg(data),
                        Some(Loaded::Bitmap(bitmap)) => picture(bitmap),
                        _ => return Ok(()),
                    };
                    self.keep(&key, picture, image.number.is_some());
                } else {
                    let Some(mut bitmap) = self.pixels(image, resources, |bitmap| {
                        bitmap.turn(turn_x, flip_x, flip_y)
                    }) else {
                        return Ok(());
                    };
                    ink.filter(|_| stencil).inspect(|ink| bitmap.paint(*ink));
                    bitmap.fade(alpha);
                    self.keep(&key, picture(bitmap), image.number.is_some());
                }
            }
            (key, area)
        } else {
            let limit = self.document.limits().picture_pixels;
            let work = &mut self.canvas.work;
            let shape = clip.apply(&corners, TOLERANCE, work);
            let shape = path::polygons(shape.as_deref().unwrap_or(&corners), TOLERANCE);
            let resampled = self.pixels(image, resources, |bitmap| {
                resample(bitmap, matrix, &visible, &shape, limit)
            });
            let Some(mut bitmap) = resampled else {
                return Ok(());
            };
            tint.inspect(|ink| bitmap.paint(*ink));
            bitmap.fade(alpha);
            let key = format!("pdf-page{}-{}", self.page, self.pictures.len());
            self.keep(&key, picture(bitmap), false);
            (key, visible)
        };
        self.canvas.items.push(if contains(&clip.rect, &rect) {
            Item::Image {
                rect: canvas::ed_rect(&rect),
                media: key,
            }
        } else {
            Item::ClippedImage {
                clip: canvas::ed_rect(&visible),
                image: canvas::ed_rect(&rect),
                media: key,
            }
        });
        Ok(())
    }

    /// Runs `change` on the pixels of a picture, which are read only once.
    fn pixels(
        &mut self,
        image: &Image,
        resources: &PageResources,
        change: impl FnOnce(&Bitmap) -> Bitmap,
    ) -> Option<Bitmap> {
        let loaded = image
            .loaded
            .get_or_init(|| self.load_image(image, resources, true));
        let (Loaded::Bitmap(bitmap) | Loaded::Stencil(bitmap)) = loaded.as_ref()? else {
            return None;
        };
        let bitmap = change(bitmap);
        let Some(left) = self.decoded.checked_sub(bitmap.pixels.len()) else {
            self.unsupported.insert("very large picture");
            return None;
        };
        self.decoded = left;
        Some(bitmap)
    }

    /// Whether the page or a page before has made this picture.
    fn reuse(&mut self, key: &str) -> bool {
        if self.pictures.contains_key(key) {
            return true;
        }
        let known = self.renderer.pictures.get(key).cloned();
        let found = known.map(|picture| self.pictures.insert(key.to_owned(), picture));
        found.is_some()
    }

    fn keep(&mut self, key: &str, picture: Picture, between_pages: bool) {
        if between_pages && picture.size() <= MAX_KEPT_PICTURES {
            let renderer = &mut *self.renderer;
            if renderer.picture_bytes + picture.size() > MAX_KEPT_PICTURES {
                renderer.pictures.clear();
                renderer.picture_bytes = 0;
            }
            renderer.picture_bytes += picture.size();
            renderer.pictures.insert(key.to_owned(), picture.clone());
        }
        self.pictures.insert(key.to_owned(), picture);
    }
}

fn picture(bitmap: Bitmap) -> Picture {
    Picture::Rgba {
        width: bitmap.width as u32,
        height: bitmap.height as u32,
        pixels: bitmap.pixels.into(),
    }
}

/// The part of a turned or cut picture that covers `visible`. `matrix` takes
/// the unit square to the page and `shape` is what shows of it there.
fn resample(
    bitmap: &Bitmap,
    matrix: Matrix,
    visible: &Rect,
    shape: &[path::Polygon],
    limit: usize,
) -> Bitmap {
    let across = bitmap.width as f64 / matrix[0].hypot(matrix[1]).max(1e-6);
    let down = bitmap.height as f64 / matrix[2].hypot(matrix[3]).max(1e-6);
    // As fine as the picture, but not without need, and not so coarse that
    // the edges look rough.
    let source = across.min(down);
    let mut density = source.clamp(2.0, 4.0);
    let area = visible.width() * visible.height();
    density = density.min((limit as f64 / 2.0 / area).sqrt());
    let size = |length: f64| ((length * density).ceil() as usize).max(1);
    let (width, height) = (size(visible.width()), size(visible.height()));

    let by = (source / density) as usize;
    let small = (by > 1).then(|| bitmap.shrink(by));
    let bitmap = small.as_ref().unwrap_or(bitmap);

    let to_grid = [
        width as f64 / visible.width(),
        0.0,
        0.0,
        height as f64 / visible.height(),
        -visible.x0 * width as f64 / visible.width(),
        -visible.y0 * height as f64 / visible.height(),
    ];
    let polygons: Vec<path::Polygon> = shape
        .iter()
        .map(|polygon| polygon.iter().map(|p| apply(to_grid, p[0], p[1])).collect())
        .collect();
    let covered = coverage(&polygons, width, height);
    let mut pixels = vec![0; width * height * 4];
    if let Some(back) = invert(multiply(matrix, to_grid)) {
        let out = pixels.as_chunks_mut::<4>().0.iter_mut().zip(&covered);
        for (index, (out, &covered)) in out.enumerate().filter(|(_, (_, covered))| **covered > 0) {
            let (x, y) = (index % width, index / width);
            let [u, v] = apply(back, x as f64 + 0.5, y as f64 + 0.5);
            let [r, g, b, a] = bitmap.at(u * bitmap.width as f64, v * bitmap.height as f64);
            if a > 0.0 {
                let color = |v: f32| (v * 255.0 / a + 0.5) as u8;
                let alpha = a * f32::from(covered) / 255.0 + 0.5;
                *out = [color(r), color(g), color(b), alpha as u8];
            }
        }
    }
    Bitmap {
        width,
        height,
        pixels,
    }
}

/// Text.
impl Drawer<'_> {
    fn set_line(&mut self, matrix: Matrix) {
        self.line_matrix = matrix;
        self.text_matrix = matrix;
    }

    fn move_line(&mut self, x: f64, y: f64) {
        let shift = [1.0, 0.0, 0.0, 1.0, x, y];
        self.set_line(multiply(shift, self.line_matrix));
    }

    fn end_text(&mut self) {
        if !self.text_clip.is_empty() {
            let path = std::mem::take(&mut self.text_clip);
            let work = &mut self.canvas.work;
            self.state.clip.intersect(&path, false, TOLERANCE, work);
        }
    }

    fn font_by_name(&mut self, name: &[u8], resources: &PageResources) -> Option<usize> {
        let font = cached(&resources.fonts, name, || {
            let font = resources.lookup.find(self.document, "Font", name);
            Ok::<_, Stop>(font.and_then(|font| self.font(&font)))
        });
        font.ok().flatten()
    }

    fn font(&mut self, object: &Object) -> Option<usize> {
        let number = object.as_reference().map(|reference| reference.number);
        if let Some(index) = number.and_then(|number| self.renderer.font_numbers.get(&number)) {
            return Some(*index);
        }
        let Ok(Object::Dict(dict)) = self.document.resolve(object) else {
            return None;
        };
        let source = self.renderer.source.as_ref();
        let font = DrawFont::load(self.document, &dict, &mut self.decoded, source);
        let index = self.renderer.fonts.len();
        self.renderer.fonts.push(Arc::new(font));
        if let Some(number) = number {
            self.renderer.font_numbers.insert(number, index);
        }
        Some(index)
    }

    fn show_operator(
        &mut self,
        word: &[u8],
        operands: &[Object],
        resources: &Rc<PageResources>,
        depth: usize,
    ) -> Result<(), Stop> {
        let mut operand = operands.first();
        if word == b"\"" {
            [self.state.word_space, self.state.char_space] = numbers(operands).unwrap_or_default();
            operand = operands.get(2);
        }
        if word == b"\"" || word == b"'" {
            self.move_line(0.0, -self.state.leading);
        }
        let Some(operand) = operand else {
            return Ok(());
        };
        let items = match operand {
            Object::Array(items) => items.as_slice(),
            other => std::slice::from_ref(other),
        };
        for item in items {
            match item {
                Object::String(bytes) => self.show(bytes, resources, depth)?,
                other => {
                    let shift = other.as_number().unwrap_or(0.0) / -1000.0 * self.state.size;
                    self.advance(shift);
                }
            }
        }
        Ok(())
    }

    fn advance(&mut self, shift: f64) {
        let font = self.state.font.map(|font| &self.renderer.fonts[font]);
        let shift = if font.is_some_and(|font| font.codes.vertical) {
            [1.0, 0.0, 0.0, 1.0, 0.0, shift]
        } else {
            [1.0, 0.0, 0.0, 1.0, shift * self.state.stretch, 0.0]
        };
        self.text_matrix = multiply(shift, self.text_matrix);
    }

    fn show(
        &mut self,
        mut bytes: &[u8],
        resources: &Rc<PageResources>,
        depth: usize,
    ) -> Result<(), Stop> {
        let Some(index) = self.state.font else {
            return Ok(());
        };
        let font = self.renderer.fonts[index].clone();
        self.used_fonts.insert(index);
        let (size, stretch) = (self.state.size, self.state.stretch);
        let across = [size * stretch, 0.0, 0.0, size, 0.0, self.state.rise];
        let visible = !self.is_off_now();
        while !bytes.is_empty() {
            let shown = font.codes.next(&mut bytes);
            self.glyphs += 1;
            if self.glyphs > self.document.limits().glyphs {
                return Err(Stop);
            }
            let mut matrix = multiply(multiply(across, self.text_matrix), self.state.matrix);
            if font.codes.vertical {
                // The origin is at the top centre of the character cell.
                matrix = multiply([1.0, 0.0, 0.0, 1.0, -0.5, -0.88], matrix);
            }
            if !visible || !matrix.iter().all(|v| v.is_finite()) {
                // Only moves on.
            } else if let Some(type3) = &font.type3 {
                self.draw_procedure(index, type3, shown.code, matrix, resources, depth)?;
            } else if let Some(outline) = font.outline(&shown) {
                self.draw_glyph(index, shown.code, &outline, matrix)?;
            }
            let mut shift = shown.advance * size + self.state.char_space;
            if shown.is_space {
                shift += self.state.word_space;
            }
            self.advance(shift);
        }
        Ok(())
    }

    fn draw_glyph(
        &mut self,
        font: usize,
        code: u32,
        outline: &Outline,
        matrix: Matrix,
    ) -> Result<(), Stop> {
        let state = &self.state;
        let mode = state.mode;
        let [a, b, c, d, x, y] = matrix;
        // Text on the page is mostly upright and not clipped.
        let area = bounds(&rect_path(&outline.bounds).map(|seg| seg.map(matrix)));
        if mode < 4 && state.clip.is_outside(&area) {
            return Ok(());
        }
        if let (0, Paint::Color(rgb)) = (mode, &state.fill.paint)
            && state.clip.shape.is_none()
            && contains(&state.clip.rect, &area)
        {
            let color = color(*rgb, state.fill.alpha * state.group_alpha);
            let upright = b.abs() + c.abs() + (a + d).abs() < 1e-4 * a.abs() && a > 0.0;
            self.canvas.spend(outline.path.len())?;
            let last = self
                .last_text
                .filter(|last| last + 1 == self.canvas.items.len());
            let last = last.map(|last| &mut self.canvas.items[last]);
            if let (Some(first), true) = (self.renderer.first_font, upright) {
                let glyph = Glyph {
                    font: FontId(first.saturating_add(font as u32)),
                    id: code,
                    x: 0.0,
                    y: 0.0,
                };
                if let Some(Item::Glyphs {
                    origin,
                    size,
                    color: same,
                    glyphs,
                }) = last
                    && *same == color
                    && (*size - a as f32).abs() < 1e-3
                    && origin.y == y as f32
                    && glyphs.len() < MAX_RUN
                {
                    let x = x as f32 - origin.x;
                    glyphs.push(Glyph { x, ..glyph });
                    return Ok(());
                }
                self.last_text = Some(self.canvas.items.len());
                self.canvas.items.push(Item::Glyphs {
                    origin: ed_render::Point::new(x as f32, y as f32),
                    size: a as f32,
                    color,
                    glyphs: vec![glyph],
                });
                return Ok(());
            }
            let path = outline.path.iter().map(|seg| seg.map(matrix));
            if let Some(Item::Path {
                cmds, color: same, ..
            }) = last
                && *same == color
                && cmds.len() < MAX_TEXT_PATH
            {
                canvas::append(cmds, path, true);
                return Ok(());
            }
            let mut cmds = Vec::new();
            canvas::append(&mut cmds, path, true);
            self.last_text = Some(self.canvas.items.len());
            self.canvas.items.push(Item::Path {
                cmds,
                color,
                stroke: None,
            });
            return Ok(());
        }
        let path: Vec<Seg> = outline.path.iter().map(|seg| seg.map(matrix)).collect();
        if matches!(mode, 0 | 2 | 4 | 6) {
            self.fill_path(&path, false)?;
        }
        if matches!(mode, 1 | 2 | 5 | 6) {
            self.stroke_path(&path)?;
        }
        if (4..=7).contains(&mode) {
            self.canvas.spend(path.len())?;
            self.text_clip.extend(path);
        }
        Ok(())
    }

    fn draw_procedure(
        &mut self,
        font: usize,
        type3: &Type3,
        code: u32,
        matrix: Matrix,
        resources: &Rc<PageResources>,
        depth: usize,
    ) -> Result<(), Stop> {
        if self.state.mode == 3 {
            return Ok(());
        }
        let form = match self.procedures.get(&(font, code)) {
            Some(form) => form.clone(),
            None => {
                let form = self.load_procedure(type3, code)?.map(Rc::new);
                self.procedures.insert((font, code), form.clone());
                form
            }
        };
        let Some(form) = form else { return Ok(()) };
        let user = std::mem::replace(&mut self.state.matrix, matrix);
        self.draw_form(&form, resources, depth)?;
        self.state.matrix = user;
        Ok(())
    }

    fn load_procedure(&mut self, type3: &Type3, code: u32) -> Result<Option<Form>, Stop> {
        let Some(Object::Stream(stream)) = type3
            .procedures
            .get(&code)
            .and_then(|procedure| self.document.resolve(procedure).ok())
        else {
            return Ok(None);
        };
        let content = match self.document.decode_data(&stream, self.decoded, 0) {
            Ok(content) => content,
            Err(Error::LimitExceeded(_)) => return Err(Stop),
            Err(_) => return Ok(None),
        };
        self.decoded -= content.len();
        let resources = type3.resources.clone();
        Ok(Some(Form {
            content,
            matrix: type3.matrix,
            bounds: None,
            resources: resources.map(|dict| Rc::new(PageResources::new(dict))),
            group: false,
            uncolored: false,
        }))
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

fn color(rgb: [f64; 3], alpha: f64) -> Color {
    let byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    Color(byte(rgb[0]) << 24 | byte(rgb[1]) << 16 | byte(rgb[2]) << 8 | byte(alpha))
}
