//! Text of a page with positions: runs the page's content streams as far as
//! they place text.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use crate::Error;
use crate::document::{Document, Page, text_string};
use crate::font::Font;
use crate::object::{Dict, Object};
use crate::parse::{Parser, Token, is_space};

/// How deep form XObjects may lie in one another.
const MAX_FORM_DEPTH: usize = 12;
const MAX_SAVED_STATES: usize = 4096;
const MAX_OPERANDS: usize = 1024;

/// The text of a page, in the order in which the file draws it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageText {
    pub runs: Vec<TextRun>,
    /// Reading stopped at one of the [`crate::Limits`]; text is missing.
    pub truncated: bool,
}

/// The glyphs of one text-showing operator.
#[derive(Clone, Debug, PartialEq)]
pub struct TextRun {
    pub text: String,
    pub glyphs: Vec<TextGlyph>,
    /// The `/BaseFont` name, or an empty string.
    pub font: Arc<str>,
    /// Font size on the page, with all scaling applied.
    pub size: f64,
    /// Drawn with neither fill nor stroke, as under a scanned page.
    pub invisible: bool,
}

/// One glyph. Positions are in the page's own coordinates, on the baseline:
/// Y grows upwards and the page's rotation is not applied.
#[derive(Clone, Debug, PartialEq)]
pub struct TextGlyph {
    /// The part of the run's text that the glyph stands for. When several
    /// glyphs share a text, the first one has it all and the others none.
    /// U+FFFD where the file does not say what a glyph means.
    pub text: Range<usize>,
    pub start: [f64; 2],
    /// Where the glyph's advance ends, without extra spacing.
    pub end: [f64; 2],
}

impl PageText {
    /// The text in drawing order. Gaps become spaces and jumps line breaks.
    pub fn text(&self) -> String {
        let mut out = String::new();
        let mut previous: Option<(&TextGlyph, f64)> = None;
        for run in &self.runs {
            for glyph in &run.glyphs {
                if let Some((last, size)) = previous {
                    match gap(last, glyph, size.max(run.size)) {
                        Gap::None => {}
                        Gap::Space if out.ends_with(char::is_whitespace) => {}
                        Gap::Space if run.text[glyph.text.clone()].starts_with(' ') => {}
                        Gap::Space => out.push(' '),
                        Gap::Line => {
                            out.truncate(out.trim_end_matches(' ').len());
                            out.push('\n');
                        }
                    }
                }
                out.push_str(&run.text[glyph.text.clone()]);
                previous = Some((glyph, run.size));
            }
        }
        out
    }
}

enum Gap {
    None,
    Space,
    Line,
}

fn gap(last: &TextGlyph, next: &TextGlyph, size: f64) -> Gap {
    let (dx, dy) = (last.end[0] - last.start[0], last.end[1] - last.start[1]);
    let length = dx.hypot(dy);
    // A mark without width says nothing about the direction of the line.
    let (dx, dy) = if length > 0.0 {
        (dx / length, dy / length)
    } else {
        (1.0, 0.0)
    };
    let (x, y) = (next.start[0] - last.end[0], next.start[1] - last.end[1]);
    let (along, across) = (x * dx + y * dy, y * dx - x * dy);
    if across.abs() > size * 0.5 || along < -size * 2.0 {
        Gap::Line
    } else if along > size * 0.2 {
        Gap::Space
    } else {
        Gap::None
    }
}

impl Document {
    /// Reads the text of a page.
    pub fn page_text(&self, page: &Page) -> Result<PageText, Error> {
        let content = self.page_content(page)?;
        let mut reader = Reader {
            document: self,
            out: PageText::default(),
            glyphs: 0,
            operators: 0,
            decoded: self.limits().decoded_bytes.saturating_sub(content.len()),
            fonts: HashMap::new(),
            forms: HashMap::new(),
            state: State::default(),
            saved: Vec::new(),
            text_matrix: IDENTITY,
            line_matrix: IDENTITY,
            marked_depth: 0,
            actual_text: None,
        };
        let resources = Rc::new(Resources::new(page.resources.clone()));
        reader.out.truncated = reader.run(&content, &resources, 0).is_err();
        Ok(reader.out)
    }
}

