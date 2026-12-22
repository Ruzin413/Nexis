//! Pictures: samples in any colour space, with masks, as RGBA.

use std::sync::Arc;

use crate::Error;
use crate::color::ColorSpace;
use crate::document::Document;
use crate::filter::{Decoded, ImageFormat};
use crate::jpeg::{self, Jpeg};
use crate::object::{Dict, Object};
use crate::resources::Resources;
use crate::{fax, jbig2};

const MAX_SIDE: i64 = 1 << 20;
const MAX_SOURCE_PIXELS: usize = 1 << 28;

/// A picture of a page, by the key its items name.
#[derive(Clone, Debug, PartialEq)]
pub enum Picture {
    /// A JPEG file, as it stands in the document.
    Jpeg(Arc<[u8]>),
    /// Four bytes a pixel: red, green, blue and alpha. The colours are not
    /// multiplied by the alpha.
    Rgba {
        width: u32,
        height: u32,
        pixels: Arc<[u8]>,
    },
}

impl Picture {
    /// The picture as RGBA. `None` when it is a damaged JPEG file.
    pub fn decoded(&self) -> Option<Picture> {
        let Self::Jpeg(data) = self else {
            return Some(self.clone());
        };
        let info = jpeg::info(data)?;
        let jpeg = Jpeg::decode(data, None, usize::MAX)?;
        let mut pixels = Vec::with_capacity(info.width * info.height * 4);
        let mut row = Vec::new();
        for y in 0..info.height {
            jpeg.row(y, &mut row);
            for sample in row.chunks_exact(info.components) {
                let [r, g, b] = match *sample {
                    [r, g, b] => [r, g, b],
                    _ => [sample[0]; 3],
                };
                pixels.extend([r, g, b, 255]);
            }
        }
        Some(Self::Rgba {
            width: info.width as u32,
            height: info.height as u32,
            pixels: pixels.into(),
        })
    }

