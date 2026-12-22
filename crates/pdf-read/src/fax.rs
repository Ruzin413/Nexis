//! CCITT fax pictures: Group 3 (ITU-T T.4) and Group 4 (T.6).
//!
//! A row is kept as the places where its colour changes, starting with white,
//! so that the coding by differences from the row above stays simple.

use std::sync::LazyLock;

/// The codes of runs 0 to 63, and of 64 to 1728 in steps of 64.
const WHITE: &str = "00110101 000111 0111 1000 1011 1100 1110 1111 10011 10100 00111 01000 \
    001000 000011 110100 110101 101010 101011 0100111 0001100 0001000 0010111 0000011 0000100 \
    0101000 0101011 0010011 0100100 0011000 00000010 00000011 00011010 00011011 00010010 \
    00010011 00010100 00010101 00010110 00010111 00101000 00101001 00101010 00101011 00101100 \
    00101101 00000100 00000101 00001010 00001011 01010010 01010011 01010100 01010101 00100100 \
    00100101 01011000 01011001 01011010 01011011 01001010 01001011 00110010 00110011 00110100 \
    11011 10010 010111 0110111 00110110 00110111 01100100 01100101 01101000 01100111 011001100 \
    011001101 011010010 011010011 011010100 011010101 011010110 011010111 011011000 011011001 \
    011011010 011011011 010011000 010011001 010011010 011000 010011011";
const BLACK: &str = "0000110111 010 11 10 011 0011 0010 00011 000101 000100 0000100 0000101 \
    0000111 00000100 00000111 000011000 0000010111 0000011000 0000001000 00001100111 00001101000 \
    00001101100 00000110111 00000101000 00000010111 00000011000 000011001010 000011001011 \
    000011001100 000011001101 000001101000 000001101001 000001101010 000001101011 000011010010 \
    000011010011 000011010100 000011010101 000011010110 000011010111 000001101100 000001101101 \
    000011011010 000011011011 000001010100 000001010101 000001010110 000001010111 000001100100 \
    000001100101 000001010010 000001010011 000000100100 000000110111 000000111000 000000100111 \
    000000101000 000001011000 000001011001 000000101011 000000101100 000001011010 000001100110 \
    000001100111 0000001111 000011001000 000011001001 000001011011 000000110011 000000110100 \
    000000110101 0000001101100 0000001101101 0000001001010 0000001001011 0000001001100 \
    0000001001101 0000001110010 0000001110011 0000001110100 0000001110101 0000001110110 \
    0000001110111 0000001010010 0000001010011 0000001010100 0000001010101 0000001011010 \
    0000001011011 0000001100100 0000001100101";
/// Runs of both colours from 1792 to 2560 in steps of 64.
const LONG: &str = "00000001000 00000001100 00000001101 000000010010 000000010011 000000010100 \
    000000010101 000000010110 000000010111 000000011100 000000011101 000000011110 000000011111";
const LONGEST_CODE: u32 = 13;

/// By the next 13 bits: the run and the length of its code, 0 if there is
/// none.
type Table = Vec<(u16, u8)>;

static TABLES: LazyLock<[Table; 2]> = LazyLock::new(|| [table(WHITE), table(BLACK)]);

fn table(own: &str) -> Table {
    let mut table = vec![(0, 0); 1 << LONGEST_CODE];
    for (index, code) in own.split(' ').chain(LONG.split(' ')).enumerate() {
        let run = if index < 64 { index } else { (index - 63) * 64 };
        let free = LONGEST_CODE - code.len() as u32;
        let start = usize::from_str_radix(code, 2).unwrap_or(0) << free;
        table[start..start + (1 << free)].fill((run as u16, code.len() as u8));
    }
    table
}

