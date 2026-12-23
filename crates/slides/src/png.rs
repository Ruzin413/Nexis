//! Pictures made here as PNG files, for what stands on a slide for a video
//! or a sound. They are not packed: the presentation's file packs them.

/// Blue-violet, as the marks of other things that are not text.
const SPEAKER: [u8; 3] = [0x5B, 0x5F, 0xC7];

fn chunk(out: &mut Vec<u8>, name: &[u8; 4], data: &[u8]) {
    out.extend((data.len() as u32).to_be_bytes());
    let from = out.len();
    out.extend(name);
    out.extend(data);
    let mut table = [0u32; 256];
    for (i, t) in table.iter_mut().enumerate() {
        *t = (0..8).fold(i as u32, |c, _| (c >> 1) ^ (0xEDB8_8320 * (c & 1)));
    }
    let c = out[from..].iter().fold(u32::MAX, |c, v| {
        (c >> 8) ^ table[((c ^ u32::from(*v)) & 0xFF) as usize]
    });
    out.extend((!c).to_be_bytes());
}

/// `dots` are 3 bytes each, red first, or 4 with how much of it covers.
pub fn png(width: usize, height: usize, dots: &[u8], cover: bool) -> Vec<u8> {
    let row = width.max(1) * if cover { 4 } else { 3 };
    let mut rows = Vec::with_capacity(dots.len() + height);
    for r in dots.chunks_exact(row) {
        rows.push(0);
        rows.extend(r);
    }
    let count = rows.chunks(0xFFFF).count();
    let mut data = Vec::with_capacity(rows.len() + 5 * count + 6);
    data.extend([0x78, 0x01]);
    for (i, part) in rows.chunks(0xFFFF).enumerate() {
        data.push(u8::from(i + 1 == count));
        let len = part.len() as u16;
        data.extend(len.to_le_bytes());
        data.extend((!len).to_le_bytes());
        data.extend(part);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for v in &rows {
        a = (a + u32::from(*v)) % 65_521;
        b = (b + a) % 65_521;
    }
    data.extend((b << 16 | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut head = Vec::new();
    head.extend((width as u32).to_be_bytes());
    head.extend((height as u32).to_be_bytes());
    head.extend([8, if cover { 6 } else { 2 }, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &head);
    chunk(&mut out, b"IDAT", &data);
    chunk(&mut out, b"IEND", &[]);
    out
}

/// Whether a loudspeaker with its waves covers a point of a square from 0
/// to 1.
fn on_speaker(x: f32, y: f32) -> bool {
    let up = (y - 0.5).abs();
    // The box and the horn that opens to the right.
    if (0.10..0.26).contains(&x) && up < 0.13 {
        return true;
    }
    if (0.26..0.48).contains(&x) && up < 0.13 + (x - 0.26) * 0.95 {
        return true;
    }
    let (dx, far) = (x - 0.48, (x - 0.48).hypot(y - 0.5));
    let wave = |r: f32| (far - r).abs() < 0.028;
    dx > 0.0 && up < dx * 1.15 && (wave(0.16) || wave(0.28) || wave(0.40))
}

/// The picture of a sound.
pub fn speaker() -> Vec<u8> {
    const SIDE: usize = 192;
    const FINE: usize = 4;
    let mut dots = Vec::with_capacity(SIDE * SIDE * 4);
    for i in 0..SIDE * SIDE {
        let (x, y) = (i % SIDE, i / SIDE);
        let part = |k: usize, v: usize| (v as f32 + (k as f32 + 0.5) / FINE as f32) / SIDE as f32;
        let hits = (0..FINE * FINE).filter(|k| on_speaker(part(k % FINE, x), part(k / FINE, y)));
        dots.extend(SPEAKER);
        dots.push((hits.count() * 255 / (FINE * FINE)) as u8);
    }
    png(SIDE, SIDE, &dots, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed_editor::picture::{picture_size, picture_type};

    /// One white dot, as other programs pack it: the sums at the ends of
    /// the parts are known.
    #[test]
    fn a_png_has_the_right_sums() {
        let out = png(1, 1, &[255, 255, 255], false);
        assert_eq!(out[29..33], [0x90, 0x77, 0x53, 0xDE]);
        // Adler-32 of 00 FF FF FF.
        let sum = [0x05, 0xFE, 0x02, 0xFE];
        assert!(out.windows(4).any(|w| w == sum));
        assert_eq!(out[out.len() - 4..], [0xAE, 0x42, 0x60, 0x82]);
    }

    #[test]
    fn a_sound_has_a_picture() {
        let icon = speaker();
        assert_eq!(picture_type(&icon).unwrap().0, "image/png");
        assert_eq!(picture_size(&icon), Some((192, 192)));
    }
}