    /// Bytes in memory.
    pub fn size(&self) -> usize {
        match self {
            Self::Jpeg(data) => data.len(),
            Self::Rgba { pixels, .. } => pixels.len(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bitmap {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
}

/// What was read of a picture.
pub enum Loaded {
    Jpeg(Arc<[u8]>),
    Bitmap(Bitmap),
    /// A stencil: painted with the current colour where its alpha says so.
    /// The colours in the bitmap mean nothing.
    Stencil(Bitmap),
}

/// Why a picture cannot be shown.
pub struct Unsupported(pub &'static str);

enum Samples {
    Raw(Vec<u8>),
    Jpeg(Jpeg),
}

struct Layout {
    width: usize,
    height: usize,
    components: usize,
    bits: usize,
}

pub struct Loader<'a> {
    pub document: &'a Document,
    pub resources: &'a Resources,
    /// Most pixels a picture may have; larger ones are made smaller.
    pub max_pixels: usize,
    /// Bytes that may still be decoded.
    pub budget: &'a mut usize,
}

impl Loader<'_> {
    fn get(&self, dict: &Dict, key: &str) -> Object {
        self.document.lookup(dict, key).unwrap_or(Object::Null)
    }

    /// Reads a picture. `decode` runs the filters of its data. A JPEG file
    /// stays one unless `pixels` are needed.
    pub fn load(
        &mut self,
        dict: &Dict,
        decode: &dyn Fn(usize) -> Result<Decoded, Error>,
        pixels: bool,
    ) -> Result<Loaded, Unsupported> {
        let data = decode(*self.budget).map_err(|error| match error {
            Error::LimitExceeded(_) => Unsupported("very large picture"),
            _ => Unsupported("damaged picture"),
        })?;
        let stencil = self.get(dict, "ImageMask") == Object::Bool(true);
        let mask = self.get(dict, "SMask");
        let mask = match (&mask, stencil) {
            (Object::Stream(_), false) => mask,
            _ if stencil => Object::Null,
            _ => self.get(dict, "Mask"),
        };
        let space = match dict.get("ColorSpace") {
            Some(space) if !stencil => ColorSpace::load(self.document, self.resources, space),
            _ => None,
        };
        let range = self.get(dict, "Decode");
        let range = range.as_array().unwrap_or_default().iter();
        let range: Vec<f64> = range.filter_map(Object::as_number).collect();
        let range: Vec<[f64; 2]> = range.as_chunks().0.to_vec();

        let side = |key| self.get(dict, key).as_int().unwrap_or(0).clamp(0, MAX_SIDE) as usize;
        let mut layout = Layout {
            width: side("Width"),
            height: side("Height"),
            components: space.as_ref().map_or(1, ColorSpace::components),
            bits: match self.get(dict, "BitsPerComponent").as_int() {
                _ if stencil => 1,
                Some(bits @ (1 | 2 | 4 | 8 | 16)) => bits as usize,
                _ => 8,
            },
        };
        let samples = match data {
            Decoded::Data(data) => Samples::Raw(data),
            Decoded::Image {
                format: ImageFormat::Jpeg,
                data,
                params,
            } => {
                let info = jpeg::info(&data).ok_or(Unsupported("damaged picture"))?;
                let transform = params.get("ColorTransform").and_then(Object::as_int);
                let transform = transform.map(|transform| transform != 0);
                let simple = matches!(space, None | Some(ColorSpace::Gray | ColorSpace::Rgb));
                let straight = range.iter().all(|range| *range == [0.0, 1.0]);
                if !pixels
                    && !stencil
                    && mask == Object::Null
                    && simple
                    && straight
                    && info.is_plain(transform)
                {
                    self.spend(data.len())?;
                    return Ok(Loaded::Jpeg(data.into()));
                }
                let jpeg = Jpeg::decode(&data, transform, *self.budget)
                    .ok_or(Unsupported("damaged picture"))?;
                layout = Layout {
                    width: info.width,
                    height: info.height,
                    components: info.components,
                    bits: 8,
                };
                Samples::Jpeg(jpeg)
            }
            Decoded::Image {
                format: ImageFormat::CcittFax,
                data,
                params,
            } => {
                let number = |key: &str| params.get(key).and_then(Object::as_int);
                let is_set = |key: &str| params.get(key) == Some(&Object::Bool(true));
                let size = |own: Option<i64>, other: usize| {
                    own.map_or(other, |v| v.clamp(0, MAX_SIDE) as usize)
                };
                layout.width = size(number("Columns"), 1728);
                if layout.height == 0 {
                    layout.height = size(number("Rows"), 0);
                }
                (layout.components, layout.bits) = (1, 1);
                self.spend(layout.width.div_ceil(8) * layout.height)?;
                Samples::Raw(fax::decode(
                    &data,
                    &fax::Params {
                        k: number("K").unwrap_or(0),
                        width: layout.width as u32,
                        height: layout.height as u32,
                        align: is_set("EncodedByteAlign"),
                        black_is_1: is_set("BlackIs1"),
                    },
                ))
            }
            Decoded::Image {
                format: ImageFormat::Jbig2,
                data,
                params,
            } => {
                let globals = params.get("JBIG2Globals");
                let globals = globals.and_then(|globals| self.document.resolve(globals).ok());
                let globals = globals.and_then(|globals| {
                    let stream = globals.as_stream()?;
                    self.document.decode_data(stream, *self.budget, 0).ok()
                });
                let page = jbig2::decode(&globals.unwrap_or_default(), &data, *self.budget)
                    .ok_or(Unsupported("damaged picture"))?;
                self.spend(page.data.len())?;
                (layout.width, layout.height) = (page.width, page.height);
                (layout.components, layout.bits) = (1, 1);
                // Ones are black.
                Samples::Raw(page.data.iter().map(|byte| !byte).collect())
            }
            Decoded::Image { .. } => return Err(Unsupported("JPEG 2000 picture")),
        };
        let own = match layout.components {
            1 => ColorSpace::Gray,
            3 => ColorSpace::Rgb,
            _ => ColorSpace::Cmyk,
        };
        let space = space.filter(|space| space.components() == layout.components);
        let space = space.unwrap_or(own);
        let mut bitmap = self.convert(&samples, &layout, &space, &range, key_of(&mask))?;
        drop(samples);
        if stencil {
            // Samples of 0 are painted.
            for pixel in bitmap.pixels.as_chunks_mut::<4>().0 {
                pixel[3] = pixel[3].min(255 - pixel[0]);
            }
            return Ok(Loaded::Stencil(bitmap));
        }
        if let Object::Stream(stream) = &mask {
            let is_soft = self.get(&stream.dict, "ImageMask") != Object::Bool(true);
            // A mask has no masks of its own.
            let mut dict = stream.dict.clone();
            dict.entries
                .retain(|(key, _)| key != b"SMask" && key != b"Mask");
            let document = self.document;
            let decode = |limit| document.decode_at(stream, limit, 0);
            let mask = match self.load(&dict, &decode, true) {
                Ok(Loaded::Bitmap(mask) | Loaded::Stencil(mask)) => mask,
                _ => return Ok(Loaded::Bitmap(bitmap)),
            };
            bitmap = self.apply_mask(bitmap, &mask, if is_soft { 0 } else { 3 })?;
            let matte = self.get(&stream.dict, "Matte");
            let matte = matte.as_array().unwrap_or_default().iter();
            let matte: Vec<f64> = matte.filter_map(Object::as_number).collect();
            if is_soft && matte.len() == space.components() {
                bitmap.unmix(bytes(space.rgb(&matte)));
            }
        }
        Ok(Loaded::Bitmap(bitmap))
    }

    fn spend(&mut self, bytes: usize) -> Result<(), Unsupported> {
        let left = self.budget.checked_sub(bytes);
        *self.budget = left.ok_or(Unsupported("very large picture"))?;
        Ok(())
    }

    fn convert(
        &mut self,
        samples: &Samples,
        layout: &Layout,
        space: &ColorSpace,
        range: &[[f64; 2]],
        key: Option<Vec<[u32; 2]>>,
    ) -> Result<Bitmap, Unsupported> {
        let &Layout { width, height, .. } = layout;
        let total = width.saturating_mul(height);
        if total == 0 || total > MAX_SOURCE_PIXELS {
            return Err(Unsupported("very large picture"));
        }
        let mut by = 1;
        while width.div_ceil(by) * height.div_ceil(by) > self.max_pixels.max(1) {
            by += 1;
        }
        let (out_width, out_height) = (width.div_ceil(by), height.div_ceil(by));
        self.spend(out_width * out_height * 4)?;
        let mut pixels = vec![0; out_width * out_height * 4];
        let converter = Converter::new(layout, space, range, key);
        let stride = (width * layout.components * layout.bits).div_ceil(8);
        let mut buffer = Vec::new();
        let mut line = vec![0; if by > 1 { width * 4 } else { 0 }];
        let mut sums = vec![[0u32; 5]; if by > 1 { out_width } else { 0 }];
        for (index, out) in pixels.chunks_exact_mut(out_width * 4).enumerate() {
            let rows = (index * by..(index + 1) * by).take_while(|y| *y < height);
            sums.fill([0; 5]);
            for y in rows {
                let row = match samples {
                    Samples::Jpeg(jpeg) => {
                        jpeg.row(y, &mut buffer);
                        &buffer
                    }
                    Samples::Raw(data) => {
                        let row = data.get(y * stride..).unwrap_or_default();
                        if row.is_empty() {
                            // The data ends early; the rest stays clear.
                            continue;
                        }
                        if row.len() < stride {
                            buffer.clear();
                            buffer.extend_from_slice(row);
                            buffer.resize(stride, 0);
                            buffer.as_slice()
                        } else {
                            &row[..stride]
                        }
                    }
                };
                if by == 1 {
                    converter.row(row, out);
                    continue;
                }
                converter.row(row, &mut line);
                for (sum, part) in sums.iter_mut().zip(line.chunks(by * 4)) {
                    for &[r, g, b, a] in part.as_chunks::<4>().0 {
                        let alpha = u32::from(a);
                        for (sum, value) in sum.iter_mut().zip([r, g, b]) {
                            *sum += u32::from(value) * alpha / 255;
                        }
                        sum[3] += alpha;
                        sum[4] += 1;
                    }
                }
            }
            for (out, sum) in out.as_chunks_mut::<4>().0.iter_mut().zip(&sums) {
                if sum[3] > 0 {
                    let color = |i: usize| (sum[i] * 255 / sum[3]).min(255) as u8;
                    *out = [color(0), color(1), color(2), (sum[3] / sum[4]) as u8];
                }
            }
        }
        Ok(Bitmap {
            width: out_width,
            height: out_height,
            pixels,
        })
    }

    /// Takes the alpha of a picture from one channel of another, at the finer
    /// of the two sizes.
    fn apply_mask(
        &mut self,
        bitmap: Bitmap,
        mask: &Bitmap,
        channel: usize,
    ) -> Result<Bitmap, Unsupported> {
        let mut size = (bitmap.width.max(mask.width), bitmap.height.max(mask.height));
        if size.0 * size.1 > self.max_pixels {
            size = (bitmap.width, bitmap.height);
        }
        let (width, height) = size;
        let mut out = if size == (bitmap.width, bitmap.height) {
            bitmap
        } else {
            self.spend(width * height * 4)?;
            let mut pixels = Vec::with_capacity(width * height * 4);
            for y in 0..height {
                let row = &bitmap.pixels[y * bitmap.height / height * bitmap.width * 4..];
                for x in 0..width {
                    let at = x * bitmap.width / width * 4;
                    pixels.extend_from_slice(&row[at..at + 4]);
                }
            }
            Bitmap {
                width,
                height,
                pixels,
            }
        };
        for (y, row) in out.pixels.chunks_exact_mut(width * 4).enumerate() {
            let from = &mask.pixels[y * mask.height / height * mask.width * 4..];
            for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                pixel[3] = pixel[3].min(from[x * mask.width / width * 4 + channel]);
            }
        }
        Ok(out)
    }
}

/// `/Mask` as an array: pixels with samples in these ranges are clear.
fn key_of(mask: &Object) -> Option<Vec<[u32; 2]>> {
    let values = mask.as_array()?.iter();
    let values: Option<Vec<u32>> = values
        .map(|value| u32::try_from(value.as_int()?).ok())
        .collect();
    Some(values?.as_chunks().0.to_vec()).filter(|key: &Vec<_>| !key.is_empty())
}

/// Turns rows of samples into RGBA.
struct Converter<'a> {
    components: usize,
    bits: usize,
    kind: Kind<'a>,
}

enum Kind<'a> {
    Rgb,
    /// The colour of each value of the only component.
    Table(Vec<[u8; 4]>),
    General {
        space: &'a ColorSpace,
        decode: Vec<[f64; 2]>,
        key: Option<Vec<[u32; 2]>>,
    },
}

