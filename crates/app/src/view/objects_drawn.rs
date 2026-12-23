//! Small pictures that Nexis draws for a file: icons of files in a document,
//! and lines for signatures.

use ed_editor::rich::Drawn;
use ed_model::doc::SignatureLine;
use ed_render::{PathCmd, Point, Rect, rect_path};
use ed_text::Shaper;

use crate::raster::rasterize;

/// Dots of the picture for a pixel at 100 %: sharp on paper too.
const SCALE: f32 = 3.0;
const INK: u32 = 0x20_2124;
const GREY: u32 = 0x5F_6368;

struct Canvas<'a> {
    shaper: &'a dyn Shaper,
    size: (usize, usize),
    /// Red, green and blue.
    dots: Vec<u8>,
}

impl<'a> Canvas<'a> {
    fn new(width: f32, height: f32, shaper: &'a dyn Shaper) -> Self {
        let size = [width, height].map(|v| (v * SCALE).round() as usize);
        Canvas {
            shaper,
            size: (size[0], size[1]),
            dots: vec![255; size[0] * size[1] * 3],
        }
    }

    fn fill(&mut self, path: &[PathCmd], color: u32) {
        let large = path
            .iter()
            .map(|c| c.map(|p| Point::new(p.x * SCALE, p.y * SCALE)));
        let Some(mask) = rasterize(&large.collect::<Vec<_>>(), 0.0, 0.0) else {
            return;
        };
        let rows = mask.alpha.chunks_exact(mask.width as usize);
        for (y, row) in (mask.top..).zip(rows) {
            for (x, alpha) in (mask.left..).zip(row) {
                let (Ok(x), Ok(y)) = (usize::try_from(x), usize::try_from(y)) else {
                    continue;
                };
                if x >= self.size.0 || y >= self.size.1 {
                    continue;
                }
                let at = (y * self.size.0 + x) * 3;
                let a = u32::from(*alpha);
                for (dot, shift) in self.dots[at..at + 3].iter_mut().zip([16, 8, 0]) {
                    let new = color >> shift & 0xFF;
                    *dot = ((u32::from(*dot) * (255 - a) + new * a + 127) / 255) as u8;
                }
            }
        }
    }

    fn rect(&mut self, [x, y, w, h]: [f32; 4], color: u32) {
        self.fill(&rect_path(Rect::new(x, y, w, h)), color);
    }

    fn width(&self, text: &str, size: f32) -> f32 {
        self.shaper.shape(text, size).width
    }

    /// Text on the line `y`; smaller when it is wider than `room`.
    fn text(&mut self, text: &str, (x, y): (f32, f32), size: f32, room: f32, color: u32) {
        let wide = self.width(text, size);
        let size = if wide > room {
            size * room / wide
        } else {
            size
        };
        let shaped = self.shaper.shape(text, size);
        for g in &shaped.glyphs {
            let letter = self.shaper.outline(g.font, g.id, size);
            let moved = letter
                .iter()
                .map(|c| c.map(|p| Point::new(p.x + x + g.x, p.y + y + g.y)));
            self.fill(&moved.collect::<Vec<_>>(), color);
        }
    }

    fn done(self) -> Drawn {
        let (w, h) = self.size;
        Drawn {
            png: png(w, h, &self.dots),
            size: (w as f32 / SCALE, h as f32 / SCALE),
        }
    }
}

/// `text` cut so that it is no wider than `room`, with its ending kept.
fn shortened(c: &Canvas, text: &str, size: f32, room: f32) -> String {
    if c.width(text, size) <= room {
        return text.into();
    }
    let ends = c.shaper.graphemes(text);
    let tail = ends[ends.len().saturating_sub(7)];
    let head = ends.iter().rev().filter(|i| **i < tail);
    let short = |i: &usize| format!("{}…{}", &text[..*i], &text[tail..]);
    let fits = head.map(short).find(|s| c.width(s, size) <= room);
    fits.unwrap_or_else(|| text[tail..].into())
}

/// A sheet of paper in the color of its program, with the name below.
pub(super) fn file_icon(name: &str, shaper: &dyn Shaper) -> Drawn {
    const NAME: f32 = 12.0;
    let ending = name.rsplit_once('.').map_or("", |n| n.1);
    let ending: String = ending.to_uppercase().chars().take(5).collect();
    let color = match ending.as_str() {
        "DOC" | "DOCX" | "DOCM" | "RTF" | "ODT" => 0x2B_579A,
        "XLS" | "XLSX" | "XLSM" | "XLSB" | "CSV" | "ODS" => 0x21_7346,
        "PPT" | "PPTX" | "PPTM" | "PPSX" | "ODP" => 0xC4_3E1C,
        "PDF" => 0xB3_1B1B,
        _ => GREY,
    };
    let mut c = Canvas::new(120.0, 72.0, shaper);
    let name = shortened(&c, name, NAME, 116.0);
    let wide = c.width(&name, NAME).max(48.0) + 4.0;
    c = Canvas::new(wide.ceil(), 72.0, shaper);

    let (x, y, w, h, fold) = ((wide - 38.0) / 2.0, 3.0, 38.0, 48.0, 11.0);
    let sheet = |by: f32| {
        [
            (x + by, y + by),
            (x + w - fold - by * 0.4, y + by),
            (x + w - by, y + fold + by * 0.4),
            (x + w - by, y + h - by),
            (x + by, y + h - by),
        ]
    };
    c.fill(&polygon(&sheet(0.0)), color);
    c.fill(&polygon(&sheet(1.5)), 0xFF_FFFF);
    let corner = [
        (x + w - fold, y),
        (x + w, y + fold),
        (x + w - fold, y + fold),
    ];
    c.fill(&polygon(&corner), color);
    for i in 0..3 {
        c.rect([x + 7.0, y + 14.0 + 4.0 * i as f32, 17.0, 1.2], 0xBD_C1C6);
    }
    c.rect([x, y + 28.0, w, 14.0], color);
    let label = c.width(&ending, 10.5).min(w - 4.0);
    let at = (x + (w - label) / 2.0, y + 38.6);
    c.text(&ending, at, 10.5, w - 4.0, 0xFF_FFFF);
    let left = (wide - c.width(&name, NAME)) / 2.0;
    c.text(&name, (left, 66.0), NAME, wide, INK);
    c.done()
}