pub struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Bits<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }

    /// The next bits, with zeros after the end.
    fn peek(&self, count: u32) -> u32 {
        let byte = |index: usize| u32::from(self.data.get(index).copied().unwrap_or(0));
        let first = self.at / 8;
        let word = (0..4).fold(0, |word, i| word << 8 | byte(first + i));
        word << (self.at % 8) >> (32 - count)
    }

    fn skip(&mut self, count: u32) {
        self.at += count as usize;
    }

    fn is_at_end(&self) -> bool {
        self.at >= self.data.len() * 8
    }

    fn align(&mut self) {
        self.at = self.at.next_multiple_of(8);
    }

    /// The byte after those that were begun.
    pub fn position(&self) -> usize {
        self.at.div_ceil(8)
    }

    /// Skips the mark after the last row, if there is one.
    pub fn end_of_block(&mut self) {
        if self.peek(24) == 0x00_1001 {
            self.skip(24);
        }
    }

    fn run(&mut self, black: bool) -> Option<u32> {
        let mut total = 0u32;
        loop {
            let (run, length) = TABLES[usize::from(black)][self.peek(LONGEST_CODE) as usize];
            if length == 0 || self.is_at_end() {
                return None;
            }
            self.skip(u32::from(length));
            total = total.saturating_add(u32::from(run));
            if run < 64 {
                return Some(total);
            }
        }
    }

    /// Skips the end of a line: eleven or more zeros and a one.
    fn end_of_line(&mut self) -> bool {
        if self.peek(11) != 0 {
            return false;
        }
        let start = self.at;
        self.skip(11);
        while !self.is_at_end() {
            let next = self.peek(1);
            self.skip(1);
            if next == 1 {
                return true;
            }
        }
        self.at = start;
        false
    }

    fn plain_row(&mut self, width: u32) -> Option<Vec<u32>> {
        let (mut at, mut black) = (0u32, false);
        let mut row = Vec::new();
        while at < width {
            at = at.saturating_add(self.run(black)?).min(width);
            change(&mut row, at);
            black = !black;
        }
        Some(row)
    }

    /// Reads a row that is coded by its differences from the one above.
    pub fn row_from(&mut self, above: &[u32], width: u32) -> Option<Vec<u32>> {
        let mut row = Vec::new();
        // The end of what is known of the row, and the colour there.
        let (mut at, mut black) = (-1i64, false);
        let mut next = 0;
        while at < i64::from(width) {
            // The first change above to the right that is to the other colour.
            while next > 0 && i64::from(above[next - 1]) > at {
                next -= 1;
            }
            while next < above.len() && (i64::from(above[next]) <= at || (next % 2 == 1) != black) {
                next += 1;
            }
            let place = |index: usize| above.get(index).copied().unwrap_or(width);
            let code = self.peek(7);
            let (length, shift) = match code {
                0b100_0000.. => (1, 0),
                0b011_0000.. => (3, 1),
                0b010_0000.. => (3, -1),
                0b001_0000.. => {
                    self.skip(3);
                    let start = at.max(0) as u32;
                    let first = start.saturating_add(self.run(black)?).min(width);
                    let second = first.saturating_add(self.run(!black)?).min(width);
                    change(&mut row, first);
                    change(&mut row, second);
                    at = i64::from(second);
                    continue;
                }
                0b000_1000.. => {
                    self.skip(4);
                    at = i64::from(place(next + 1));
                    continue;
                }
                0b000_0110.. => (6, 2),
                0b000_0100.. => (6, -2),
                0b000_0011 => (7, 3),
                0b000_0010 => (7, -3),
                _ => return None,
            };
            if self.is_at_end() {
                return None;
            }
            self.skip(length);
            let to = (i64::from(place(next)) + shift).clamp(at.max(0), i64::from(width));
            change(&mut row, to as u32);
            at = to;
            black = !black;
        }
        // The end of the row is no change.
        while row.last() == Some(&width) {
            row.pop();
        }
        Some(row)
    }
}

/// Notes a change; two at one place are none.
fn change(row: &mut Vec<u32>, at: u32) {
    if row.last() == Some(&at) {
        row.pop();
    } else {
        row.push(at);
    }
}

pub struct Params {
    /// Below 0: Group 4. 0: Group 3 without, above 0 with differences.
    pub k: i64,
    pub width: u32,
    pub height: u32,
    pub align: bool,
    pub black_is_1: bool,
}

/// Decodes to rows of one bit per pixel, each filled up to whole bytes.
pub fn decode(data: &[u8], params: &Params) -> Vec<u8> {
    let width = params.width;
    let stride = (width as usize).div_ceil(8);
    let mut bits = Bits::new(data);
    let mut above: Vec<u32> = Vec::new();
    let mut out = Vec::new();
    for _ in 0..params.height {
        if params.align {
            bits.align();
        }
        let row = if params.k < 0 {
            bits.row_from(&above, width)
        } else {
            let ended = bits.end_of_line();
            let plain = params.k == 0 || bits.peek(1) == 1;
            if params.k > 0 {
                bits.skip(1);
            }
            if ended && bits.peek(12) == 1 {
                break;
            }
            let row = if plain {
                bits.plain_row(width)
            } else {
                bits.row_from(&above, width)
            };
            // After damage the next end of a line is a new start.
            row.or_else(|| {
                while !bits.is_at_end() && bits.peek(12) != 1 {
                    bits.skip(1);
                }
                (!bits.is_at_end()).then(|| above.clone())
            })
        };
        let Some(row) = row else { break };
        let start = out.len();
        out.resize(start + stride, 0);
        draw_row(&mut out[start..], &row, width);
        above = row;
    }
    out.resize(stride * params.height as usize, 0);
    if !params.black_is_1 {
        out.iter_mut().for_each(|byte| *byte = !*byte);
    }
    out
}