fn bytes(rgb: [f64; 3]) -> [u8; 3] {
    rgb.map(|v| (v * 255.0 + 0.5) as u8)
}

impl<'a> Converter<'a> {
    fn new(
        layout: &Layout,
        space: &'a ColorSpace,
        range: &[[f64; 2]],
        key: Option<Vec<[u32; 2]>>,
    ) -> Self {
        // Of 16 bits the lower 8 cannot be seen.
        let bits = layout.bits.min(8);
        let highest = ((1u32 << bits) - 1) as f64;
        let default = space.default_decode(bits as u32);
        let decode = if range.len() >= default.len() {
            range[..default.len()].to_vec()
        } else {
            default.clone()
        };
        let key = key.filter(|key| key.len() >= layout.components);
        let plain = decode == default && key.is_none() && layout.bits == 8;
        let kind = match space {
            ColorSpace::Rgb if plain => Kind::Rgb,
            _ if layout.components == 1 => {
                let [low, high] = decode[0];
                let color = |value: u32| {
                    let at = low + f64::from(value) / highest * (high - low);
                    let [r, g, b] = bytes(space.rgb(&[at]));
                    let clear = key
                        .as_ref()
                        .is_some_and(|key| (key[0][0]..=key[0][1]).contains(&value));
                    [r, g, b, if clear { 0 } else { 255 }]
                };
                Kind::Table((0..1 << bits).map(color).collect())
            }
            _ => Kind::General { space, decode, key },
        };
        Self {
            components: layout.components,
            bits: layout.bits,
            kind,
        }
    }