fn polygon(points: &[(f32, f32)]) -> Vec<PathCmd> {
    let to = |(i, (x, y)): (usize, &(f32, f32))| match i {
        0 => PathCmd::MoveTo(Point::new(*x, *y)),
        _ => PathCmd::LineTo(Point::new(*x, *y)),
    };
    let mut path: Vec<_> = points.iter().enumerate().map(to).collect();
    path.push(PathCmd::Close);
    path
}

/// As large as Word's: 192 by 96 points.
pub(super) fn signature(line: &SignatureLine, shaper: &dyn Shaper) -> Drawn {
    let mut c = Canvas::new(256.0, 128.0, shaper);
    c.text("X", (10.0, 72.0), 26.0, 40.0, INK);
    c.rect([10.0, 77.0, 236.0, 1.2], INK);
    c.text(&line.signer, (10.0, 95.0), 14.0, 236.0, INK);
    c.text(&line.title, (10.0, 113.0), 14.0, 236.0, GREY);
    c.done()
}

fn chunk(out: &mut Vec<u8>, name: &[u8; 4], data: &[u8]) {
    out.extend((data.len() as u32).to_be_bytes());
    let from = out.len();
    out.extend(name);
    out.extend(data);
    let mut c = u32::MAX;
    for byte in &out[from..] {
        c ^= u32::from(*byte);
        for _ in 0..8 {
            c = (c >> 1) ^ (0xEDB8_8320 * (c & 1));
        }
    }
    out.extend((!c).to_be_bytes());
}

/// A small file: one below 48 KB is shown at once, without a grey box before.
pub(crate) fn png(width: usize, height: usize, dots: &[u8]) -> Vec<u8> {
    write_png(width, height, dots, 3, 6)
}

/// `dots` are of 3 colors, or 4 with how solid they are; `level` is how hard
/// to try to make the file small, 1 to 10.
pub(crate) fn write_png(
    width: usize,
    height: usize,
    dots: &[u8],
    colors: usize,
    level: u8,
) -> Vec<u8> {
    let mut rows = Vec::with_capacity(dots.len() + height);
    for row in dots.chunks_exact(width.max(1) * colors) {
        rows.push(0);
        rows.extend(row);
    }
    let data = miniz_oxide::deflate::compress_to_vec_zlib(&rows, level);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut head = Vec::new();
    head.extend((width as u32).to_be_bytes());
    head.extend((height as u32).to_be_bytes());
    head.extend([8, if colors == 4 { 6 } else { 2 }, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &head);
    chunk(&mut out, b"IDAT", &data);
    chunk(&mut out, b"IEND", &[]);
    out
}

/// A PNG with a word and what it says, a zero between them.
pub(crate) fn with_text(mut png: Vec<u8>, text: &str) -> Vec<u8> {
    let mut part = Vec::new();
    chunk(&mut part, b"tEXt", text.as_bytes());
    let at = png.len().min(8 + 25);
    png.splice(at..at, part);
    png
}

/// A PNG that says how many pixels it has to a metre.
pub(crate) fn with_density(mut png: Vec<u8>, density: u32) -> Vec<u8> {
    let mut about = [density.to_be_bytes(), density.to_be_bytes()].concat();
    about.push(1);
    let mut part = Vec::new();
    chunk(&mut part, b"pHYs", &about);
    // After the first part, which is 13 bytes and 12 around them.
    let at = png.len().min(8 + 25);
    png.splice(at..at, part);
    png
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed_editor::picture::{picture_size, picture_type};

    /// One white dot, as other programs pack it: the sums at the ends of
    /// the parts are known.
    #[test]
    fn a_png_has_the_right_sums() {
        let out = png(1, 1, &[255, 255, 255]);
        assert_eq!(out[29..33], [0x90, 0x77, 0x53, 0xDE]);
        // Adler-32 of 00 FF FF FF.
        let sum = [0x05, 0xFE, 0x02, 0xFE];
        assert!(out.windows(4).any(|w| w == sum));
        assert_eq!(out[out.len() - 4..], [0xAE, 0x42, 0x60, 0x82]);
    }

    #[test]
    fn icons_and_lines_are_pictures() {
        let shaper = crate::shaper();
        let long = "एउटा धेरै लामो नाम भएको कागज with a very long name.xlsx";
        for name in ["a.pdf", "noending", "", long] {
            let icon = file_icon(name, &shaper);
            assert_eq!(picture_type(&icon.png).unwrap().0, "image/png");
            let (w, h) = picture_size(&icon.png).unwrap();
            assert!(w <= 125 * 3 && h == 72 * 3, "{name}: {w} by {h}");
        }
        let line = SignatureLine {
            signer: "आशा राई".into(),
            ..SignatureLine::default()
        };
        let drawn = signature(&line, &shaper);
        assert_eq!(drawn.size, (256.0, 128.0));
        assert!(drawn.png.len() < 48 << 10, "{}", drawn.png.len());
    }
}
