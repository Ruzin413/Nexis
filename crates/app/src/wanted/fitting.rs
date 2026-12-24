//! Whether bytes from outside are a picture that can go into a file, and
//! WebP, which Office does not show everywhere, as PNG.

use ed_editor::picture::{picture_size, picture_type};
use gpui::ImageFormat;

/// Pictures with more dots than this would fill the memory.
const MOST_DOTS: u64 = 60_000_000;
const LONGEST_SIDE: u32 = 16_000;

/// The size a WebP says it has, from its first part.
fn webp_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if !bytes.starts_with(b"RIFF") || bytes.get(8..12)? != b"WEBP" {
        return None;
    }
    let at = |i: usize| bytes.get(i).map(|b| u32::from(*b));
    match bytes.get(12..16)? {
        b"VP8X" => {
            let side = |i| Some((at(i)? | at(i + 1)? << 8 | at(i + 2)? << 16) + 1);
            Some((side(24)?, side(27)?))
        }
        b"VP8L" => {
            let bits = at(21)? | at(22)? << 8 | at(23)? << 16 | at(24)? << 24;
            Some(((bits & 0x3FFF) + 1, ((bits >> 14) & 0x3FFF) + 1))
        }
        b"VP8 " => {
            let side = |i| Some((at(i)? | at(i + 1)? << 8) & 0x3FFF);
            Some((side(26)?, side(28)?))
        }
        _ => None,
    }
}

fn size(bytes: &[u8]) -> Option<(u32, u32)> {
    picture_size(bytes).or_else(|| webp_size(bytes))
}

pub fn format(bytes: &[u8]) -> Option<ImageFormat> {
    match picture_type(bytes) {
        Some((kind, _)) => crate::paint::image_format(kind),
        None => webp_size(bytes).map(|_| ImageFormat::Webp),
    }
}

/// Its width by its height.
pub fn ratio(bytes: &[u8]) -> Option<f32> {
    let (w, h) = size(bytes)?;
    (w > 0 && h > 0).then(|| w as f32 / h as f32)
}

/// What a picture looks like in 64 bits: which of its parts are lighter than
/// those beside them. Another size or another file format changes few.
pub fn print(bytes: &[u8]) -> Option<u64> {
    // A huge one would take too long for the window's thread.
    let (w, h) = size(bytes)?;
    if u64::from(w) * u64::from(h) > 12_000_000 {
        return None;
    }
    let p = crate::pictures::decoded(bytes, format(bytes)?)?;
    let (w, h) = (p.width as usize, p.height as usize);
    if w < 9 || h < 8 || p.pixels.len() < w * h {
        return None;
    }
    let mut parts = [[0u64; 9]; 8];
    for (y, row) in parts.iter_mut().enumerate() {
        for (x, part) in row.iter_mut().enumerate() {
            let (rows, cols) = (y * h / 8..(y + 1) * h / 8, x * w / 9..(x + 1) * w / 9);
            let mut sum = 0u64;
            let mut count = 0u64;
            // A few dots of each part are enough.
            for i in rows.step_by((h / 64).max(1)) {
                for j in cols.clone().step_by((w / 72).max(1)) {
                    let d = p.pixels[i * w + j];
                    sum += u64::from(d[0]) + 2 * u64::from(d[1]) + u64::from(d[2]);
                    count += 1;
                }
            }
            *part = sum / count.max(1);
        }
    }
    let mut print = 0u64;
    for row in &parts {
        for x in 0..8 {
            print = print << 1 | u64::from(row[x] > row[x + 1] + 4);
        }
    }
    // One color all over looks like any other.
    (print.count_ones() > 3).then_some(print)
}

/// Whether two pictures look the same.
pub fn alike(a: u64, b: u64) -> bool {
    (a ^ b).count_ones() <= 5
}

/// Whether it is small enough to be shown in the window.
pub fn can_show(bytes: &[u8]) -> bool {
    size(bytes).is_some_and(|(w, h)| w.min(h) > 0 && w.max(h) <= 4_000)
}