    fn sample(&self, row: &[u8], index: usize) -> u32 {
        match self.bits {
            8 => row[index].into(),
            16 => row[index * 2].into(),
            bits => {
                let at = index * bits;
                u32::from(row[at / 8]) >> (8 - bits - at % 8) & ((1 << bits) - 1)
            }
        }
    }

    fn row(&self, row: &[u8], out: &mut [u8]) {
        let out = out.as_chunks_mut::<4>().0;
        match &self.kind {
            Kind::Rgb => {
                for (out, &[r, g, b]) in out.iter_mut().zip(row.as_chunks().0) {
                    *out = [r, g, b, 255];
                }
            }
            Kind::Table(colors) => {
                for (x, out) in out.iter_mut().enumerate() {
                    *out = colors[self.sample(row, x) as usize];
                }
            }
            Kind::General { space, decode, key } => {
                let count = self.components;
                let highest = f64::from((1u32 << self.bits.min(8)) - 1);
                let mut last: Vec<u32> = Vec::new();
                let mut values = vec![0; count];
                let mut inks = vec![0.0; count];
                let mut color = [0; 4];
                for (x, out) in out.iter_mut().enumerate() {
                    for (c, value) in values.iter_mut().enumerate() {
                        *value = self.sample(row, x * count + c);
                    }
                    // Neighbours are often the same.
                    if last != values {
                        for ((ink, value), [low, high]) in inks.iter_mut().zip(&values).zip(decode)
                        {
                            *ink = low + f64::from(*value) / highest * (high - low);
                        }
                        let [r, g, b] = bytes(space.rgb(&inks));
                        let clear = key.as_ref().is_some_and(|key| {
                            let mut pairs = values.iter().zip(key);
                            pairs.all(|(value, [low, high])| (low..=high).contains(&value))
                        });
                        color = [r, g, b, if clear { 0 } else { 255 }];
                        last.clone_from(&values);
                    }
                    *out = color;
                }
            }
        }
    }
}