/// Sets the bits of the black runs.
pub fn draw_row(out: &mut [u8], row: &[u32], width: u32) {
    for run in row.chunks(2) {
        let end = run.get(1).copied().unwrap_or(width) as usize;
        let mut at = run[0] as usize;
        while at < end {
            if at.is_multiple_of(8) && at + 8 <= end {
                out[at / 8] = 0xff;
                at += 8;
            } else {
                out[at / 8] |= 0x80 >> (at % 8);
                at += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(bits: &str) -> Vec<u8> {
        let bits: Vec<u8> = bits.bytes().filter(|b| *b != b' ').collect();
        let byte = |part: &[u8]| {
            let bits = part.iter().enumerate();
            bits.fold(0, |byte, (i, bit)| byte | (bit - b'0') << (7 - i))
        };
        bits.chunks(8).map(byte).collect()
    }

    fn params(k: i64, width: u32, height: u32) -> Params {
        Params {
            k,
            width,
            height,
            align: false,
            black_is_1: true,
        }
    }

    #[test]
    fn no_code_starts_another() {
        for codes in [WHITE, BLACK] {
            let codes: Vec<&str> = codes.split(' ').chain(LONG.split(' ')).collect();
            assert_eq!(codes.len(), 64 + 27 + 13);
            for (i, a) in codes.iter().enumerate() {
                let clash = codes
                    .iter()
                    .skip(i + 1)
                    .find(|b| a.starts_with(*b) || b.starts_with(a));
                assert_eq!(clash, None, "{a}");
            }
        }
    }

    #[test]
    fn plain_rows() {
        // 4 white, 3 black, 9 white; then 16 black after no white.
        let data = pack("1011 10 10100  00110101 0000010111");
        assert_eq!(
            decode(&data, &params(0, 16, 2)),
            [0b0000_1110, 0, 0xff, 0xff]
        );
        // The same with ends of lines.
        let end = "000000000001";
        let data = pack(&format!(
            "{end} 1011 10 10100 {end} 00110101 0000010111 {end}{end}{end}"
        ));
        assert_eq!(
            decode(&data, &params(0, 16, 3)),
            [0b0000_1110, 0, 0xff, 0xff, 0, 0]
        );
    }

    #[test]
    fn rows_by_differences() {
        // Horizontal 4 white 3 black, then to the end; one to the right at
        // the start and to the left at the end; pass; end of the block.
        let data = pack("001 1011 10 1  011 010 1  0001 1  000000000001000000000001");
        let rows = decode(&data, &params(-1, 16, 4));
        assert_eq!(rows, [0b0000_1110, 0, 0b0000_0100, 0, 0, 0, 0, 0]);
    }

    /// A picture coded by libtiff: a disc, a slanting line and a small box.
    #[test]
    fn rows_of_libtiff() {
        let bytes = |text: &str| -> Vec<u8> {
            let byte = |i| u8::from_str_radix(&text[i..i + 2], 16).unwrap();
            (0..text.len()).step_by(2).map(byte).collect()
        };
        let picture = "000002000000ff01800003ffc043c00ffff033c00ffff008001ffff806001ffff80180\
            0ffff000400ffff0003003ffc0000800ff0000060000000001";
        for (k, coded) in [
            (
                -1,
                "26a0dc8e0c48b365c310830c8ecd9420d97fe191c2d365c4e1971da0c8e5d9770c20c16184d6\
                21c0040040",
            ),
            (
                0,
                "0013506e38300026a2cc6e180013522063bb2001357513f640026aea1470a0026b2715c40013\
                59384718009aba81072001357503bb00135220081e001351661b1d0009a86b8e",
            ),
            (
                1,
                "0019a8371c1800148b365c300033522063bb2001420d97f0019aba851c2800a9b2e2000cd64e\
                11c6002b4191c80066aea0776002861060a003351661b1d000a21c",
            ),
            // With ends of lines at whole bytes.
            (
                1,
                "00019a8371c1800148b365c300019a91031dd90001420d97f0019aba851c2800015365c40001\
                9ac9c238c0015a0c8e40019aba81dd800143083050019a8b30d8e800014438",
            ),
        ] {
            let mut params = params(k, 40, 12);
            params.black_is_1 = false;
            assert_eq!(decode(&bytes(coded), &params), bytes(picture), "{k}");
        }
    }
}
