//! What is on a page, for taking it apart: text with its looks, and the
//! lines, areas and pictures around it.

use super::*;
use crate::spelling::{is_devanagari, reorder};
use crate::text::{ActualText, TextGlyph, TextRun, find_actual_text};

/// What a page shows. All positions are in points from the top left corner
/// of the page as it is seen: Y grows downwards.
#[derive(Clone, Debug, Default)]
pub struct PageParts {
    /// In the order in which the page draws it.
    pub text: Vec<TextPart>,
    /// Everything else, with the size of the page.
    pub view: PageView,
    /// What came onto the page as a whole, such as a figure of another
    /// program.
    pub figures: Vec<Figure>,
}

/// A form that the page draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Figure {
    /// Left, top, right and bottom.
    pub area: [f64; 4],
    /// How many lines, areas and pictures it has.
    pub drawn: usize,
}

/// Text that one operator of the page shows.
#[derive(Clone, Debug, PartialEq)]
pub struct TextPart {
    pub run: TextRun,
    /// What the font is called and how it looks.
    pub font: Arc<FontRequest>,
    /// Drawn bolder or leaning more than the font is.
    pub made_bold: bool,
    pub made_italic: bool,
    /// Red, green and blue; black for patterns.
    pub color: [u8; 3],
    /// The number of the marked content that it is in, which the structure
    /// of the document refers to.
    pub mark: Option<i64>,
    /// Marked as no part of the text, such as a header.
    pub is_artifact: bool,
}

/// Marked content that is open.
#[derive(Default)]
pub(super) struct Marked {
    /// Its layer is off.
    pub hidden: bool,
    number: Option<i64>,
    is_artifact: bool,
    actual: Option<ActualText>,
}

impl Renderer {
    /// Takes the page at `index`, counted from 0, apart.
    pub fn parts(&mut self, index: usize) -> Result<PageParts, Error> {
        let (mut text, mut figures) = (Vec::new(), Vec::new());
        let view = self.draw(index, 1.0, Some((&mut text, &mut figures)))?;
        reorder(&mut text);
        Ok(PageParts {
            text,
            view,
            figures,
        })
    }
}

impl Drawer<'_> {
    pub(super) fn marked(
        &self,
        word: &[u8],
        operands: &[Object],
        resources: &PageResources,
    ) -> Marked {
        let mut marked = Marked::default();
        if word == b"BDC" {
            marked.hidden = self.is_hidden(operands, resources);
        }
        if self.texts.is_none() {
            return marked;
        }
        marked.is_artifact = operands.first().is_some_and(|tag| tag.is_name("Artifact"));
        if let (b"BDC", Some(properties)) = (word, operands.get(1)) {
            let named = |name: &[u8]| {
                let dict = resources.lookup.find(self.document, "Properties", name)?;
                self.document.resolve(&dict).ok()
            };
            let dict = match properties {
                Object::Name(name) => named(name),
                other => Some(other.clone()),
            };
            if let Some(dict) = dict.as_ref().and_then(Object::as_dict) {
                marked.number = dict.get("MCID").and_then(Object::as_int);
                marked.actual = find_actual_text(self.document, dict);
            }
        }
        marked
    }

    /// Starts to gather the text of an operator.
    pub(super) fn start_part(&mut self) {
        let Some(index) = self.state.font.filter(|_| self.texts.is_some()) else {
            return;
        };
        let font = &self.renderer.fonts[index];
        let across = [self.state.size, 0.0, 0.0, self.state.size, 0.0, 0.0];
        let [a, b, c, d, ..] = multiply(multiply(across, self.text_matrix), self.state.matrix);
        let size = c.hypot(d);
        // How far the letters lean from being at right angles to the line.
        let lean = (a * c + b * d) / (a.hypot(b) * size).max(1e-9);
        let ink = match self.state.mode {
            1 | 5 => &self.state.stroke,
            _ => &self.state.fill,
        };
        let color = match ink.paint {
            Paint::Color(rgb) => rgb.map(|v| (v * 255.0 + 0.5) as u8),
            _ => [0; 3],
        };
        let part = TextPart {
            run: TextRun {
                text: String::new(),
                glyphs: Vec::new(),
                font: font.codes.name.clone(),
                size: if size.is_finite() { size } else { 0.0 },
                invisible: matches!(self.state.mode, 3 | 7),
            },
            font: font.look.clone(),
            made_bold: matches!(self.state.mode, 2 | 6),
            made_italic: lean.abs() > 0.1 && !font.codes.vertical,
            color,
            mark: self.marked.iter().rev().find_map(|marked| marked.number),
            is_artifact: self.marked.iter().any(|marked| marked.is_artifact),
        };
        if let Some(texts) = &mut self.texts {
            texts.push(part);
        }
    }

    pub(super) fn end_part(&mut self) {
        if let Some(texts) = &mut self.texts {
            texts.pop_if(|part| part.run.glyphs.is_empty());
        }
    }

    /// Adds a glyph to the text; `matrix` puts it on the page.
    pub(super) fn add_to_part(
        &mut self,
        font: &DrawFont,
        shown: &Shown,
        matrix: Matrix,
    ) -> Result<(), Stop> {
        let Some(part) = self.texts.as_mut().and_then(|texts| texts.last_mut()) else {
            return Ok(());
        };
        let from = part.run.text.len();
        let mut actual = self.marked.iter_mut().filter_map(|m| m.actual.as_mut());
        match actual.next() {
            Some(actual) => part.run.text.push_str(actual.take()),
            None => {
                let text = font.codes.text(shown.code);
                let source = self.renderer.source.as_ref();
                let is_ours = |c| is_devanagari(c) || c == '\u{FFFD}';
                let is_asked = font.is_spelled() || text.contains(is_ours);
                let spelled = is_asked.then(|| font.spelled(shown, source));
                part.run.text.push_str(spelled.flatten().unwrap_or(&text));
            }
        }
        let added = part.run.text.len() - from;
        self.decoded = self.decoded.checked_sub(added).ok_or(Stop)?;
        let end = if font.codes.vertical {
            apply(matrix, 0.0, shown.advance)
        } else {
            apply(matrix, shown.advance, 0.0)
        };
        part.run.glyphs.push(TextGlyph {
            text: from..part.run.text.len(),
            start: apply(matrix, 0.0, 0.0),
            end,
        });
        Ok(())
    }
}
