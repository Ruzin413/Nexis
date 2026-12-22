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

    /// Adds the picture's objects and returns the image's number.
    pub(crate) fn embed(&self, file: &mut PdfFile) -> u32 {
        let image = |space: &str, data: Vec<u8>, more: Option<(&str, Object)>| {
            let mut dict = vec![
                ("Type".to_string(), Object::Name("XObject".to_string())),
                ("Subtype".to_string(), Object::Name("Image".to_string())),
                ("Width".to_string(), Object::Int(i64::from(self.width))),
                ("Height".to_string(), Object::Int(i64::from(self.height))),
                ("ColorSpace".to_string(), Object::Name(space.to_string())),
                ("BitsPerComponent".to_string(), Object::Int(8)),
            ];
            dict.extend(more.map(|(k, v)| (k.to_string(), v)));
            Object::Stream(Stream::with_dict(dict, data))
        };
        match &self.data {
            Data::Jpeg { bytes, gray } => {
                let space = if *gray { "DeviceGray" } else { "DeviceRGB" };
                let filter = Object::Name("DCTDecode".to_string());
                file.add_object(image(space, bytes.clone(), Some(("Filter", filter))))
            }
            Data::Pixels { rgb, alpha } => {
                let mask = alpha.as_ref().map(|a| {
                    let mask = file.add_object(image("DeviceGray", a.clone(), None));
                    ("SMask", Object::Reference(mask))
                });
                file.add_object(image("DeviceRGB", rgb.clone(), mask))
            }
        }
    }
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
