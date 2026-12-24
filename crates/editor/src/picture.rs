//! What a picture file is, from its first bytes.

/// Bytes of a picture file and its MIME type, from its first bytes.
pub fn picture_type(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    Some(if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        ("image/png", "png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        ("image/jpeg", "jpeg")
    } else if bytes.starts_with(b"GIF8") {
        ("image/gif", "gif")
    } else if bytes.starts_with(b"BM") {
        ("image/bmp", "bmp")
    } else {
        return None;
    })
}

/// The size a picture is meant to have, in pixels at 96 to an inch: a PNG may
/// say how many it has to a metre, as copies made for sharp screens do.
pub fn natural_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let (w, h) = picture_size(bytes)?;
    let mut i = 8;
    // The parts of a PNG before the picture itself.
    while bytes.starts_with(b"\x89PNG") {
        let Some(head) = bytes.get(i..i + 8) else {
            break;
        };
        let len = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        match &head[4..] {
            b"pHYs" => {
                let Some(b) = bytes.get(i + 8..i + 17).filter(|b| b[8] == 1) else {
                    break;
                };
                let across = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
                let inch = f64::from(across) * 0.0254;
                if (72.0..=1200.0).contains(&inch.round()) {
                    let size = |n: u32| ((f64::from(n) * 96.0 / inch).round() as u32).max(1);
                    return Some((size(w), size(h)));
                }
                break;
            }
            b"IDAT" | b"IEND" => break,
            _ => {}
        }
        match i.checked_add(len).and_then(|i| i.checked_add(12)) {
            Some(next) => i = next,
            None => break,
        }
    }
    Some((w, h))
}

/// Width and height in pixels of a PNG, JPEG, GIF or BMP, from its header.
pub fn picture_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let be32 = |i: usize| Some(u32::from_be_bytes(bytes.get(i..i + 4)?.try_into().ok()?));
    let be16 = |i: usize| Some(u16::from_be_bytes(bytes.get(i..i + 2)?.try_into().ok()?) as u32);
    let le16 = |i: usize| Some(u16::from_le_bytes(bytes.get(i..i + 2)?.try_into().ok()?) as u32);
    let le32 = |i: usize| Some(i32::from_le_bytes(bytes.get(i..i + 4)?.try_into().ok()?));
    match picture_type(bytes)?.1 {
        "png" => Some((be32(16)?, be32(20)?)),
        "gif" => Some((le16(6)?, le16(8)?)),
        "bmp" => Some((le32(18)?.unsigned_abs(), le32(22)?.unsigned_abs())),
        _ => {
            // JPEG: walk the markers to a start-of-frame.
            let mut i = 2;
            while i + 9 < bytes.len() {
                if bytes[i] != 0xFF {
                    return None;
                }
                let marker = bytes[i + 1];
                match marker {
                    // Any number of these may stand before a marker.
                    0xFF => {
                        i += 1;
                        continue;
                    }
                    // Nothing follows these, not even a length.
                    0x01 | 0xD0..=0xD8 => {
                        i += 2;
                        continue;
                    }
                    _ => {}
                }
                let len = be16(i + 2)? as usize;
                if matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
                    return Some((be16(i + 7)?, be16(i + 5)?));
                }
                i += 2 + len;
            }
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Flickr writes a photo so: its details, padding, then the size.
    #[test]
    fn a_jpeg_with_padding_between_its_parts_has_a_size() {
        let start = [0xFF, 0xD8, 0xFF, 0xE1, 0, 4, 9, 9];
        let frame = [0xFF, 0xC0, 0, 17, 8, 4, 0, 3, 0, 3, 1, 0x22, 0];
        for between in [&[][..], &[0xFF], &[0xFF, 0xFF, 0xFF], &[0xFF, 0x01]] {
            let bytes = [&start[..], between, &frame[..]].concat();
            assert_eq!(picture_size(&bytes), Some((768, 1024)), "{between:?}");
        }
        assert_eq!(picture_size(&[0xFF; 4000]), None);
    }
}
