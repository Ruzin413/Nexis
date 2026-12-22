//! Text behind every page, such as DRAFT.

use std::sync::Arc;

use super::{Container, Doc, Inline, PageSetup, Pos};

/// A watermark of text. As in Word it is an object in the text of a header,
/// drawn behind the pages that show the header, in the middle between the
/// margins. It takes no room in the header.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Watermark {
    pub text: String,
    pub font: String,
    /// In half points; `None` makes it as large as the page allows.
    pub size: Option<u32>,
    /// 0xRRGGBB.
    pub color: u32,
    /// From the lower left to the upper right.
    pub diagonal: bool,
    /// Half transparent.
    pub faded: bool,
    /// The markup it was read from.
    pub origin: Option<Arc<str>>,
}

impl Watermark {
    /// Word's usual one: light grey, slanted and as large as the page
    /// allows.
    pub fn new(text: &str) -> Self {
        Watermark {
            text: text.to_string(),
            font: "Calibri".to_string(),
            size: None,
            color: 0xC0_C0C0,
            diagonal: true,
            faded: true,
            origin: None,
        }
    }

    /// Width and height in points that the text is stretched to, before it
    /// is turned by 45 degrees if it is slanted.
    pub fn extent(&self, page: &PageSetup) -> (f64, f64) {
        // Word takes a letter for a third as wide as the text is high.
        let letters = self.text.chars().filter(|c| !joins(*c)).count().max(1);
        let ratio = letters as f64 / 3.0;
        if let Some(size) = self.size {
            let height = f64::from(size) / 2.0;
            return (height * ratio, height);
        }
        let room = |full: i32, a: i32, b: i32| f64::from((full - a - b).max(720)) / 20.0;
        let width = room(page.width, page.left + page.gutter, page.right);
        let height = room(page.height, page.top.abs(), page.bottom.abs());
        if self.diagonal {
            // Turned, it is (w + h) / √2 wide and as high.
            let sum = width.min(height) * std::f64::consts::SQRT_2;
            let h = sum / (ratio + 1.0);
            (h * ratio, h)
        } else {
            let h = (width / ratio).min(height);
            (h * ratio, h)
        }
    }
}

/// Characters that stand with the one before them: Devanagari signs and
/// joiners.
fn joins(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36F}' | '\u{900}'..='\u{903}' | '\u{93A}'..='\u{93C}'
        | '\u{93E}'..='\u{94F}' | '\u{951}'..='\u{957}' | '\u{962}' | '\u{963}'
        | '\u{200C}' | '\u{200D}')
}

impl Doc {
    /// The watermarks in the headers with their places.
    pub fn watermarks(&self) -> Vec<(Pos, &Watermark)> {
        let mut out = Vec::new();
        for place in self.headers() {
            for b in self.blocks_within(Container::Header(place)) {
                let objects = self
                    .paragraph(b)
                    .into_iter()
                    .flat_map(|p| p.text.objects_at());
                for (at, o) in objects {
                    if let Inline::Watermark(w) = o {
                        out.push((Pos::new(b, at), w));
                    }
                }
            }
        }
        out
    }

    /// The watermark of the document, if it has one of text.
    pub fn watermark(&self) -> Option<&Watermark> {
        self.watermarks().first().map(|(_, w)| *w)
    }
}
