//! Stream filters (PDF 32000-1, 7.4).
//!
//! Damaged data gives what could be decoded before the damage; other readers
//! do the same, and it saves most of a cut-off file.

use miniz_oxide::inflate::TINFLStatus;
use miniz_oxide::inflate::core::{DecompressorOxide, decompress, inflate_flags};

use crate::Error;
use crate::object::Dict;
use crate::parse::{hex_value, is_space};

const MAX_FILTERS: usize = 16;
const TOO_LARGE: Error = Error::LimitExceeded("a stream is too large when decoded");

/// Image formats that are left encoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageFormat {
    /// `DCTDecode`: a JPEG file.
    Jpeg,
    /// `JPXDecode`: a JPEG 2000 file.
    Jpeg2000,
    /// `CCITTFaxDecode`: fax group 3 or 4.
    CcittFax,
    /// `JBIG2Decode`: JBIG2 segments without a file header.
    Jbig2,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Decoded {
    Data(Vec<u8>),
    /// Data in an image format that this crate does not decode.
    Image {
        format: ImageFormat,
        data: Vec<u8>,
        /// The filter's `/DecodeParms`.
        params: Dict,
    },
}

/// Runs `filters` in order over `data`. No step may give more than `limit`
/// bytes.
pub fn decode(data: &[u8], filters: Vec<(Vec<u8>, Dict)>, limit: usize) -> Result<Decoded, Error> {
    if filters.len() > MAX_FILTERS {
        return Err(Error::LimitExceeded("a stream has too many filters"));
    }
    if data.len() > limit {
        return Err(TOO_LARGE);
    }
    let mut data = data.to_vec();
    for (name, params) in filters {
        let image = match name.as_slice() {
            b"DCTDecode" | b"DCT" => Some(ImageFormat::Jpeg),
            b"JPXDecode" => Some(ImageFormat::Jpeg2000),
            b"CCITTFaxDecode" | b"CCF" => Some(ImageFormat::CcittFax),
            b"JBIG2Decode" => Some(ImageFormat::Jbig2),
            _ => None,
        };
        if let Some(format) = image {
            return Ok(Decoded::Image {
                format,
                data,
                params,
            });
        }
        data = match name.as_slice() {
            b"FlateDecode" | b"Fl" => predict(flate(&data, limit)?, &params)?,
            b"LZWDecode" | b"LZW" => {
                let early = params.get("EarlyChange").and_then(|v| v.as_int()) != Some(0);
                predict(lzw(&data, early, limit)?, &params)?
            }
            b"ASCIIHexDecode" | b"AHx" => ascii_hex(&data),
            b"ASCII85Decode" | b"A85" => ascii85(&data, limit)?,
            b"RunLengthDecode" | b"RL" => run_length(&data, limit)?,
            b"Crypt" if params.get("Name").is_none_or(|v| v.is_name("Identity")) => data,
            _ => {
                return Err(Error::UnsupportedFilter(
                    String::from_utf8_lossy(&name).into_owned(),
                ));
            }
        };
    }
    Ok(Decoded::Data(data))
}

fn flate(data: &[u8], limit: usize) -> Result<Vec<u8>, Error> {
    if data.is_empty() {
        return Ok(Vec::new());
    }
    let zlib = inflate(data, inflate_flags::TINFL_FLAG_PARSE_ZLIB_HEADER, limit)?;
    match zlib {
        Some(out) => Ok(out),
        // The zlib header may be missing or damaged.
        None => inflate(data, 0, limit)?
            .or(inflate(data.get(2..).unwrap_or_default(), 0, limit)?)
            .ok_or(Error::Damaged("compressed data cannot be read")),
    }
}

/// `None` when the data is damaged from the start.
fn inflate(mut data: &[u8], flags: u32, limit: usize) -> Result<Option<Vec<u8>>, Error> {
    let flags = flags
        | inflate_flags::TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF
        | inflate_flags::TINFL_FLAG_IGNORE_ADLER32;
    let mut state = Box::<DecompressorOxide>::default();
    let mut out = vec![0; data.len().saturating_mul(3).clamp(1024.min(limit), limit)];
    let mut written = 0;
    loop {
        let (status, consumed, produced) = decompress(&mut state, data, &mut out, written, flags);
        data = data.get(consumed..).unwrap_or_default();
        written += produced;
        match status {
            TINFLStatus::Done => break,
            TINFLStatus::HasMoreOutput if out.len() >= limit => return Err(TOO_LARGE),
            TINFLStatus::HasMoreOutput => {
                let size = out.len().saturating_mul(2).min(limit);
                out.resize(size, 0);
            }
            _ if written == 0 => return Ok(None),
            _ => break,
        }
    }
    out.truncate(written);
    Ok(Some(out))
}

