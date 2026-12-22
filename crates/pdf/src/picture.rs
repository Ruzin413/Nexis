//! Pictures as PDF image objects.

use crate::file::PdfFile;
use crate::object::{Object, Stream};

/// A picture a page can show.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    width: u32,
    height: u32,
    data: Data,
}

#[derive(Clone, Debug, PartialEq)]
enum Data {
    /// A JPEG file, kept as it is.
    Jpeg { bytes: Vec<u8>, gray: bool },
    /// Three bytes a pixel, and one of alpha unless all are opaque.
    Pixels {
        rgb: Vec<u8>,
        alpha: Option<Vec<u8>>,
    },
}

impl Picture {
    /// A JPEG file, stored without decoding it. `None` when it is not a JPEG
    /// every PDF reader shows right: CMYK, more than 8 bits, or damaged.
    pub fn jpeg(bytes: &[u8]) -> Option<Picture> {
        let (width, height, components) = jpeg_header(bytes)?;
        let gray = match components {
            1 => true,
            3 => false,
            _ => return None,
        };
        Some(Picture {
            width,
            height,
            data: Data::Jpeg {
                bytes: bytes.to_vec(),
                gray,
            },
        })
    }

    /// Pixels of four bytes, in rows from the top: red, green, blue and an
    /// alpha the colours are not multiplied by. `None` when `rgba` is not
    /// exactly `width * height` pixels, or there are none.
    pub fn rgba(width: u32, height: u32, rgba: &[u8]) -> Option<Picture> {
        let bytes = u64::from(width)
            .checked_mul(u64::from(height))?
            .checked_mul(4)?;
        if bytes == 0 || bytes != rgba.len() as u64 {
            return None;
        }
        let (pixels, _) = rgba.as_chunks::<4>();
        let rgb = pixels.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
        let alpha = pixels
            .iter()
            .any(|p| p[3] != 255)
            .then(|| pixels.iter().map(|p| p[3]).collect());
        Some(Picture {
            width,
            height,
            data: Data::Pixels { rgb, alpha },
        })
    }

    /// Adds the picture's objects and returns the image's number. `small`
    /// takes more time to find a short form of the pixels.
    pub(crate) fn embed(&self, file: &mut PdfFile, small: bool) -> u32 {
        let image = |space: &str, more: Vec<(&str, Object)>, data: Vec<u8>| {
            let mut dict = vec![
                ("Type".to_string(), Object::Name("XObject".to_string())),
                ("Subtype".to_string(), Object::Name("Image".to_string())),
                ("Width".to_string(), Object::Int(i64::from(self.width))),
                ("Height".to_string(), Object::Int(i64::from(self.height))),
                ("ColorSpace".to_string(), Object::Name(space.to_string())),
                ("BitsPerComponent".to_string(), Object::Int(8)),
            ];
            dict.extend(more.into_iter().map(|(k, v)| (k.to_string(), v)));
            Object::Stream(Stream::with_dict(dict, data))
        };
        let pixels = |samples: &[u8], channels: usize| {
            let space = if channels == 1 {
                "DeviceGray"
            } else {
                "DeviceRGB"
            };
            if !small {
                return (space, Vec::new(), samples.to_vec());
            }
            let row = self.width as usize * channels;
            let (data, is_predicted) = squeeze(samples, row, channels);
            let mut more = vec![("Filter", Object::Name("FlateDecode".to_string()))];
            if is_predicted {
                let int = |value: usize| Object::Int(value as i64);
                let parameters = [
                    ("Predictor", int(15)),
                    ("Colors", int(channels)),
                    ("Columns", int(self.width as usize)),
                ];
                let parameters = parameters.map(|(key, value)| (key.to_string(), value));
                more.push(("DecodeParms", Object::Dict(parameters.to_vec())));
            }
            (space, more, data)
        };
        match &self.data {
            Data::Jpeg { bytes, gray } => {
                let space = if *gray { "DeviceGray" } else { "DeviceRGB" };
                let filter = Object::Name("DCTDecode".to_string());
                file.add_object(image(space, vec![("Filter", filter)], bytes.clone()))
            }
            Data::Pixels { rgb, alpha } => {
                let mask = alpha.as_ref().map(|alpha| {
                    let (space, more, data) = pixels(alpha, 1);
                    file.add_object(image(space, more, data))
                });
                let is_gray = |p: &[u8; 3]| p[0] == p[1] && p[1] == p[2];
                let colors = rgb.as_chunks::<3>().0;
                let (space, mut more, data) = if small && colors.iter().all(is_gray) {
                    let gray: Vec<u8> = colors.iter().map(|p| p[0]).collect();
                    pixels(&gray, 1)
                } else {
                    pixels(rgb, 3)
                };
                more.extend(mask.map(|mask| ("SMask", Object::Reference(mask))));
                file.add_object(image(space, more, data))
            }
        }
    }
}