/// The picture as it goes into a file, or `None` when it is none or too
/// large. A WebP takes a moment, so not on the window's thread.
pub fn fitting(bytes: Vec<u8>) -> Option<Vec<u8>> {
    let (w, h) = size(&bytes)?;
    let dots = u64::from(w) * u64::from(h);
    if dots == 0 || w.max(h) > LONGEST_SIDE || dots > MOST_DOTS {
        return None;
    }
    if picture_type(&bytes).is_some() {
        return Some(bytes);
    }
    let p = crate::pictures::decoded(&bytes, ImageFormat::Webp)?;
    let solid = p.pixels.iter().all(|p| p[3] == 255);
    Some(match solid {
        true => {
            let dots: Vec<u8> = p.pixels.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
            crate::view::write_png(p.width, p.height, &dots, 3, 6)
        }
        false => crate::view::write_png(p.width, p.height, p.pixels.as_flattened(), 4, 6),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One white dot without loss, as `cwebp -lossless` writes it.
    const DOT: [u8; 26] = [
        b'R', b'I', b'F', b'F', 18, 0, 0, 0, b'W', b'E', b'B', b'P', b'V', b'P', b'8', b'L', 5, 0,
        0, 0, 0x2F, 0, 0, 0, 0, 0,
    ];

    #[test]
    fn a_webp_tells_its_size() {
        assert_eq!(size(&DOT), Some((1, 1)));
        let mut wide = b"RIFF\0\0\0\0WEBPVP8X\x0A\0\0\0\0\0\0\0".to_vec();
        wide.extend([0x7F, 0x07, 0, 0x37, 0x04, 0]);
        assert_eq!(size(&wide), Some((1920, 1080)));
        // It says so but there is nothing in it.
        assert_eq!(fitting(wide), None);
    }

    #[test]
    fn a_smaller_copy_looks_the_same_and_another_picture_does_not() {
        let paint = |w: usize, h: usize, turn: f64| {
            let mut dots = Vec::new();
            for y in 0..h {
                for x in 0..w {
                    let (fx, fy) = (x as f64 / w as f64, y as f64 / h as f64);
                    let light = ((fx * 9.0 + turn).sin() * (fy * 7.0 + turn).cos() + 1.0) * 120.0;
                    dots.extend([light as u8; 3]);
                }
            }
            crate::view::write_png(w, h, &dots, 3, 3)
        };
        let whole = print(&paint(320, 240, 0.0)).unwrap();
        assert!(alike(whole, print(&paint(160, 120, 0.0)).unwrap()));
        assert!(!alike(whole, print(&paint(320, 240, 2.0)).unwrap()));
        assert_eq!(
            print(&crate::view::write_png(40, 40, &[9; 4800], 3, 3)),
            None
        );
        assert_eq!(print(b"no picture"), None);
    }

    #[test]
    fn what_is_too_large_or_no_picture_is_left() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0DIHDR".to_vec();
        png.extend(40_000u32.to_be_bytes());
        png.extend(40_000u32.to_be_bytes());
        assert_eq!(size(&png), Some((40_000, 40_000)));
        assert_eq!(fitting(png), None);
        assert_eq!(fitting(b"<svg onload='x'/>".to_vec()), None);
        assert_eq!(fitting(Vec::new()), None);
        let small = crate::view::write_png(2, 1, &[9; 6], 3, 6);
        assert_eq!(fitting(small.clone()), Some(small));
    }

    proptest::proptest! {
        #[test]
        fn any_bytes_are_no_panic(tail in proptest::collection::vec(proptest::num::u8::ANY, 0..80)) {
            for head in [&b"RIFF\0\0\0\0WEBPVP8 "[..], b"RIFF\0\0\0\0WEBPVP8L", b"RIFF\0\0\0\0WEBPVP8X", b""] {
                let bytes = [head, &tail].concat();
                let _ = (size(&bytes), format(&bytes));
            }
        }
    }
}
