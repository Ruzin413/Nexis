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