impl Bitmap {
    /// Takes out a colour that the pixels were mixed with by their alpha.
    fn unmix(&mut self, matte: [u8; 3]) {
        for pixel in self.pixels.as_chunks_mut::<4>().0 {
            let alpha = i32::from(pixel[3]);
            if alpha == 0 {
                continue;
            }
            for (value, matte) in pixel.iter_mut().zip(matte.map(i32::from)) {
                let own = matte + (i32::from(*value) - matte) * 255 / alpha;
                *value = own.clamp(0, 255) as u8;
            }
        }
    }

    /// A copy with another colour and the same alpha.
    pub fn painted(&self, [r, g, b]: [u8; 3]) -> Bitmap {
        let from = self.pixels.as_chunks::<4>().0;
        Bitmap {
            pixels: from.iter().flat_map(|p| [r, g, b, p[3]]).collect(),
            ..*self
        }
    }

    /// A smaller copy: each pixel is the mean of `by * by`.
    pub fn shrink(&self, by: usize) -> Bitmap {
        let (width, height) = (self.width.div_ceil(by), self.height.div_ceil(by));
        let mut pixels = Vec::with_capacity(width * height * 4);
        let from = self.pixels.as_chunks::<4>().0;
        for y in 0..height {
            for x in 0..width {
                let mut sum = [0u32; 4];
                let mut count = 0;
                for row in (y * by..((y + 1) * by).min(self.height)).map(|y| y * self.width) {
                    for pixel in &from[row + x * by..row + ((x + 1) * by).min(self.width)] {
                        let alpha = u32::from(pixel[3]);
                        sum[3] += alpha;
                        count += 1;
                        for c in 0..3 {
                            sum[c] += u32::from(pixel[c]) * alpha;
                        }
                    }
                }
                let alpha = sum[3].max(1);
                let color = |c: usize| (sum[c] / alpha) as u8;
                pixels.extend([color(0), color(1), color(2), (sum[3] / count) as u8]);
            }
        }
        Bitmap {
            width,
            height,
            pixels,
        }
    }

    /// The colour at a point, mixed from the four pixels around it. Colours
    /// come multiplied by the alpha.
    pub fn at(&self, x: f64, y: f64) -> [f32; 4] {
        let place = |v: f64, size: usize| {
            let v = (v - 0.5).clamp(0.0, size as f64 - 1.0);
            let low = v as usize;
            (low, (low + 1).min(size - 1), (v - low as f64) as f32)
        };
        let (x0, x1, tx) = place(x, self.width);
        let (y0, y1, ty) = place(y, self.height);
        let from = self.pixels.as_chunks::<4>().0;
        let mut out = [0.0; 4];
        for (x, y, weight) in [
            (x0, y0, (1.0 - tx) * (1.0 - ty)),
            (x1, y0, tx * (1.0 - ty)),
            (x0, y1, (1.0 - tx) * ty),
            (x1, y1, tx * ty),
        ] {
            let pixel = from[y * self.width + x].map(f32::from);
            let alpha = pixel[3] * weight;
            for c in 0..3 {
                out[c] += pixel[c] * alpha / 255.0;
            }
            out[3] += alpha;
        }
        out
    }
}