type Matrix = [f64; 6];
const IDENTITY: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// The matrix that applies `a` first and then `b`.
fn multiply(a: Matrix, b: Matrix) -> Matrix {
    [
        a[0] * b[0] + a[1] * b[2],
        a[0] * b[1] + a[1] * b[3],
        a[2] * b[0] + a[3] * b[2],
        a[2] * b[1] + a[3] * b[3],
        a[4] * b[0] + a[5] * b[2] + b[4],
        a[4] * b[1] + a[5] * b[3] + b[5],
    ]
}

fn apply(m: Matrix, x: f64, y: f64) -> [f64; 2] {
    [x * m[0] + y * m[2] + m[4], x * m[1] + y * m[3] + m[5]]
}

#[derive(Clone)]
struct State {
    matrix: Matrix,
    font: Option<Rc<Font>>,
    size: f64,
    char_space: f64,
    word_space: f64,
    scale: f64,
    leading: f64,
    rise: f64,
    mode: i64,
}

impl Default for State {
    fn default() -> Self {
        Self {
            matrix: IDENTITY,
            font: None,
            size: 0.0,
            char_space: 0.0,
            word_space: 0.0,
            scale: 1.0,
            leading: 0.0,
            rise: 0.0,
            mode: 0,
        }
    }
}

type Cache<T> = RefCell<HashMap<Vec<u8>, Option<T>>>;

/// A resource dictionary with what was already looked up in it, so that
/// repeating an operator costs next to nothing.
struct Resources {
    dict: Dict,
    categories: RefCell<HashMap<&'static str, Rc<Dict>>>,
    fonts: Cache<Rc<Font>>,
    forms: Cache<Rc<Form>>,
    /// Font and size set by graphics state dictionaries.
    states: Cache<(Rc<Font>, f64)>,
    actual_texts: Cache<Rc<str>>,
}

impl Resources {
    fn new(dict: Dict) -> Self {
        Self {
            dict,
            categories: RefCell::default(),
            fonts: RefCell::default(),
            forms: RefCell::default(),
            states: RefCell::default(),
            actual_texts: RefCell::default(),
        }
    }

    /// The resource `name` of one category, not resolved.
    fn find(&self, document: &Document, category: &'static str, name: &[u8]) -> Option<Object> {
        let mut categories = self.categories.borrow_mut();
        let dict = categories.entry(category).or_insert_with(|| {
            Rc::new(match document.lookup(&self.dict, category) {
                Ok(Object::Dict(dict)) => dict,
                _ => Dict::default(),
            })
        });
        dict.get_bytes(name).cloned()
    }
}

/// The cached value for `name`, which `load` finds the first time.
fn cached<T: Clone, E>(
    cache: &Cache<T>,
    name: &[u8],
    load: impl FnOnce() -> Result<Option<T>, E>,
) -> Result<Option<T>, E> {
    if let Some(known) = cache.borrow().get(name) {
        return Ok(known.clone());
    }
    let value = load()?;
    cache.borrow_mut().insert(name.to_vec(), value.clone());
    Ok(value)
}

struct Form {
    content: Vec<u8>,
    matrix: Matrix,
    /// `None`: uses those of the page.
    resources: Option<Rc<Resources>>,
}

/// A limit was reached.
struct Stop;

struct Reader<'a> {
    document: &'a Document,
    out: PageText,
    glyphs: usize,
    operators: usize,
    /// Bytes that may still be decoded.
    decoded: usize,
    fonts: HashMap<u32, Rc<Font>>,
    forms: HashMap<u32, Option<Rc<Form>>>,
    state: State,
    saved: Vec<State>,
    text_matrix: Matrix,
    line_matrix: Matrix,
    marked_depth: usize,
    actual_text: Option<ActualText>,
}

/// Text that replaces what the glyphs of marked content stand for.
struct ActualText {
    /// Depth of the marked content that has it.
    depth: usize,
    text: Rc<str>,
    used: bool,
}

