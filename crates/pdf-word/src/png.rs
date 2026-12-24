//! Writes PNG files.

use miniz_oxide::deflate::compress_to_vec_zlib;

fn chunk(out: &mut Vec<u8>, name: &[u8; 4], data: &[u8]) {
    out.extend((data.len() as u32).to_be_bytes());
    let from = out.len();
    out.extend(name);
    out.extend(data);
    out.extend(crc(&out[from..]).to_be_bytes());
}

fn crc(data: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0; 256];
        let mut n = 0;
        while n < 256 {
            let mut c = n as u32;
            let mut bit = 0;
            while bit < 8 {
                c = if c & 1 == 1 {
                    0xEDB8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
                bit += 1;
            }
            table[n] = c;
            n += 1;
        }
        table
    };
    let mut c = u32::MAX;
    for byte in data {
        c = TABLE[((c ^ u32::from(*byte)) & 0xFF) as usize] ^ (c >> 8);
    }
    !c
}

/// A PNG file of pixels with red, green, blue and alpha.
pub fn encode(width: u32, height: u32, pixels: &[u8]) -> Vec<u8> {
    let opaque = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .all(|pixel| pixel[3] == 255);
    let gray = opaque
        && pixels
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| p[0] == p[1] && p[1] == p[2]);
    let (kind, size) = match (opaque, gray) {
        (true, true) => (0, 1),
        (true, false) => (2, 3),
        _ => (6, 4),
    };
    let row = width as usize * 4;
    let mut data = Vec::with_capacity(pixels.len() / 4 * size + height as usize);
    for line in pixels.chunks_exact(row.max(4)) {
        // The difference to the pixel on the left: small for photos and
        // plain areas alike.
        data.push(1);
        let mut before = [0u8; 4];
        for pixel in line.as_chunks::<4>().0 {
            for channel in 0..size {
                data.push(pixel[channel].wrapping_sub(before[channel]));
            }
            before.copy_from_slice(pixel);
        }
    }
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = Vec::with_capacity(13);
    header.extend(width.to_be_bytes());
    header.extend(height.to_be_bytes());
    header.extend([8, kind, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &header);
    chunk(&mut out, b"IDAT", &compress_to_vec_zlib(&data, 4));
    chunk(&mut out, b"IEND", &[]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_written_as_png() {
        // The check value of an empty IEND chunk is known.
        let file = encode(1, 1, &[255, 0, 0, 255]);
        assert!(file.ends_with(b"\0\0\0\0IEND\xAE\x42\x60\x82"));
        assert_eq!(file[24..29], [8, 2, 0, 0, 0]);
        // Red as one row with the filter for the pixel on the left.
        let size = u32::from_be_bytes(file[33..37].try_into().unwrap()) as usize;
        let data = miniz_oxide::inflate::decompress_to_vec_zlib(&file[41..41 + size]).unwrap();
        assert_eq!(data, [1, 255, 0, 0]);
    }
}