fn lzw(data: &[u8], early_change: bool, limit: usize) -> Result<Vec<u8>, Error> {
    const CLEAR: usize = 256;
    const END: usize = 257;
    let early = usize::from(early_change);
    let mut out: Vec<u8> = Vec::new();
    // Every table entry is the previous string plus the byte after it, so it
    // is a range of the output.
    let mut table: Vec<(usize, usize)> = Vec::new();
    let mut previous: Option<(usize, usize)> = None;
    let mut width = 9;
    let mut buffer = 0u32;
    let mut bits = 0;
    for &byte in data {
        buffer = buffer << 8 | u32::from(byte);
        bits += 8;
        if bits < width {
            continue;
        }
        bits -= width;
        let code = (buffer >> bits) as usize & ((1 << width) - 1);
        match code {
            CLEAR => {
                table.clear();
                previous = None;
                width = 9;
                continue;
            }
            END => break,
            _ => {}
        }
        if let Some((start, length)) = previous
            && table.len() + 258 < 4096
        {
            table.push((start, length + 1));
        }
        let start = out.len();
        let length = if code < 256 {
            out.push(code as u8);
            1
        } else {
            let Some(&(from, length)) = table.get(code - 258) else {
                break;
            };
            if out.len() + length > limit {
                return Err(TOO_LARGE);
            }
            for index in from..from + length {
                out.push(out[index]);
            }
            length
        };
        if out.len() > limit {
            return Err(TOO_LARGE);
        }
        previous = Some((start, length));
        width = match table.len() + 258 + early {
            0..512 => 9,
            512..1024 => 10,
            1024..2048 => 11,
            _ => 12,
        };
    }
    Ok(out)
}

fn ascii_hex(data: &[u8]) -> Vec<u8> {
    let digits: Vec<u8> = data
        .iter()
        .take_while(|&&b| b != b'>')
        .filter_map(|&b| hex_value(b))
        .collect();
    digits
        .chunks(2)
        .map(|pair| pair[0] << 4 | pair.get(1).copied().unwrap_or(0))
        .collect()
}

fn ascii85(data: &[u8], limit: usize) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    let mut group = [0u8; 5];
    let mut count = 0;
    let data = data.strip_prefix(b"<~").unwrap_or(data);
    for &byte in data {
        match byte {
            b'z' if count == 0 => out.extend([0; 4]),
            b'!'..=b'u' => {
                group[count] = byte - b'!';
                count += 1;
                if count == 5 {
                    out.extend(ascii85_group(&group));
                    count = 0;
                }
            }
            _ if is_space(byte) => {}
            _ => break,
        }
        if out.len() > limit {
            return Err(TOO_LARGE);
        }
    }
    if count > 1 {
        group[count..].fill(84);
        out.extend(&ascii85_group(&group)[..count - 1]);
    }
    Ok(out)
}

fn ascii85_group(group: &[u8; 5]) -> [u8; 4] {
    let value = group.iter().fold(0u32, |value, &digit| {
        value.wrapping_mul(85).wrapping_add(u32::from(digit))
    });
    value.to_be_bytes()
}

fn run_length(data: &[u8], limit: usize) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    let mut rest = data;
    while let Some((&length, tail)) = rest.split_first() {
        let length = usize::from(length);
        rest = match length {
            0..128 => {
                let (run, tail) = tail.split_at((length + 1).min(tail.len()));
                out.extend_from_slice(run);
                tail
            }
            128 => break,
            _ => {
                let Some((&byte, tail)) = tail.split_first() else {
                    break;
                };
                out.resize(out.len() + 257 - length, byte);
                tail
            }
        };
        if out.len() > limit {
            return Err(TOO_LARGE);
        }
    }
    Ok(out)
}

fn predict(data: Vec<u8>, params: &Dict) -> Result<Vec<u8>, Error> {
    let get = |key: &str, default: i64, max: i64| {
        let value = params.get(key).and_then(|v| v.as_int()).unwrap_or(default);
        (1..=max)
            .contains(&value)
            .then_some(value as usize)
            .ok_or(Error::Damaged("a stream has wrong predictor settings"))
    };
    let predictor = get("Predictor", 1, 15)?;
    if predictor == 1 {
        return Ok(data);
    }
    let colors = get("Colors", 1, 64)?;
    let depth = get("BitsPerComponent", 8, 16)?;
    let columns = get("Columns", 1, 1 << 24)?;
    let row = (colors * depth * columns).div_ceil(8);
    if predictor == 2 {
        Ok(tiff_predictor(data, row, colors, depth))
    } else {
        Ok(png_predictor(&data, row, (colors * depth).div_ceil(8)))
    }
}

