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
    /// Red, green and blue; black for patterns. Paler if it is transparent.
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
    /// The parts and the glyphs in them that `actual` stands for, and what
    /// each says itself.
    drawn: Vec<(usize, usize)>,
    own: Vec<String>,
}

impl Renderer {
    /// Everything on a page but its text, `scale` pixels for a point.
    pub fn drawings(&mut self, index: usize, scale: f64) -> Result<PageView, Error> {
        self.draw(index, scale, Some((&mut Vec::new(), &mut Vec::new())))
    }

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
        let alpha = ink.alpha;
        let color = match ink.paint {
            // What shows through is the paper.
            Paint::Color(rgb) => rgb.map(|v| ((v * alpha + 1.0 - alpha) * 255.0 + 0.5) as u8),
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

    /// Some files say more than they show, such as `mailto:` before an
    /// address: then what is shown counts.
    pub(super) fn show_as_drawn(&mut self, marked: &Marked) {
        let (Some(actual), Some(texts)) = (&marked.actual, self.texts.as_mut()) else {
            return;
        };
        // A word may be divided at the end of a line.
        let letters = |text: &str| -> String {
            let shown = text.chars().filter(|c| c.is_alphanumeric());
            shown.collect()
        };
        let (own, whole) = (letters(&marked.own.concat()), letters(actual.text()));
        let is_part = own.chars().count() >= 3
            && own != whole
            && (whole.starts_with(&own) || whole.ends_with(&own));
        if !is_part {
            return;
        }
        let glyphs: Vec<(usize, usize, &String)> = marked
            .drawn
            .iter()
            .zip(&marked.own)
            .map(|(place, own)| (place.0, place.1, own))
            .collect();
        for group in glyphs.chunk_by(|a, b| a.0 == b.0) {
            let (index, first, _) = group[0];
            let Some(run) = texts.get_mut(index).map(|part| &mut part.run) else {
                return;
            };
            // Only where nothing else follows in the part.
            if run.glyphs.len() != first + group.len() {
                return;
            }
            run.text.truncate(run.glyphs[first].text.start);
            for (glyph, (_, _, text)) in run.glyphs[first..].iter_mut().zip(group) {
                let from = run.text.len();
                run.text.push_str(text);
                glyph.text = from..run.text.len();
            }
        }
    }

    /// Adds a glyph to the text; `matrix` puts it on the page.
    pub(super) fn add_to_part(
        &mut self,
        font: &DrawFont,
        shown: &Shown,
        matrix: Matrix,
    ) -> Result<(), Stop> {
        let Some(texts) = self.texts.as_mut() else {
            return Ok(());
        };
        let index = texts.len();
        let Some(part) = texts.last_mut() else {
            return Ok(());
        };
        let from = part.run.text.len();
        let mut actual = self.marked.iter_mut().filter(|m| m.actual.is_some());
        match actual.next() {
            Some(marked) => {
                marked.drawn.push((index - 1, part.run.glyphs.len()));
                marked.own.push(font.codes.text(shown.code).into_owned());
                if let Some(actual) = &mut marked.actual {
                    // The name of an icon is a command of LaTeX, no text.
                    let text = actual.take();
                    let is_command = text.starts_with("\\fa");
                    part.run.text.push_str(if is_command { "" } else { text });
                }
            }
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
