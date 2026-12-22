//! Pictures of pages, to compare them with other readers.

use ed_pdf_read::Picture;

pub struct Canvas {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<[f32; 3]>,
}

impl From<Picture> for Canvas {
    fn from(picture: Picture) -> Self {
        let Picture::Rgba {
            width,
            height,
            pixels,
        } = picture
        else {
            panic!("a page is no JPEG");
        };
        let pixels = pixels.as_chunks::<4>().0.iter();
        Self {
            width: width as usize,
            height: height as usize,
            pixels: pixels
                .map(|&[r, g, b, _]| [r, g, b].map(f32::from))
                .collect(),
        }
    }
}

/// Writes a PNG file with pictures side by side.
pub fn write_png(path: &std::path::Path, parts: &[&Canvas]) {
    let height = parts.iter().map(|part| part.height).max().unwrap();
    let width: usize = parts.iter().map(|part| part.width + 4).sum();
    let mut rows = Vec::new();
    for y in 0..height {
        rows.push(0);
        for part in parts {
            for x in 0..part.width {
                let pixel = part
                    .pixels
                    .get(y * part.width + x)
                    .copied()
                    .unwrap_or_default();
                rows.extend(pixel.map(|v| v.round() as u8));
            }
            rows.extend([255, 0, 255].repeat(4));
        }
    }
    let crc = |data: &[u8]| {
        !data.iter().fold(!0u32, |crc, &byte| {
            (0..8).fold(crc ^ u32::from(byte), |crc, _| {
                crc >> 1 ^ (0xEDB8_8320 * (crc & 1))
            })
        })
    };
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |name: &[u8], data: &[u8]| {
        out.extend((data.len() as u32).to_be_bytes());
        let body = [name, data].concat();
        out.extend(&body);
        out.extend(crc(&body).to_be_bytes());
    };
    let mut head = (width as u32).to_be_bytes().to_vec();
    head.extend((height as u32).to_be_bytes());
    head.extend([8, 2, 0, 0, 0]);
    chunk(b"IHDR", &head);
    chunk(
        b"IDAT",
        &miniz_oxide::deflate::compress_to_vec_zlib(&rows, 6),
    );
    chunk(b"IEND", &[]);
    std::fs::write(path, out).unwrap();
}

/// Reads an uncompressed BMP file of 24 or 32 bits.
pub fn read_bmp(path: &std::path::Path) -> Canvas {
    let data = std::fs::read(path).unwrap();
    let number = |at: usize| i32::from_le_bytes(data[at..at + 4].try_into().unwrap());
    let (start, width, height) = (number(10) as usize, number(18) as usize, number(22));
    let bytes = usize::from(data[28]) / 8;
    let stride = (width * bytes).next_multiple_of(4);
    let rows = height.unsigned_abs() as usize;
    let mut pixels = Vec::with_capacity(width * rows);
    for y in 0..rows {
        let y = if height > 0 { rows - 1 - y } else { y };
        let row = &data[start + y * stride..];
        pixels.extend((0..width).map(|x| {
            let p = &row[x * bytes..];
            [p[2], p[1], p[0]].map(f32::from)
        }));
    }
    Canvas {
        width,
        height: rows,
        pixels,
    }
}