impl Reader<'_> {
    fn run(&mut self, content: &[u8], resources: &Rc<Resources>, depth: usize) -> Result<(), Stop> {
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
                        b"BI" => skip_inline_image(&mut parser, content),
                        b"Do" => self.draw_form(&operands, resources, depth)?,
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
        resources: &Resources,
    ) -> Result<(), Stop> {
        let number = |index: usize| operands.get(index).and_then(Object::as_number);
        let first = number(0).unwrap_or(0.0);
        let matrix = || -> Option<Matrix> {
            let mut matrix = IDENTITY;
            for (index, value) in matrix.iter_mut().enumerate() {
                *value = number(index)?;
            }
            Some(matrix)
        };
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
                if let Some(matrix) = matrix() {
                    self.state.matrix = multiply(matrix, self.state.matrix);
                }
            }
            b"BT" => self.set_line(IDENTITY),
            b"Tm" => {
                if let Some(matrix) = matrix() {
                    self.set_line(matrix);
                }
            }
            b"Tc" => self.state.char_space = first,
            b"Tw" => self.state.word_space = first,
            b"Tz" => self.state.scale = first / 100.0,
            b"TL" => self.state.leading = first,
            b"Ts" => self.state.rise = first,
            b"Tr" => self.state.mode = first as i64,
            b"Tf" => {
                if let Some(Object::Name(name)) = operands.first() {
                    self.state.font = self.font_by_name(name, resources)?;
                    self.state.size = number(1).unwrap_or(0.0);
                }
            }
            b"gs" => {
                if let Some(Object::Name(name)) = operands.first() {
                    self.graphics_state(name, resources)?;
                }
            }
            b"Td" => self.move_line(first, number(1).unwrap_or(0.0)),
            b"TD" => {
                let y = number(1).unwrap_or(0.0);
                self.state.leading = -y;
                self.move_line(first, y);
            }
            b"T*" => self.move_line(0.0, -self.state.leading),
            b"Tj" | b"TJ" => self.show(operands.first())?,
            b"'" => {
                self.move_line(0.0, -self.state.leading);
                self.show(operands.first())?;
            }
            b"\"" => {
                self.state.word_space = first;
                self.state.char_space = number(1).unwrap_or(0.0);
                self.move_line(0.0, -self.state.leading);
                self.show(operands.get(2))?;
            }
            b"BMC" => self.marked_depth += 1,
            b"BDC" => {
                self.marked_depth += 1;
                if self.actual_text.is_none() {
                    self.actual_text = self.find_actual_text(operands.get(1), resources);
                }
            }
            b"EMC" => {
                let depth = self.marked_depth;
                self.actual_text.take_if(|actual| actual.depth == depth);
                self.marked_depth = depth.saturating_sub(1);
            }
            _ => {}
        }
        Ok(())
    }

    fn set_line(&mut self, matrix: Matrix) {
        self.line_matrix = matrix;
        self.text_matrix = matrix;
    }

    fn move_line(&mut self, x: f64, y: f64) {
        let shift = [1.0, 0.0, 0.0, 1.0, x, y];
        self.set_line(multiply(shift, self.line_matrix));
    }

    fn find_actual_text(
        &self,
        properties: Option<&Object>,
        resources: &Resources,
    ) -> Option<ActualText> {
        let text_of = |dict: &Dict| -> Option<Rc<str>> {
            let text = self.document.lookup(dict, "ActualText").ok()?;
            Some(text_string(text.as_string()?).into())
        };
        let text = match properties? {
            Object::Name(name) => cached(&resources.actual_texts, name, || {
                let properties = resources.find(self.document, "Properties", name);
                let properties = properties.and_then(|p| self.document.resolve(&p).ok());
                Ok::<_, Stop>(properties.and_then(|p| text_of(p.as_dict()?)))
            })
            .ok()
            .flatten(),
            other => text_of(other.as_dict()?),
        };
        Some(ActualText {
            depth: self.marked_depth,
            text: text?,
            used: false,
        })
    }

    fn graphics_state(&mut self, name: &[u8], resources: &Resources) -> Result<(), Stop> {
        let font = cached(&resources.states, name, || {
            let state = resources.find(self.document, "ExtGState", name);
            let state = state.and_then(|state| self.document.resolve(&state).ok());
            let font = state
                .as_ref()
                .and_then(Object::as_dict)
                .and_then(|state| self.document.lookup(state, "Font").ok());
            let Some([font, size, ..]) = font.as_ref().and_then(Object::as_array) else {
                return Ok(None);
            };
            let size = size.as_number().unwrap_or(0.0);
            Ok(self.font(font).map(|font| (font, size)))
        })?;
        if let Some((font, size)) = font {
            self.state.font = Some(font);
            self.state.size = size;
        }
        Ok(())
    }

    fn font_by_name(
        &mut self,
        name: &[u8],
        resources: &Resources,
    ) -> Result<Option<Rc<Font>>, Stop> {
        cached(&resources.fonts, name, || {
            let font = resources.find(self.document, "Font", name);
            Ok(font.and_then(|font| self.font(&font)))
        })
    }

    fn font(&mut self, object: &Object) -> Option<Rc<Font>> {
        let number = object.as_reference().map(|reference| reference.number);
        if let Some(font) = number.and_then(|number| self.fonts.get(&number)) {
            return Some(font.clone());
        }
        let Ok(Object::Dict(dict)) = self.document.resolve(object) else {
            return None;
        };
        let font = Rc::new(Font::load(self.document, &dict, &mut self.decoded));
        if let Some(number) = number {
            self.fonts.insert(number, font.clone());
        }
        Some(font)
    }

    fn draw_form(
        &mut self,
        operands: &[Object],
        resources: &Rc<Resources>,
        depth: usize,
    ) -> Result<(), Stop> {
        let Some(Object::Name(name)) = operands.first() else {
            return Ok(());
        };
        if depth >= MAX_FORM_DEPTH {
            return Ok(());
        }
        let form = cached(&resources.forms, name, || {
            match resources.find(self.document, "XObject", name) {
                Some(form) => self.form(&form),
                None => Ok(None),
            }
        })?;
        let Some(form) = form else { return Ok(()) };

        // A form keeps its changes to itself, also when its q and Q do not
        // match.
        let state = self.state.clone();
        let saved = std::mem::take(&mut self.saved);
        let matrices = (self.text_matrix, self.line_matrix);
        let marked_depth = self.marked_depth;
        self.state.matrix = multiply(form.matrix, state.matrix);
        let own = form.resources.as_ref().unwrap_or(resources);
        self.run(&form.content, own, depth + 1)?;
        self.state = state;
        self.saved = saved;
        (self.text_matrix, self.line_matrix) = matrices;
        self.marked_depth = marked_depth;
        self.actual_text
            .take_if(|actual| actual.depth > marked_depth);
        Ok(())
    }

    fn form(&mut self, object: &Object) -> Result<Option<Rc<Form>>, Stop> {
        let number = object.as_reference().map(|reference| reference.number);
        if let Some(form) = number.and_then(|number| self.forms.get(&number)) {
            return Ok(form.clone());
        }
        let form = match self.document.resolve(object) {
            Ok(Object::Stream(stream))
                if self
                    .document
                    .lookup(&stream.dict, "Subtype")
                    .is_ok_and(|subtype| subtype.is_name("Form")) =>
            {
                match self.document.decode_data(&stream, self.decoded, 0) {
                    Ok(content) => {
                        self.decoded -= content.len();
                        let get = |key| self.document.lookup(&stream.dict, key);
                        let matrix = get("Matrix")
                            .ok()
                            .and_then(|matrix| self.document.numbers_of(&matrix, 6))
                            .and_then(|matrix| Matrix::try_from(matrix).ok());
                        let resources = match get("Resources") {
                            Ok(Object::Dict(dict)) => Some(Rc::new(Resources::new(dict))),
                            _ => None,
                        };
                        Some(Rc::new(Form {
                            content,
                            matrix: matrix.unwrap_or(IDENTITY),
                            resources,
                        }))
                    }
                    Err(Error::LimitExceeded(_)) => return Err(Stop),
                    Err(_) => None,
                }
            }
            _ => None,
        };
        if let Some(number) = number {
            self.forms.insert(number, form.clone());
        }
        Ok(form)
    }

    /// Shows a string, or an array of strings and shifts.
    fn show(&mut self, operand: Option<&Object>) -> Result<(), Stop> {
        let (Some(operand), Some(font)) = (operand, self.state.font.clone()) else {
            return Ok(());
        };
        let items = match operand {
            Object::Array(items) => items.as_slice(),
            other => std::slice::from_ref(other),
        };
        let state = self.state.clone();
        let across = [
            state.size * state.scale,
            0.0,
            0.0,
            state.size,
            0.0,
            state.rise,
        ];
        let on_page = multiply(multiply(across, self.text_matrix), state.matrix);
        let mut run = TextRun {
            text: String::new(),
            glyphs: Vec::new(),
            font: font.name.clone(),
            size: on_page[2].hypot(on_page[3]),
            invisible: state.mode == 3 || state.mode == 7,
        };
        for item in items {
            let mut bytes = match item {
                Object::String(bytes) => bytes.as_slice(),
                other => {
                    let shift = other.as_number().unwrap_or(0.0) / -1000.0 * state.size;
                    self.advance(&font, shift, state.scale);
                    continue;
                }
            };
            while !bytes.is_empty() {
                let shown = font.next(&mut bytes);
                self.glyphs += 1;
                if self.glyphs > self.document.limits().glyphs {
                    self.finish(run);
                    return Err(Stop);
                }
                let matrix = multiply(multiply(across, self.text_matrix), state.matrix);
                let start = apply(matrix, 0.0, 0.0);
                let end = if font.vertical {
                    apply(matrix, 0.0, shown.advance)
                } else {
                    apply(matrix, shown.advance, 0.0)
                };
                let from = run.text.len();
                match &mut self.actual_text {
                    Some(actual) if actual.used => {}
                    Some(actual) => {
                        run.text.push_str(&actual.text);
                        actual.used = true;
                    }
                    None => run.text.push_str(&shown.text),
                }
                // One glyph may stand for a text of any length.
                let Some(left) = self.decoded.checked_sub(run.text.len() - from) else {
                    run.text.truncate(from);
                    self.finish(run);
                    return Err(Stop);
                };
                self.decoded = left;
                // Absurd matrices give no position, but the text still counts.
                let place = |point: [f64; 2]| point.map(|v| if v.is_finite() { v } else { 0.0 });
                run.glyphs.push(TextGlyph {
                    text: from..run.text.len(),
                    start: place(start),
                    end: place(end),
                });
                let mut shift = shown.advance * state.size + state.char_space;
                if shown.is_space {
                    shift += state.word_space;
                }
                self.advance(&font, shift, state.scale);
            }
        }
        self.finish(run);
        Ok(())
    }

    fn advance(&mut self, font: &Font, shift: f64, scale: f64) {
        let shift = if font.vertical {
            [1.0, 0.0, 0.0, 1.0, 0.0, shift]
        } else {
            [1.0, 0.0, 0.0, 1.0, shift * scale, 0.0]
        };
        self.text_matrix = multiply(shift, self.text_matrix);
    }

    fn finish(&mut self, run: TextRun) {
        if !run.glyphs.is_empty() {
            self.out.runs.push(run);
        }
    }
}

/// Moves past `ID data EI`. The data has no stated length, so the end is an
/// `EI` that text follows.
fn skip_inline_image(parser: &mut Parser, content: &[u8]) {
    loop {
        match parser.token() {
            Token::Keyword(b"ID") => break,
            Token::Keyword(b"EI") | Token::End => return,
            _ => {}
        }
    }
    let mut pos = parser.pos + 1;
    while let Some(rest) = content.get(pos..).filter(|rest| rest.len() >= 2) {
        let after = &rest[2..];
        if rest.starts_with(b"EI")
            && is_space(content[pos - 1])
            && after.first().is_none_or(|&b| is_space(b))
            && after
                .iter()
                .take(12)
                .all(|&b| b.is_ascii_graphic() || (is_space(b) && b != 0))
        {
            parser.pos = pos + 2;
            return;
        }
        pos += 1;
    }
    parser.pos = content.len();
}