fn png_predictor(data: &[u8], row: usize, pixel: usize) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::with_capacity(data.len());
    for line in data.chunks(row + 1) {
        let (kind, line) = (line[0], &line[1..]);
        let start = out.len();
        for (index, &byte) in line.iter().enumerate() {
            let left = if index >= pixel {
                out[start + index - pixel]
            } else {
                0
            };
            let up = if start >= row {
                out[start + index - row]
            } else {
                0
            };
            let corner = if index >= pixel && start >= row {
                out[start + index - row - pixel]
            } else {
                0
            };
            let guess = match kind {
                1 => left,
                2 => up,
                3 => ((u16::from(left) + u16::from(up)) / 2) as u8,
                4 => paeth(left, up, corner),
                _ => 0,
            };
            out.push(byte.wrapping_add(guess));
        }
    }
    out
}

fn paeth(left: u8, up: u8, corner: u8) -> u8 {
    let [a, b, c] = [left, up, corner].map(i16::from);
    let guess = a + b - c;
    let (to_left, to_up, to_corner) = ((guess - a).abs(), (guess - b).abs(), (guess - c).abs());
    if to_left <= to_up && to_left <= to_corner {
        left
    } else if to_up <= to_corner {
        up
    } else {
        corner
    }
}

fn tiff_predictor(mut data: Vec<u8>, row: usize, colors: usize, depth: usize) -> Vec<u8> {
    for line in data.chunks_mut(row) {
        match depth {
            8 => {
                for index in colors..line.len() {
                    line[index] = line[index].wrapping_add(line[index - colors]);
                }
            }
            16 => {
                let step = colors * 2;
                for index in (step..line.len().saturating_sub(1)).step_by(2) {
                    let left = u16::from_be_bytes([line[index - step], line[index - step + 1]]);
                    let value = u16::from_be_bytes([line[index], line[index + 1]]);
                    let sum = value.wrapping_add(left).to_be_bytes();
                    line[index..index + 2].copy_from_slice(&sum);
                }
            }
            1 | 2 | 4 => {
                let mask = (1u8 << depth) - 1;
                let per_byte = 8 / depth;
                let shift = |sample: usize| 8 - depth - sample % per_byte * depth;
                for sample in colors..line.len() * per_byte {
                    let left = sample - colors;
                    let left = line[left / per_byte] >> shift(left) & mask;
                    let byte = &mut line[sample / per_byte];
                    let value = (*byte >> shift(sample)).wrapping_add(left) & mask;
                    *byte = *byte & !(mask << shift(sample)) | value << shift(sample);
                }
            }
            _ => {}
        }
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::Object;
    use proptest::prelude::*;

    fn run(name: &str, params: &[(&str, i64)], data: &[u8]) -> Result<Vec<u8>, Error> {
        let entries = params
            .iter()
            .map(|(key, value)| (key.as_bytes().to_vec(), Object::Int(*value)))
            .collect();
        let filters = vec![(name.as_bytes().to_vec(), Dict { entries })];
        match decode(data, filters, 1 << 20)? {
            Decoded::Data(data) => Ok(data),
            Decoded::Image { .. } => panic!("not an image"),
        }
    }

    fn zlib(data: &[u8]) -> Vec<u8> {
        miniz_oxide::deflate::compress_to_vec_zlib(data, 6)
    }

    #[test]
    fn known_values() {
        // PDF 32000-1, 7.4.4.2, example 1.
        let lzw = [0x80, 0x0B, 0x60, 0x50, 0x22, 0x0C, 0x0C, 0x85, 0x01];
        let plain = [45, 45, 45, 45, 45, 65, 45, 45, 45, 66];
        assert_eq!(run("LZWDecode", &[], &lzw).unwrap(), plain);
        // zlib's own output for "hello".
        let hello = b"\x78\x9c\xcb\x48\xcd\xc9\xc9\x07\x00\x06\x2c\x02\x15";
        assert_eq!(run("FlateDecode", &[], hello).unwrap(), b"hello");
        assert_eq!(run("FlateDecode", &[], &hello[2..]).unwrap(), b"hello");
        assert_eq!(run("AHx", &[], b"48 65\n6C6c 7>zz").unwrap(), b"Hellp");
        assert_eq!(
            run("ASCII85Decode", &[], b"87cUR\nD]i,\"Ebo80~>").unwrap(),
            b"Hello World!"
        );
        assert_eq!(run("A85", &[], b"z87cURDZ~>").unwrap(), b"\0\0\0\0Hello");
        assert_eq!(
            run("RL", &[], &[2, b'a', b'b', b'c', 254, b'x', 128, 9]).unwrap(),
            b"abcxxx"
        );
    }

    #[test]
    fn lzw_code_width_changes() {
        // 1000 literals never repeat a pair often enough to be compressed by
        // this encoder, which only writes literals: the width must still grow
        // because the decoder's table does.
        let data: Vec<u8> = (0..1000u32).map(|n| (n * 7 % 251) as u8).collect();
        for early in [0, 1] {
            let mut bits = String::new();
            let mut next = 258 - 1;
            let mut width = 9;
            bits += &format!("{:09b}", 256);
            for &byte in &data {
                bits += &format!("{byte:0width$b}");
                next += 1;
                width = match next + early {
                    0..512 => 9,
                    512..1024 => 10,
                    1024..2048 => 11,
                    _ => 12,
                };
            }
            bits += &format!("{:0width$b}", 257);
            while !bits.len().is_multiple_of(8) {
                bits.push('0');
            }
            let packed: Vec<u8> = (0..bits.len() / 8)
                .map(|i| u8::from_str_radix(&bits[i * 8..i * 8 + 8], 2).unwrap())
                .collect();
            let out = run("LZW", &[("EarlyChange", early as i64)], &packed).unwrap();
            assert_eq!(out, data);
        }
    }

    #[test]
    fn png_predictors() {
        // Two bytes per pixel, two pixels per row; expected rows worked out by
        // hand from the PNG specification, section 9.
        let coded = [
            0, 10, 20, 30, 40, // none
            1, 1, 2, 3, 4, // sub: 1 2 4 6
            2, 1, 1, 1, 1, // up: 2 3 5 7
            3, 1, 1, 1, 1, // average: 2 2 4 5
            4, 1, 1, 1, 1, // paeth: 3 3 5 6
        ];
        let params = [("Predictor", 15), ("Colors", 2), ("Columns", 2)];
        assert_eq!(
            run("FlateDecode", &params, &zlib(&coded)).unwrap(),
            [
                10, 20, 30, 40, 1, 2, 4, 6, 2, 3, 5, 7, 2, 2, 4, 5, 3, 3, 5, 6
            ]
        );
    }

    #[test]
    fn tiff_predictors() {
        let tiff = |colors, depth, columns, data: &[u8]| {
            let params = [
                ("Predictor", 2),
                ("Colors", colors),
                ("BitsPerComponent", depth),
                ("Columns", columns),
            ];
            run("Fl", &params, &zlib(data)).unwrap()
        };
        assert_eq!(tiff(1, 8, 3, &[1, 2, 3, 255, 2, 1]), [1, 3, 6, 255, 1, 2]);
        assert_eq!(tiff(2, 8, 2, &[1, 2, 3, 4]), [1, 2, 4, 6]);
        assert_eq!(tiff(1, 16, 2, &[0, 255, 0, 1]), [0, 255, 1, 0]);
        assert_eq!(tiff(1, 4, 4, &[0x12, 0x3F]), [0x13, 0x65]);
        assert_eq!(tiff(1, 1, 8, &[0b1000_0100]), [0b1111_1000]);
    }

    #[test]
    fn chains_and_images() {
        let name = |name: &str| (name.as_bytes().to_vec(), Dict::default());
        let decoded = decode(
            b"FFD8FF>",
            vec![name("AHx"), name("DCTDecode"), name("Fl")],
            100,
        );
        assert_eq!(
            decoded,
            Ok(Decoded::Image {
                format: ImageFormat::Jpeg,
                data: vec![0xFF, 0xD8, 0xFF],
                params: Dict::default()
            })
        );
        assert_eq!(
            decode(b"x", vec![name("Nope")], 100),
            Err(Error::UnsupportedFilter("Nope".into()))
        );
    }

    #[test]
    fn output_is_limited() {
        let bomb = zlib(&vec![0; 3 << 20]);
        assert_eq!(run("FlateDecode", &[], &bomb), Err(TOO_LARGE));
        assert_eq!(run("RL", &[], &[129, 0].repeat(10_000)), Err(TOO_LARGE));
        assert_eq!(run("A85", &[], &[b'z'; 300_000]), Err(TOO_LARGE));
    }

    #[test]
    fn cut_off_data_gives_the_first_part() {
        let data: Vec<u8> = (0..20_000u32).map(|n| ((n * n) >> 5) as u8).collect();
        let packed = zlib(&data);
        let out = run("Fl", &[], &packed[..packed.len() / 2]).unwrap();
        assert!(out.len() > 1000 && data.starts_with(&out));
    }

    proptest! {
        #[test]
        fn random_bytes_do_not_panic(
            data in proptest::collection::vec(any::<u8>(), 0..400),
            name in prop::sample::select(vec!["Fl", "LZW", "AHx", "A85", "RL"]),
            predictor in 0..16i64, colors in 0..70i64, depth in 0..18i64, columns in 0..40i64,
        ) {
            let params = [("Predictor", predictor), ("Colors", colors),
                ("BitsPerComponent", depth), ("Columns", columns)];
            let _ = run(name, &params, &data);
            // Reaches the predictors with valid compressed data.
            let _ = run("Fl", &params, &zlib(&data));
        }
    }
}
