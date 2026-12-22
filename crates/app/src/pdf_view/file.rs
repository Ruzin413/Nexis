//! An open PDF file: the document, the size of its pages, its outline and
//! what its links lead to. Everything here can run away from the window's
//! thread.

use std::sync::Arc;

use ed_pdf_read::{Document, Error, Object, Page};
use ed_render::{Point, Rect};

use super::nav::{self, Entry, Places};

/// How a page's own coordinates lie on the page as it is shown, in points
/// from its top left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub width: f32,
    pub height: f32,
    matrix: [f64; 6],
}

impl Placement {
    pub fn of(document: &Document, page: &Page) -> Self {
        let unit = document.lookup(&page.dict, "UserUnit").ok();
        let unit = unit.as_ref().and_then(Object::as_number);
        let s = unit
            .filter(|unit| (0.01..=1000.0).contains(unit))
            .unwrap_or(1.0);
        let b = page.crop_box;
        let (width, height) = (b.width() * s, b.height() * s);
        let (matrix, width, height) = match page.rotation {
            90 => ([0.0, s, s, 0.0, -b.y0 * s, -b.x0 * s], height, width),
            180 => ([-s, 0.0, 0.0, s, b.x1 * s, -b.y0 * s], width, height),
            270 => ([0.0, -s, -s, 0.0, b.y1 * s, b.x1 * s], height, width),
            _ => ([s, 0.0, 0.0, -s, -b.x0 * s, b.y1 * s], width, height),
        };
        Self {
            // Not zero, and not so large that positions lose their pixels.
            width: (width as f32).clamp(1.0, 1e5),
            height: (height as f32).clamp(1.0, 1e5),
            matrix,
        }
    }

    pub fn point(&self, [x, y]: [f64; 2]) -> Point {
        let [a, b, c, d, e, f] = self.matrix;
        Point::new((a * x + c * y + e) as f32, (b * x + d * y + f) as f32)
    }

    /// The box around a rectangle given by two of its corners.
    pub fn rect(&self, [a, b, c, d]: [f64; 4]) -> Rect {
        let (p, q) = (self.point([a, b]), self.point([c, d]));
        let (x, y) = (p.x.min(q.x), p.y.min(q.y));
        Rect::new(x, y, (p.x - q.x).abs(), (p.y - q.y).abs())
    }
}

/// US Letter, for pages that cannot be read.
const LETTER: Placement = Placement {
    width: 612.0,
    height: 792.0,
    matrix: [1.0, 0.0, 0.0, -1.0, 0.0, 792.0],
};

pub struct PdfFile {
    pub document: Arc<Document>,
    pub pages: Vec<Placement>,
    pub outline: Vec<Entry>,
    pub places: Places,
}

impl PdfFile {
    /// Reads a file. The error is a sentence for the user.
    pub fn open(bytes: Vec<u8>) -> Result<PdfFile, String> {
        let document = Document::open(bytes).map_err(|e| explain(&e))?;
        Self::new(document)
    }

    pub fn new(document: Document) -> Result<PdfFile, String> {
        let pages: Vec<Placement> = (0..document.page_count())
            .map(|i| {
                document
                    .page(i)
                    .map_or(LETTER, |page| Placement::of(&document, &page))
            })
            .collect();
        if pages.is_empty() {
            return Err("The file is damaged: it has no pages.".into());
        }
        let places = Places::new(&document);
        let outline = nav::outline(&document, &places, &pages);
        Ok(PdfFile {
            document: Arc::new(document),
            pages,
            outline,
            places,
        })
    }
}

/// Why a file cannot be opened, in words for the user.
fn explain(error: &Error) -> String {
    match error {
        Error::Encrypted => "The file is protected with a password. Nexis cannot open \
             protected PDF files yet. If you know the password, save a copy without \
             protection in the program that made it."
            .into(),
        Error::NotPdf => "The file is damaged, or it is not a PDF file.".into(),
        Error::LimitExceeded(_) => format!("Nexis cannot show it: {error}."),
        _ => format!(
            "The file is damaged and could not be repaired. If it came by e-mail or from the \
             web, try to get it again. ({error})"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_cannot_be_opened_says_why() {
        let why = |bytes: &[u8]| PdfFile::open(bytes.to_vec()).err().unwrap();
        assert!(why(b"PK\x03\x04 not this").contains("not a PDF file"));
        assert!(why(b"%PDF-1.7\nnothing here").contains("damaged"));
        let mut locked = b"%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n\
            2 0 obj<</Type/Pages/Kids[]/Count 0>>endobj\n\
            3 0 obj<</Filter/Standard/V 1/R 2/P -4/O(o)/U(u)>>endobj\n\
            trailer<</Root 1 0 R/Encrypt 3 0 R>>\n"
            .to_vec();
        assert!(why(&locked).contains("password"));
        locked.truncate(9);
        assert!(!why(&locked).is_empty());
    }
}