/// With more bytes than this only one way to compress a picture is tried.
const MOST_TRIED: usize = 16 << 20;

/// Compresses samples in rows, and says whether each row was written as the
/// difference to its neighbours (PNG filters): shorter for photographs, but
/// not always for drawings.
fn squeeze(samples: &[u8], row: usize, step: usize) -> (Vec<u8>, bool) {
    let compress = |data: &[u8]| miniz_oxide::deflate::compress_to_vec_zlib(data, 6);
    let mut filtered = Vec::with_capacity(samples.len() + samples.len() / row.max(1) + 1);
    let mut above = vec![0u8; row];
    let mut tries: [Vec<u8>; 5] = std::array::from_fn(|_| vec![0; row]);
    for line in samples.chunks_exact(row.max(1)) {
        for (i, &value) in line.iter().enumerate() {
            let left = if i >= step { line[i - step] } else { 0 };
            let corner = if i >= step { above[i - step] } else { 0 };
            let up = above[i];
            let (l, u, c) = (i32::from(left), i32::from(up), i32::from(corner));
            // Whichever is nearest to left + up - corner.
            let (from_left, from_up) = ((u - c).abs(), (l - c).abs());
            let from_corner = (l + u - 2 * c).abs();
            let nearest = if from_left <= from_up && from_left <= from_corner {
                left
            } else if from_up <= from_corner {
                up
            } else {
                corner
            };
            let guesses = [0, left, up, ((l + u) / 2) as u8, nearest];
            for (tried, guess) in tries.iter_mut().zip(guesses) {
                tried[i] = value.wrapping_sub(guess);
            }
        }
        // The smallest differences compress best, as a rule.
        let size = |tried: &Vec<u8>| -> u64 {
            tried
                .iter()
                .map(|v| u64::from((*v as i8).unsigned_abs()))
                .sum()
        };
        let best = (0..tries.len())
            .min_by_key(|kind| size(&tries[*kind]))
            .unwrap_or(0);
        filtered.push(best as u8);
        filtered.extend_from_slice(&tries[best]);
        above.copy_from_slice(line);
    }
    let filtered = compress(&filtered);
    if samples.len() <= MOST_TRIED {
        let plain = compress(samples);
        if plain.len() <= filtered.len() {
            return (plain, false);
        }
    }
    (filtered, true)
}

/// Width, height and number of colour components from a JPEG's frame header.
fn jpeg_header(bytes: &[u8]) -> Option<(u32, u32, u8)> {
    let mut at = 2;
    if bytes.get(..2)? != [0xFF, 0xD8] {
        return None;
    }
    loop {
        if *bytes.get(at)? != 0xFF {
            return None;
        }
        // Any number of fill bytes may precede a marker.
        while *bytes.get(at)? == 0xFF {
            at += 1;
        }
        let marker = bytes[at];
        at += 1;
        // Markers without a length.
        if marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            continue;
        }
        let word = |i: usize| Some(u16::from_be_bytes([*bytes.get(i)?, *bytes.get(i + 1)?]));
        let length = usize::from(word(at)?);
        match marker {
            // Baseline, extended and progressive frames: what PDF allows.
            0xC0..=0xC2 => {
                let (bits, height, width) = (*bytes.get(at + 2)?, word(at + 3)?, word(at + 5)?);
                let components = *bytes.get(at + 7)?;
                return (bits == 8 && width > 0 && height > 0).then_some((
                    width.into(),
                    height.into(),
                    components,
                ));
            }
            // Other frames, the end, or image data before any frame.
            0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF | 0xD9 | 0xDA => return None,
            _ if length < 2 => return None,
            _ => at += length,
        }
    }
}
