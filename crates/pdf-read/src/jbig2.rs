//! JBIG2 pictures (ITU-T T.88), as scanners write them into PDF files.

use std::collections::HashMap;
use std::rc::Rc;

use crate::fax;

/// Most pixels that all pictures of a file may have together.
const MAX_PIXELS: usize = 128 << 20;
/// What a symbol costs besides its pixels.
const SYMBOL_COST: usize = 32;
const UNKNOWN: u32 = u32::MAX;

/// One byte per pixel, 1 for black.
#[derive(Clone, Debug, Default, PartialEq)]
struct Bitmap {
    width: usize,
    height: usize,
    pixels: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Combine {
    Or,
    And,
    Xor,
    Xnor,
    Replace,
}

impl Combine {
    fn new(value: u32) -> Self {
        match value {
            0 => Self::Or,
            1 => Self::And,
            2 => Self::Xor,
            3 => Self::Xnor,
            _ => Self::Replace,
        }
    }
}

impl Bitmap {
    fn get(&self, x: i64, y: i64) -> u8 {
        if x < 0 || y < 0 || x >= self.width as i64 || y >= self.height as i64 {
            0
        } else {
            self.pixels[y as usize * self.width + x as usize]
        }
    }

    fn put(&mut self, other: &Bitmap, x: i64, y: i64, how: Combine) {
        let from = x.clamp(0, self.width as i64);
        let to = (x + other.width as i64).clamp(0, self.width as i64);
        if to <= from {
            return;
        }
        for (row, source) in other.pixels.chunks_exact(other.width).enumerate() {
            let y = y + row as i64;
            if y < 0 || y >= self.height as i64 {
                continue;
            }
            let start = y as usize * self.width;
            let below = &mut self.pixels[start + from as usize..start + to as usize];
            let above = &source[(from - x) as usize..];
            for (below, above) in below.iter_mut().zip(above) {
                *below = match how {
                    Combine::Or => *below | above,
                    Combine::And => *below & above,
                    Combine::Xor => *below ^ above,
                    Combine::Xnor => 1 ^ *below ^ above,
                    Combine::Replace => *above,
                };
            }
        }
    }

    /// The columns from `x` on.
    fn columns(&self, x: usize, width: usize) -> Bitmap {
        let rows = self.pixels.chunks_exact(self.width.max(1));
        Bitmap {
            width,
            height: self.height,
            pixels: rows.flat_map(|row| &row[x..x + width]).copied().collect(),
        }
    }
}

// ---------------------------------------------------------------------------
// Arithmetic coding (Annexes A and E)

/// Probability, next state after the likelier and the other symbol, and
/// whether the likelier one changes.
const STATES: [(u16, u8, u8, bool); 47] = [
    (0x5601, 1, 1, true),
    (0x3401, 2, 6, false),
    (0x1801, 3, 9, false),
    (0x0AC1, 4, 12, false),
    (0x0521, 5, 29, false),
    (0x0221, 38, 33, false),
    (0x5601, 7, 6, true),
    (0x5401, 8, 14, false),
    (0x4801, 9, 14, false),
    (0x3801, 10, 14, false),
    (0x3001, 11, 17, false),
    (0x2401, 12, 18, false),
    (0x1C01, 13, 20, false),
    (0x1601, 29, 21, false),
    (0x5601, 15, 14, true),
    (0x5401, 16, 14, false),
    (0x5101, 17, 15, false),
    (0x4801, 18, 16, false),
    (0x3801, 19, 17, false),
    (0x3401, 20, 18, false),
    (0x3001, 21, 19, false),
    (0x2801, 22, 19, false),
    (0x2401, 23, 20, false),
    (0x2201, 24, 21, false),
    (0x1C01, 25, 22, false),
    (0x1801, 26, 23, false),
    (0x1601, 27, 24, false),
    (0x1401, 28, 25, false),
    (0x1201, 29, 26, false),
    (0x1101, 30, 27, false),
    (0x0AC1, 31, 28, false),
    (0x09C1, 32, 29, false),
    (0x08A1, 33, 30, false),
    (0x0521, 34, 31, false),
    (0x0441, 35, 32, false),
    (0x02A1, 36, 33, false),
    (0x0221, 37, 34, false),
    (0x0141, 38, 35, false),
    (0x0111, 39, 36, false),
    (0x0085, 40, 37, false),
    (0x0049, 41, 38, false),
    (0x0025, 42, 39, false),
    (0x0015, 43, 40, false),
    (0x0009, 44, 41, false),
    (0x0005, 45, 42, false),
    (0x0001, 45, 43, false),
    (0x5601, 46, 46, false),
];

/// A context: twice the state, plus the likelier symbol.
type Context = u8;

struct Arithmetic<'a> {
    data: &'a [u8],
    at: usize,
    code: u32,
    interval: u32,
    count: u32,
}

impl<'a> Arithmetic<'a> {
    fn new(data: &'a [u8]) -> Self {
        let mut this = Self {
            data,
            at: 0,
            code: 0,
            interval: 0x8000,
            count: 0,
        };
        this.code = this.byte(0) << 16;
        this.byte_in();
        this.code <<= 7;
        this.count -= 7;
        this
    }

    fn byte(&self, ahead: usize) -> u32 {
        u32::from(self.data.get(self.at + ahead).copied().unwrap_or(0xff))
    }

    fn byte_in(&mut self) {
        let next = self.byte(1);
        if self.byte(0) != 0xff {
            self.at += 1;
            self.code = self.code.wrapping_add(next << 8);
            self.count = 8;
        } else if next > 0x8f {
            self.code = self.code.wrapping_add(0xff00);
            self.count = 8;
        } else {
            self.at += 1;
            self.code = self.code.wrapping_add(next << 9);
            self.count = 7;
        }
    }

    fn bit(&mut self, context: &mut Context) -> u32 {
        let (state, likely) = (*context >> 1, *context & 1);
        let (probability, next, other, switch) = STATES[state as usize];
        let probability = u32::from(probability);
        self.interval -= probability;
        let expected = if self.code >> 16 < probability {
            let expected = self.interval < probability;
            self.interval = probability;
            expected
        } else {
            self.code -= probability << 16;
            if self.interval & 0x8000 != 0 {
                return likely.into();
            }
            self.interval >= probability
        };
        let result = if expected { likely } else { 1 - likely };
        *context = if expected {
            next << 1 | likely
        } else {
            other << 1 | (likely ^ u8::from(switch))
        };
        while self.interval & 0x8000 == 0 {
            if self.count == 0 {
                self.byte_in();
            }
            self.interval <<= 1;
            self.code <<= 1;
            self.count -= 1;
        }
        result.into()
    }

    /// A number, or `None` for "out of band".
    fn number(&mut self, contexts: &mut Numbers) -> Option<i64> {
        let mut previous = 1usize;
        let mut bit = || {
            let bit = self.bit(&mut contexts.0[previous]) as usize;
            previous = if previous < 256 {
                previous << 1 | bit
            } else {
                (previous << 1 | bit) & 511 | 256
            };
            bit as i64
        };
        let negative = bit() == 1;
        let ranges = [(2, 0), (4, 4), (6, 20), (8, 84), (12, 340), (32, 4436)];
        let mut range = 0;
        while range < 5 && bit() == 1 {
            range += 1;
        }
        let (bits, start) = ranges[range];
        let value = start + (0..bits).fold(0, |value, _| value << 1 | bit());
        match (negative, value) {
            (false, value) => Some(value),
            (true, 0) => None,
            (true, value) => Some(-value),
        }
    }

    fn symbol(&mut self, contexts: &mut [Context], length: u32) -> usize {
        let mut previous = 1usize;
        for _ in 0..length {
            previous = previous << 1 | self.bit(&mut contexts[previous]) as usize;
        }
        previous - (1 << length)
    }
}

/// The contexts of one kind of number.
struct Numbers([Context; 512]);

impl Default for Numbers {
    fn default() -> Self {
        Self([0; 512])
    }
}

// ---------------------------------------------------------------------------
// Huffman coding (Annex B)

#[derive(Clone, Copy, Debug)]
enum Range {
    /// Counts up from a start by this many bits.
    Up(i64, u32),
    /// Counts down by 32 bits.
    Down(i64),
    OutOfBand,
}

/// The ranges in the order of their codes.
#[derive(Clone, Debug)]
struct Table {
    /// For each length of a code: the first code, and where its range is.
    lengths: Vec<(u64, usize, usize)>,
    ranges: Vec<Range>,
}

impl Table {
    /// From the length of each code. A length of 0 is no code.
    fn new(lines: &[(u32, Range)]) -> Self {
        let longest = lines.iter().map(|line| line.0).max().unwrap_or(0);
        let mut ranges = Vec::new();
        let mut lengths = vec![(0, 0, 0)];
        let mut code = 0u64;
        for length in 1..=longest {
            code <<= 1;
            let start = ranges.len();
            let own = lines.iter().filter(|line| line.0 == length);
            ranges.extend(own.map(|line| line.1));
            let count = ranges.len() - start;
            lengths.push((code, start, count));
            code = code.wrapping_add(count as u64);
        }
        Self { lengths, ranges }
    }

    fn standard(number: usize) -> Self {
        let (lines, low, high, out) = STANDARD[number - 1];
        let mut all: Vec<(u32, Range)> = lines
            .iter()
            .map(|&(length, bits, start)| (length, Range::Up(start, bits)))
            .collect();
        all.extend(low.map(|(length, start)| (length, Range::Down(start))));
        all.extend(high.map(|(length, start)| (length, Range::Up(start, 32))));
        all.extend(out.map(|length| (length, Range::OutOfBand)));
        Self::new(&all)
    }
}

/// Lines of code length, bits and start; then the ranges without an end at
/// the bottom and at the top, and the length of "out of band".
type Standard = (
    &'static [(u32, u32, i64)],
    Option<(u32, i64)>,
    Option<(u32, i64)>,
    Option<u32>,
);

#[rustfmt::skip]
const STANDARD: [Standard; 15] = [
    (&[(1, 4, 0), (2, 8, 16), (3, 16, 272)], None, Some((3, 65808)), None),
    (&[(1, 0, 0), (2, 0, 1), (3, 0, 2), (4, 3, 3), (5, 6, 11)], None, Some((6, 75)), Some(6)),
    (&[(8, 8, -256), (1, 0, 0), (2, 0, 1), (3, 0, 2), (4, 3, 3), (5, 6, 11)],
        Some((8, -257)), Some((7, 75)), Some(6)),
    (&[(1, 0, 1), (2, 0, 2), (3, 0, 3), (4, 3, 4), (5, 6, 12)], None, Some((5, 76)), None),
    (&[(7, 8, -255), (1, 0, 1), (2, 0, 2), (3, 0, 3), (4, 3, 4), (5, 6, 12)],
        Some((7, -256)), Some((6, 76)), None),
    (&[(5, 10, -2048), (4, 9, -1024), (4, 8, -512), (4, 7, -256), (5, 6, -128), (5, 5, -64),
        (4, 5, -32), (2, 7, 0), (3, 7, 128), (3, 8, 256), (4, 9, 512), (4, 10, 1024)],
        Some((6, -2049)), Some((6, 2048)), None),
    (&[(4, 9, -1024), (3, 8, -512), (4, 7, -256), (5, 6, -128), (5, 5, -64), (4, 5, -32),
        (4, 5, 0), (5, 5, 32), (5, 6, 64), (4, 7, 128), (3, 8, 256), (3, 9, 512), (3, 10, 1024)],
        Some((5, -1025)), Some((5, 2048)), None),
    (&[(8, 3, -15), (9, 1, -7), (8, 1, -5), (9, 0, -3), (7, 0, -2), (4, 0, -1), (2, 1, 0),
        (5, 0, 2), (6, 0, 3), (3, 4, 4), (6, 1, 20), (4, 4, 22), (4, 5, 38), (5, 6, 70),
        (5, 7, 134), (6, 7, 262), (7, 8, 390), (6, 10, 646)],
        Some((9, -16)), Some((9, 1670)), Some(2)),
    (&[(8, 4, -31), (9, 2, -15), (8, 2, -11), (9, 1, -7), (7, 1, -5), (4, 1, -3), (3, 1, -1),
        (3, 1, 1), (5, 1, 3), (6, 1, 5), (3, 5, 7), (6, 2, 39), (4, 5, 43), (4, 6, 75),
        (5, 7, 139), (5, 8, 267), (6, 8, 523), (7, 9, 779), (6, 11, 1291)],
        Some((9, -32)), Some((9, 3339)), Some(2)),
    (&[(7, 4, -21), (8, 0, -5), (7, 0, -4), (5, 0, -3), (2, 2, -2), (5, 0, 2), (6, 0, 3),
        (7, 0, 4), (8, 0, 5), (2, 6, 6), (5, 5, 70), (6, 5, 102), (6, 6, 134), (6, 7, 198),
        (6, 8, 326), (6, 9, 582), (6, 10, 1094), (7, 11, 2118)],
        Some((8, -22)), Some((8, 4166)), Some(2)),
    (&[(1, 0, 1), (2, 1, 2), (4, 0, 4), (4, 1, 5), (5, 1, 7), (5, 2, 9), (6, 2, 13), (7, 2, 17),
        (7, 3, 21), (7, 4, 29), (7, 5, 45), (7, 6, 77)], None, Some((7, 141)), None),
    (&[(1, 0, 1), (2, 0, 2), (3, 1, 3), (5, 0, 5), (5, 1, 6), (6, 1, 8), (7, 0, 10), (7, 1, 11),
        (7, 2, 13), (7, 3, 17), (7, 4, 25), (8, 5, 41)], None, Some((8, 73)), None),
    (&[(1, 0, 1), (3, 0, 2), (4, 0, 3), (5, 0, 4), (4, 1, 5), (3, 3, 7), (6, 1, 15), (6, 2, 17),
        (6, 3, 21), (6, 4, 29), (6, 5, 45), (7, 6, 77)], None, Some((7, 141)), None),
    (&[(3, 0, -2), (3, 0, -1), (1, 0, 0), (3, 0, 1), (3, 0, 2)], None, None, None),
    (&[(7, 4, -24), (6, 2, -8), (5, 1, -4), (4, 0, -2), (3, 0, -1), (1, 0, 0), (3, 0, 1),
        (4, 0, 2), (5, 1, 3), (6, 2, 5), (7, 4, 9)], Some((7, -25)), Some((7, 25)), None),
];

/// Reads bits, and whole numbers from the parts of segments.
#[derive(Clone)]
struct Reader<'a> {
    data: &'a [u8],
    /// In bits.
    at: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }

    fn bits(&mut self, count: u32) -> Option<u32> {
        let mut value = 0u64;
        for _ in 0..count {
            let byte = self.data.get(self.at / 8)?;
            value = value << 1 | u64::from(byte >> (7 - self.at % 8) & 1);
            self.at += 1;
        }
        Some(value as u32)
    }

    fn align(&mut self) {
        self.at = self.at.next_multiple_of(8);
    }

    fn signed_byte(&mut self) -> Option<i64> {
        Some(i64::from(self.bits(8)? as u8 as i8))
    }

    fn u32(&mut self) -> Option<u32> {
        self.bits(32)
    }

    /// The data from the next whole byte on.
    fn rest(&self) -> &'a [u8] {
        self.data.get(self.at.div_ceil(8)..).unwrap_or_default()
    }

    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        self.align();
        let part = self.rest().get(..count)?;
        self.at += count * 8;
        Some(part)
    }

    /// The outer `None` is the end of the data, the inner one "out of band".
    fn number(&mut self, table: &Table) -> Option<Option<i64>> {
        let mut code = 0u64;
        for &(first, start, count) in &table.lengths[1..] {
            code = code << 1 | u64::from(self.bits(1)?);
            let index = code.wrapping_sub(first) as usize;
            if code >= first && index < count {
                return Some(match table.ranges[start + index] {
                    Range::Up(low, bits) => Some(low + i64::from(self.bits(bits)?)),
                    Range::Down(high) => Some(high - i64::from(self.bits(32)?)),
                    Range::OutOfBand => None,
                });
            }
        }
        None
    }
}

// ---------------------------------------------------------------------------
// Regions

/// The pixels that say how likely the next one is black, from the lowest bit
/// of the context. The first ones of each template can be moved.
fn template(number: u32, moved: &[(i64, i64)]) -> Vec<(i64, i64)> {
    let at = |index: usize, usual: (i64, i64)| moved.get(index).copied().unwrap_or(usual);
    let row = |y: i64, from: i64, to: i64| (to..=from).rev().map(move |x| (x, y));
    let mut out = Vec::new();
    match number {
        0 => {
            out.extend(row(0, -1, -4));
            out.push(at(0, (3, -1)));
            out.extend(row(-1, 2, -2));
            out.extend([at(1, (-3, -1)), at(2, (2, -2))]);
            out.extend(row(-2, 1, -1));
            out.push(at(3, (-2, -2)));
        }
        1 => {
            out.extend(row(0, -1, -3));
            out.push(at(0, (3, -1)));
            out.extend(row(-1, 2, -2));
            out.extend(row(-2, 2, -1));
        }
        2 => {
            out.extend(row(0, -1, -2));
            out.push(at(0, (2, -1)));
            out.extend(row(-1, 1, -2));
            out.extend(row(-2, 1, -1));
        }
        _ => {
            out.extend(row(0, -1, -4));
            out.push(at(0, (2, -1)));
            out.extend(row(-1, 1, -3));
        }
    }
    out
}

struct Generic {
    width: usize,
    height: usize,
    template: u32,
    /// Rows may be marked as the same as the one before.
    typical: bool,
    moved: Vec<(i64, i64)>,
}

impl Generic {
    fn contexts(template: u32) -> Vec<Context> {
        vec![0; 1 << [16, 13, 10, 10][template as usize & 3]]
    }

    fn decode(
        &self,
        coder: &mut Arithmetic,
        contexts: &mut [Context],
        skip: Option<&Bitmap>,
    ) -> Bitmap {
        let (width, height) = (self.width, self.height);
        let mut pixels = vec![0u8; width * height];
        let places = template(self.template, &self.moved);
        // Most bits of a context are those of the one before, moved by one.
        let is_new = |bit: usize| {
            let (x, y) = places[bit];
            bit == 0 || places[bit - 1] != (x + 1, y)
        };
        let new: Vec<usize> = (0..places.len()).filter(|bit| is_new(*bit)).collect();
        let kept = new
            .iter()
            .fold((1 << places.len()) - 1, |kept, bit| kept & !(1 << bit));
        let mut same = false;
        for y in 0..height {
            if self.typical {
                let context = [0x9B25, 0x0795, 0x00E5, 0x0195][self.template as usize & 3];
                same ^= coder.bit(&mut contexts[context]) == 1;
                if same {
                    if y > 0 {
                        pixels.copy_within((y - 1) * width..y * width, y * width);
                    }
                    continue;
                }
            }
            let (above, own) = pixels.split_at_mut(y * width);
            let own = &mut own[..width];
            let get = |own: &[u8], x: i64, dy: i64| -> usize {
                let row = match dy {
                    0 => own,
                    _ => match (y as i64 + dy).try_into() {
                        Ok(row) => &above[usize::saturating_mul(row, width)..][..width],
                        Err(_) => return 0,
                    },
                };
                let pixel = usize::try_from(x).ok().and_then(|x| row.get(x));
                pixel.copied().unwrap_or(0).into()
            };
            // As it would be one pixel before the first.
            let mut context = 0;
            for (bit, &(dx, dy)) in places.iter().enumerate() {
                context |= get(own, dx - 1, dy) << bit;
            }
            for x in 0..width {
                context = context << 1 & kept;
                for &bit in &new {
                    let (dx, dy) = places[bit];
                    context |= get(own, x as i64 + dx, dy) << bit;
                }
                if skip.is_none_or(|skip| skip.pixels[y * width + x] == 0) {
                    own[x] = coder.bit(&mut contexts[context]) as u8;
                }
            }
        }
        Bitmap {
            width,
            height,
            pixels,
        }
    }
}

/// Reads rows coded as in fax group 4; also gives the bytes used.
fn decode_mmr(data: &[u8], width: usize, height: usize) -> Option<(Bitmap, usize)> {
    let mut bits = fax::Bits::new(data);
    let mut above = Vec::new();
    let mut pixels = vec![0; width * height];
    for out in pixels.chunks_exact_mut(width.max(1)) {
        above = bits.row_from(&above, width as u32)?;
        for run in above.chunks(2) {
            let end = run.get(1).map_or(width, |end| *end as usize);
            out[run[0] as usize..end].fill(1);
        }
    }
    bits.end_of_block();
    let bitmap = Bitmap {
        width,
        height,
        pixels,
    };
    Some((bitmap, bits.position()))
}

/// Decodes a bitmap by its differences from another one.
struct Refinement<'a> {
    width: usize,
    height: usize,
    template: u32,
    typical: bool,
    moved: &'a [(i64, i64)],
    reference: &'a Bitmap,
    dx: i64,
    dy: i64,
}

impl Refinement<'_> {
    fn contexts(template: u32) -> Vec<Context> {
        vec![0; if template == 0 { 1 << 13 } else { 1 << 10 }]
    }

    fn decode(&self, coder: &mut Arithmetic, contexts: &mut [Context]) -> Bitmap {
        let moved = |index: usize| self.moved.get(index).copied().unwrap_or((-1, -1));
        let (own, other): (&[_], &[_]) = if self.template == 0 {
            (
                &[(-1, 0), (1, -1), (0, -1), moved(0)],
                &[
                    (1, 1),
                    (0, 1),
                    (-1, 1),
                    (1, 0),
                    (0, 0),
                    (-1, 0),
                    (1, -1),
                    (0, -1),
                    moved(1),
                ],
            )
        } else {
            (
                &[(-1, 0), (1, -1), (0, -1), (-1, -1)],
                &[(1, 1), (0, 1), (1, 0), (0, 0), (-1, 0), (0, -1)],
            )
        };
        let mut out = Bitmap {
            width: self.width,
            height: self.height,
            pixels: vec![0; self.width * self.height],
        };
        let mut typical = false;
        for y in 0..self.height as i64 {
            if self.typical {
                let context = if self.template == 0 { 0x100 } else { 0x80 };
                typical ^= coder.bit(&mut contexts[context]) == 1;
            }
            for x in 0..self.width as i64 {
                let reference = |dx, dy| self.reference.get(x - self.dx + dx, y - self.dy + dy);
                let index = y as usize * self.width + x as usize;
                if typical {
                    let middle = reference(0, 0);
                    let around = (-1..=1).flat_map(|dy| (-1..=1).map(move |dx| (dx, dy)));
                    if around
                        .into_iter()
                        .all(|(dx, dy)| reference(dx, dy) == middle)
                    {
                        out.pixels[index] = middle;
                        continue;
                    }
                }
                let mut context = 0;
                for (bit, &(dx, dy)) in own.iter().enumerate() {
                    context |= usize::from(out.get(x + dx, y + dy)) << bit;
                }
                for (bit, &(dx, dy)) in other.iter().enumerate() {
                    context |= usize::from(reference(dx, dy)) << (bit + 4);
                }
                out.pixels[index] = coder.bit(&mut contexts[context]) as u8;
            }
        }
        out
    }
}

enum Coder<'a> {
    Arithmetic(Arithmetic<'a>),
    Huffman(Reader<'a>),
}

impl Coder<'_> {
    /// The outer `None` is damage, the inner one "out of band".
    fn number(&mut self, contexts: &mut Numbers, table: &Table) -> Option<Option<i64>> {
        match self {
            Self::Arithmetic(coder) => Some(coder.number(contexts)),
            Self::Huffman(reader) => reader.number(table),
        }
    }

    /// Decodes a refinement; with Huffman codes it is a part of its own.
    fn refine(
        &mut self,
        refinement: &Refinement,
        contexts: &mut [Context],
        size: &Table,
    ) -> Option<Bitmap> {
        Some(match self {
            Self::Arithmetic(coder) => refinement.decode(coder, contexts),
            Self::Huffman(reader) => {
                let size = reader.number(size)??;
                let data = reader.take(size.try_into().ok()?)?;
                refinement.decode(&mut Arithmetic::new(data), contexts)
            }
        })
    }
}

#[derive(Default)]
struct TextContexts {
    strip: Numbers,
    first: Numbers,
    next: Numbers,
    within: Numbers,
    refined: Numbers,
    more_width: Numbers,
    more_height: Numbers,
    x: Numbers,
    y: Numbers,
    symbol: Vec<Context>,
}

/// The tables of a text region. With arithmetic coding they are not used.
struct TextTables {
    first: Rc<Table>,
    next: Rc<Table>,
    strip: Rc<Table>,
    more_width: Rc<Table>,
    more_height: Rc<Table>,
    x: Rc<Table>,
    y: Rc<Table>,
    size: Rc<Table>,
    symbol: Rc<Table>,
}

struct Text<'a> {
    width: usize,
    height: usize,
    symbols: &'a [Rc<Bitmap>],
    symbol_bits: u32,
    count: u32,
    strip_bits: u32,
    /// Whether the reference corner is at the right, and at the bottom.
    corner: (bool, bool),
    transposed: bool,
    combine: Combine,
    black: bool,
    offset: i64,
    refine: bool,
    template: u32,
    moved: &'a [(i64, i64)],
    tables: &'a TextTables,
}

/// The number of bits that tell `count` things apart.
fn bits_for(count: usize) -> u32 {
    count.next_power_of_two().trailing_zeros()
}

struct Budget(usize);

impl Budget {
    fn spend(&mut self, width: usize, height: usize) -> Option<()> {
        let pixels = width.checked_mul(height)?.checked_add(SYMBOL_COST)?;
        self.0 = self.0.checked_sub(pixels)?;
        Some(())
    }
}

impl Text<'_> {
    fn decode(
        &self,
        coder: &mut Coder,
        contexts: &mut TextContexts,
        refinement: &mut [Context],
        budget: &mut Budget,
    ) -> Option<Bitmap> {
        budget.spend(self.width, self.height)?;
        let mut out = Bitmap {
            width: self.width,
            height: self.height,
            pixels: vec![self.black.into(); self.width * self.height],
        };
        let tables = self.tables;
        let strip = 1i64 << self.strip_bits;
        let (right, bottom) = self.corner;
        let mut t = -coder.number(&mut contexts.strip, &tables.strip)?? * strip;
        let mut first = 0i64;
        let mut done = 0;
        while done < self.count {
            t += coder.number(&mut contexts.strip, &tables.strip)?? * strip;
            first += coder.number(&mut contexts.first, &tables.first)??;
            let mut s = first;
            loop {
                if done >= self.count {
                    return Some(out);
                }
                let within = match coder {
                    _ if self.strip_bits == 0 => 0,
                    Coder::Arithmetic(coder) => coder.number(&mut contexts.within)?,
                    Coder::Huffman(reader) => reader.bits(self.strip_bits)?.into(),
                };
                let t = t + within;
                let symbol = match coder {
                    Coder::Arithmetic(coder) => {
                        coder.symbol(&mut contexts.symbol, self.symbol_bits)
                    }
                    Coder::Huffman(reader) => reader.number(&tables.symbol)?? as usize,
                };
                let refined = self.refine
                    && match coder {
                        Coder::Arithmetic(coder) => coder.number(&mut contexts.refined)? != 0,
                        Coder::Huffman(reader) => reader.bits(1)? != 0,
                    };
                let mut symbol = self.symbols.get(symbol)?.clone();
                if refined {
                    let mut number =
                        |contexts, table: &Table| coder.number(contexts, table).flatten();
                    let more_width = number(&mut contexts.more_width, &tables.more_width)?;
                    let more_height = number(&mut contexts.more_height, &tables.more_height)?;
                    let x = number(&mut contexts.x, &tables.x)?;
                    let y = number(&mut contexts.y, &tables.y)?;
                    let width = (symbol.width as i64 + more_width).try_into().ok()?;
                    let height = (symbol.height as i64 + more_height).try_into().ok()?;
                    budget.spend(width, height)?;
                    let refine = Refinement {
                        width,
                        height,
                        template: self.template,
                        typical: false,
                        moved: self.moved,
                        reference: &symbol,
                        dx: (more_width >> 1) + x,
                        dy: (more_height >> 1) + y,
                    };
                    symbol = Rc::new(coder.refine(&refine, refinement, &tables.size)?);
                }
                budget.spend(symbol.width, symbol.height)?;
                let (width, height) = (symbol.width as i64, symbol.height as i64);
                let (along, before) = if self.transposed {
                    (height - 1, bottom)
                } else {
                    (width - 1, right)
                };
                if before {
                    s += along;
                }
                let (x, y) = if self.transposed { (t, s) } else { (s, t) };
                let x = if right { x - width + 1 } else { x };
                let y = if bottom { y - height + 1 } else { y };
                out.put(&symbol, x, y, self.combine);
                if !before {
                    s += along;
                }
                done += 1;
                // Also after the last one there is an end of the strip.
                match coder.number(&mut contexts.next, &tables.next)? {
                    Some(gap) => s += gap + self.offset,
                    None => break,
                }
                if s.abs() > 1 << 40 {
                    return None;
                }
            }
        }
        Some(out)
    }
}

// ---------------------------------------------------------------------------
// Segments

struct Header {
    number: u32,
    kind: u32,
    refers: Vec<u32>,
    length: u32,
}

/// The contexts that a symbol dictionary leaves to the next one.
#[derive(Clone)]
struct Kept {
    generic: Vec<Context>,
    refinement: Vec<Context>,
}

enum Segment {
    Symbols(Vec<Rc<Bitmap>>, Option<Kept>),
    Patterns(Vec<Bitmap>),
    Region(Bitmap),
    Table(Rc<Table>),
}

struct Region {
    width: usize,
    height: usize,
    x: i64,
    y: i64,
    combine: Combine,
}

struct Decoder {
    segments: HashMap<u32, Segment>,
    page: Option<Bitmap>,
    /// Whether the page grows with its stripes, and its last known row.
    grows: bool,
    end: usize,
    black: bool,
    budget: Budget,
}

/// A page with one bit per pixel, 1 for black.
pub struct Page {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
}

/// Decodes the segments of a PDF stream after those of its globals.
pub fn decode(globals: &[u8], data: &[u8], limit: usize) -> Option<Page> {
    let mut decoder = Decoder::new(limit);
    for data in [globals, data] {
        let mut reader = Reader::new(data);
        while let Some(header) = header(&mut reader) {
            let start = reader.at / 8;
            let length = if header.length == UNKNOWN {
                match unknown_length(&data[start..]) {
                    Some(length) => length,
                    None => break,
                }
            } else {
                header.length as usize
            };
            // The last segment may be cut off.
            let end = start.saturating_add(length).min(data.len());
            let known = decoder.segment(&header, &data[start..end]);
            if header.kind == 49 {
                break;
            }
            if known.is_none() && decoder.page.is_none() && header.kind == 48 {
                return None;
            }
            reader.at = end * 8;
        }
    }
    decoder.finish()
}

fn header(reader: &mut Reader) -> Option<Header> {
    let number = reader.u32()?;
    let flags = reader.bits(8)?;
    let count = match reader.bits(3)? {
        7 => {
            let count = reader.bits(29)? as usize;
            reader.take(count / 8 + 1)?;
            count
        }
        count => {
            reader.bits(5)?;
            count as usize
        }
    };
    let size = match number {
        0..=256 => 8,
        257..=65536 => 16,
        _ => 32,
    };
    if reader.rest().len() < count * (size as usize / 8) {
        return None;
    }
    let refers: Option<Vec<u32>> = (0..count).map(|_| reader.bits(size)).collect();
    reader.bits(if flags & 0x40 != 0 { 32 } else { 8 })?;
    Some(Header {
        number,
        kind: flags & 63,
        refers: refers?,
        length: reader.u32()?,
    })
}

/// The length of a generic region that ends with a mark and its height.
fn unknown_length(data: &[u8]) -> Option<usize> {
    let mark: [u8; 2] = if data.get(17)? & 1 == 1 {
        [0, 0]
    } else {
        [0xff, 0xac]
    };
    let found = data[18..].windows(2).position(|pair| pair == mark)?;
    Some(18 + found + 6)
}

fn moved_pixels(reader: &mut Reader, count: usize) -> Option<Vec<(i64, i64)>> {
    let places: Option<Vec<_>> = (0..count)
        .map(|_| Some((reader.signed_byte()?, reader.signed_byte()?)))
        .collect();
    // Only pixels already known can be used.
    places.filter(|places| places.iter().all(|&(x, y)| y < 0 || y == 0 && x < 0))
}

impl Decoder {
    fn new(limit: usize) -> Self {
        Self {
            segments: HashMap::new(),
            page: None,
            grows: false,
            end: 0,
            black: false,
            budget: Budget(limit.min(MAX_PIXELS)),
        }
    }

    fn finish(self) -> Option<Page> {
        let mut page = self.page?;
        if self.grows && self.end > 0 {
            page.height = page.height.min(self.end);
        }
        let stride = page.width.div_ceil(8);
        let mut data = vec![0; stride * page.height];
        if page.width > 0 {
            let rows = page.pixels.chunks_exact(page.width);
            for (out, row) in data.chunks_exact_mut(stride).zip(rows) {
                for (x, pixel) in row.iter().enumerate() {
                    out[x / 8] |= pixel << (7 - x % 8);
                }
            }
        }
        Some(Page {
            width: page.width,
            height: page.height,
            data,
        })
    }

    fn segment(&mut self, header: &Header, data: &[u8]) -> Option<()> {
        let mut reader = Reader::new(data);
        let segment = match header.kind {
            0 => self.symbols(header, &mut reader)?,
            16 => self.patterns(&mut reader)?,
            53 => Segment::Table(Rc::new(own_table(&mut reader)?)),
            4 | 6 | 7 | 20 | 22 | 23 | 36 | 38 | 39 | 40 | 42 | 43 => {
                let mut region = region(&mut reader)?;
                if header.length == UNKNOWN {
                    let rows = data.last_chunk().map(|rows| u32::from_be_bytes(*rows))?;
                    region.height = region.height.min(rows as usize);
                }
                let bitmap = match header.kind {
                    4..=7 => self.text(header, &region, &mut reader)?,
                    20..=23 => self.halftone(header, &region, &mut reader)?,
                    36..=39 => self.generic(&region, &mut reader)?,
                    _ => self.refinement(header, &region, &mut reader)?,
                };
                if matches!(header.kind, 4 | 20 | 36 | 40) {
                    Segment::Region(bitmap)
                } else {
                    self.show(&bitmap, &region);
                    return Some(());
                }
            }
            48 => return self.start_page(&mut reader),
            50 => {
                self.end = reader.u32()? as usize + 1;
                return self.grow(self.end);
            }
            _ => return Some(()),
        };
        self.segments.insert(header.number, segment);
        Some(())
    }

    fn start_page(&mut self, reader: &mut Reader) -> Option<()> {
        let (width, height) = (reader.u32()? as usize, reader.u32()?);
        reader.take(8)?;
        let flags = reader.bits(8)?;
        self.black = flags & 4 != 0;
        self.grows = height == UNKNOWN;
        let height = if self.grows { 0 } else { height as usize };
        self.budget.spend(width, height)?;
        self.page = Some(Bitmap {
            width,
            height,
            pixels: vec![self.black.into(); width * height],
        });
        Some(())
    }

    /// Makes a page whose height is not known yet at least this high.
    fn grow(&mut self, height: usize) -> Option<()> {
        let page = self.page.as_mut()?;
        if self.grows && height > page.height {
            self.budget.spend(page.width, height - page.height)?;
            page.pixels.resize(page.width * height, self.black.into());
            page.height = height;
        }
        Some(())
    }

    fn show(&mut self, bitmap: &Bitmap, region: &Region) {
        let bottom = region.y.saturating_add(bitmap.height as i64);
        let _ = self.grow(usize::try_from(bottom).unwrap_or(0));
        if let Some(page) = &mut self.page
            && bitmap.width > 0
        {
            page.put(bitmap, region.x, region.y, region.combine);
        }
    }

    fn generic(&mut self, region: &Region, reader: &mut Reader) -> Option<Bitmap> {
        let flags = reader.bits(8)?;
        let (width, height) = (region.width, region.height);
        self.budget.spend(width, height)?;
        if flags & 1 != 0 {
            return Some(decode_mmr(reader.rest(), width, height)?.0);
        }
        let template = flags >> 1 & 3;
        let generic = Generic {
            width,
            height,
            template,
            typical: flags & 8 != 0,
            moved: moved_pixels(reader, if template == 0 { 4 } else { 1 })?,
        };
        let mut contexts = Generic::contexts(template);
        Some(generic.decode(&mut Arithmetic::new(reader.rest()), &mut contexts, None))
    }

    fn refinement(
        &mut self,
        header: &Header,
        region: &Region,
        reader: &mut Reader,
    ) -> Option<Bitmap> {
        let flags = reader.bits(8)?;
        let template = flags & 1;
        let moved = moved_reference(reader, template)?;
        let (width, height) = (region.width, region.height);
        self.budget.spend(width, height)?;
        let referred = header
            .refers
            .iter()
            .find_map(|number| match self.segments.get(number) {
                Some(Segment::Region(bitmap)) => Some(bitmap),
                _ => None,
            });
        // Without another region it changes what is on the page.
        let (reference, dx, dy) = match referred {
            Some(bitmap) => (bitmap, 0, 0),
            None => (self.page.as_ref()?, -region.x, -region.y),
        };
        let refinement = Refinement {
            width,
            height,
            template,
            typical: flags & 2 != 0,
            moved: &moved,
            reference,
            dx,
            dy,
        };
        let mut contexts = Refinement::contexts(template);
        Some(refinement.decode(&mut Arithmetic::new(reader.rest()), &mut contexts))
    }

    fn patterns(&mut self, reader: &mut Reader) -> Option<Segment> {
        let flags = reader.bits(8)?;
        let (width, height) = (reader.bits(8)? as usize, reader.bits(8)? as usize);
        let count = (reader.u32()? as usize).checked_add(1)?;
        let whole = count.checked_mul(width)?;
        self.budget.spend(whole, height.checked_mul(2)?)?;
        self.budget.spend(count, SYMBOL_COST)?;
        let bitmap = if flags & 1 != 0 {
            decode_mmr(reader.rest(), whole, height)?.0
        } else {
            let template = flags >> 1 & 3;
            let generic = Generic {
                width: whole,
                height,
                template,
                typical: false,
                moved: vec![(-(width as i64), 0), (-3, -1), (2, -2), (-2, -2)],
            };
            let mut contexts = Generic::contexts(template);
            generic.decode(&mut Arithmetic::new(reader.rest()), &mut contexts, None)
        };
        let part = |index: usize| bitmap.columns(index * width, width);
        Some(Segment::Patterns((0..count).map(part).collect()))
    }

    fn halftone(
        &mut self,
        header: &Header,
        region: &Region,
        reader: &mut Reader,
    ) -> Option<Bitmap> {
        let flags = reader.bits(8)?;
        let (width, height) = (reader.u32()? as usize, reader.u32()? as usize);
        let mut start = || Some(i64::from(reader.u32()? as i32));
        let (x0, y0) = (start()?, start()?);
        let (dx, dy) = (i64::from(reader.bits(16)?), i64::from(reader.bits(16)?));
        let patterns = header
            .refers
            .iter()
            .find_map(|number| match self.segments.get(number) {
                Some(Segment::Patterns(patterns)) => Some(patterns),
                _ => None,
            })?;
        let first = patterns.first()?;
        let planes = bits_for(patterns.len());
        self.budget.spend(region.width, region.height)?;
        self.budget
            .spend(width, height.checked_mul(planes as usize + 1)?)?;
        let place = |column: usize, row: usize| {
            let (column, row) = (column as i64, row as i64);
            (
                (x0 + row * dy + column * dx) >> 8,
                (y0 + row * dx - column * dy) >> 8,
            )
        };
        let grid = || (0..height).flat_map(|row| (0..width).map(move |column| (column, row)));
        let skip = (flags & 8 != 0).then(|| {
            let is_outside = |(column, row)| {
                let (x, y) = place(column, row);
                x + first.width as i64 <= 0
                    || x >= region.width as i64
                    || y + first.height as i64 <= 0
                    || y >= region.height as i64
            };
            Bitmap {
                width,
                height,
                pixels: grid().map(|at| is_outside(at).into()).collect(),
            }
        });
        let template = flags >> 1 & 3;
        let generic = Generic {
            width,
            height,
            template,
            typical: false,
            moved: Vec::new(),
        };
        let mut contexts = Generic::contexts(template);
        let mut data = reader.rest();
        let mut coder = Arithmetic::new(data);
        // The planes from the highest bit on, in Gray code.
        let mut values = vec![0u32; width * height];
        for _ in 0..planes {
            let plane = if flags & 1 != 0 {
                let (plane, used) = decode_mmr(data, width, height)?;
                data = data.get(used..).unwrap_or_default();
                plane
            } else {
                generic.decode(&mut coder, &mut contexts, skip.as_ref())
            };
            for (value, bit) in values.iter_mut().zip(&plane.pixels) {
                *value = *value << 1 | (*value & 1 ^ u32::from(*bit));
            }
        }
        let mut out = Bitmap {
            width: region.width,
            height: region.height,
            pixels: vec![(flags >> 7) as u8; region.width * region.height],
        };
        let combine = Combine::new(flags >> 4 & 7);
        for ((column, row), value) in grid().zip(values) {
            let pattern = patterns.get(value as usize).or(patterns.last())?;
            if pattern.width > 0 {
                let (x, y) = place(column, row);
                self.budget.0 = self.budget.0.checked_sub(pattern.pixels.len() / 16 + 1)?;
                out.put(pattern, x, y, combine);
            }
        }
        Some(out)
    }

    /// The symbols of all dictionaries that a segment refers to.
    fn referred_symbols(&self, header: &Header) -> Vec<Rc<Bitmap>> {
        let mut symbols = Vec::new();
        for number in &header.refers {
            if let Some(Segment::Symbols(own, _)) = self.segments.get(number) {
                symbols.extend(own.iter().cloned());
            }
        }
        symbols
    }

    /// Finds tables by their numbers: standard ones or, in turn, those that
    /// the segment refers to.
    fn tables(&self, header: &Header) -> impl FnMut(Option<usize>) -> Option<Rc<Table>> + use<> {
        let own: Vec<Rc<Table>> = header
            .refers
            .iter()
            .filter_map(|number| match self.segments.get(number) {
                Some(Segment::Table(table)) => Some(table.clone()),
                _ => None,
            })
            .collect();
        let mut own = own.into_iter();
        move |standard| match standard {
            Some(number) => Some(Rc::new(Table::standard(number))),
            None => own.next(),
        }
    }

    fn text(&mut self, header: &Header, region: &Region, reader: &mut Reader) -> Option<Bitmap> {
        let flags = reader.bits(16)?;
        let (huffman, refine) = (flags & 1 != 0, flags & 2 != 0);
        let mut find = self.tables(header);
        let mut select = |value: u32, standard: &[usize]| match value {
            3 => find(None),
            value => find(Some(*standard.get(value as usize)?)),
        };
        let choice = if huffman { reader.bits(16)? } else { 0 };
        let mut tables = TextTables {
            first: select(choice & 3, &[6, 7])?,
            next: select(choice >> 2 & 3, &[8, 9, 10])?,
            strip: select(choice >> 4 & 3, &[11, 12, 13])?,
            more_width: select(choice >> 6 & 3, &[14, 15])?,
            more_height: select(choice >> 8 & 3, &[14, 15])?,
            x: select(choice >> 10 & 3, &[14, 15])?,
            y: select(choice >> 12 & 3, &[14, 15])?,
            size: select((choice >> 14 & 1) * 3, &[1])?,
            symbol: Rc::new(Table::new(&[])),
        };
        let template = flags >> 15 & 1;
        let moved = if refine {
            moved_reference(reader, template)?
        } else {
            Vec::new()
        };
        let count = reader.u32()?;
        let symbols = self.referred_symbols(header);
        let symbol_bits = bits_for(symbols.len());
        if huffman {
            tables.symbol = Rc::new(symbol_codes(reader, symbols.len())?);
        }
        let text = Text {
            width: region.width,
            height: region.height,
            symbols: &symbols,
            symbol_bits,
            count,
            strip_bits: flags >> 2 & 3,
            corner: (flags >> 5 & 1 == 1, flags >> 4 & 1 == 0),
            transposed: flags & 64 != 0,
            combine: Combine::new(flags >> 7 & 3),
            black: flags >> 9 & 1 == 1,
            // Five bits with a sign.
            offset: i64::from((flags >> 10 & 31) as i32)
                - if flags >> 14 & 1 == 1 { 32 } else { 0 },
            refine,
            template,
            moved: &moved,
            tables: &tables,
        };
        let mut contexts = TextContexts {
            symbol: vec![0; 2 << symbol_bits],
            ..TextContexts::default()
        };
        let mut coder = if huffman {
            Coder::Huffman(reader.clone())
        } else {
            Coder::Arithmetic(Arithmetic::new(reader.rest()))
        };
        let mut refinement = Refinement::contexts(template);
        text.decode(&mut coder, &mut contexts, &mut refinement, &mut self.budget)
    }

    fn symbols(&mut self, header: &Header, reader: &mut Reader) -> Option<Segment> {
        let flags = reader.bits(16)?;
        let (huffman, aggregate) = (flags & 1 != 0, flags & 2 != 0);
        let mut find = self.tables(header);
        let mut select = |value: u32, standard: &[usize]| match standard.get(value as usize) {
            Some(number) => find(Some(*number)),
            None => find(None),
        };
        let heights = select(flags >> 2 & 3, &[4, 5])?;
        let widths = select(flags >> 4 & 3, &[2, 3])?;
        let sizes = select(flags >> 6 & 1, &[1])?;
        let instances = select(flags >> 7 & 1, &[1])?;
        let template = flags >> 10 & 3;
        let refine_template = flags >> 12 & 1;
        let moved = if huffman {
            Vec::new()
        } else {
            moved_pixels(reader, if template == 0 { 4 } else { 1 })?
        };
        let refine_moved = if aggregate {
            moved_reference(reader, refine_template)?
        } else {
            Vec::new()
        };
        let exported = reader.u32()? as usize;
        let new = reader.u32()? as usize;
        let mut symbols = self.referred_symbols(header);
        let old = symbols.len();
        let total = old.checked_add(new)?;
        // Each new symbol takes at least this from the budget.
        if new > self.budget.0 / SYMBOL_COST {
            return None;
        }

        let used = header
            .refers
            .iter()
            .rev()
            .find_map(|number| match self.segments.get(number) {
                Some(Segment::Symbols(_, Some(kept))) => Some(kept.clone()),
                _ => None,
            });
        let mut kept = used.filter(|_| flags & 0x100 != 0).unwrap_or(Kept {
            generic: Generic::contexts(template),
            refinement: Refinement::contexts(refine_template),
        });
        // The dictionary before may have had other templates.
        kept.generic.resize(Generic::contexts(template).len(), 0);
        let size = Refinement::contexts(refine_template).len();
        kept.refinement.resize(size, 0);

        let symbol_bits = bits_for(total).max(u32::from(huffman));
        let mut text_contexts = TextContexts {
            symbol: vec![0; 2 << symbol_bits],
            ..TextContexts::default()
        };
        let standard = |number| Rc::new(Table::standard(number));
        let text_tables = TextTables {
            first: standard(6),
            next: standard(8),
            strip: standard(11),
            more_width: standard(15),
            more_height: standard(15),
            x: standard(15),
            y: standard(15),
            size: standard(1),
            symbol: Rc::new(if huffman && aggregate {
                let line = |index| (symbol_bits, Range::Up(index, 0));
                Table::new(&(0..total as i64).map(line).collect::<Vec<_>>())
            } else {
                Table::new(&[])
            }),
        };
        let mut coder = if huffman {
            Coder::Huffman(reader.clone())
        } else {
            Coder::Arithmetic(Arithmetic::new(reader.rest()))
        };
        let (mut heights_seen, mut widths_seen) = (Numbers::default(), Numbers::default());
        let (mut instances_seen, mut runs_seen) = (Numbers::default(), Numbers::default());
        let mut height = 0i64;
        while symbols.len() < total {
            height += coder.number(&mut heights_seen, &heights)??;
            let rows = usize::try_from(height).ok()?;
            let mut width = 0i64;
            // Symbols that follow as one bitmap.
            let mut pending: Vec<usize> = Vec::new();
            self.budget.spend(0, 0)?;
            while let Some(more) = coder.number(&mut widths_seen, &widths)? {
                if symbols.len() + pending.len() >= total {
                    return None;
                }
                width += more;
                let columns = usize::try_from(width).ok()?;
                self.budget.spend(columns, rows)?;
                let symbol = if aggregate {
                    self.aggregate(
                        (columns, rows),
                        &symbols,
                        symbol_bits,
                        (refine_template, &refine_moved),
                        &text_tables,
                        &mut coder,
                        (&mut text_contexts, &mut instances_seen),
                        &mut kept.refinement,
                        &instances,
                    )?
                } else if let Coder::Arithmetic(coder) = &mut coder {
                    let generic = Generic {
                        width: columns,
                        height: rows,
                        template,
                        typical: false,
                        moved: moved.clone(),
                    };
                    generic.decode(coder, &mut kept.generic, None)
                } else {
                    pending.push(columns);
                    continue;
                };
                symbols.push(Rc::new(symbol));
            }
            if let Coder::Huffman(reader) = &mut coder
                && !aggregate
            {
                let whole = pending.iter().sum::<usize>();
                let size = usize::try_from(reader.number(&sizes)??).ok()?;
                let bitmap = if size == 0 {
                    let stride = whole.div_ceil(8);
                    let data = reader.take(stride.checked_mul(rows)?)?;
                    let bit = |x: usize, y: usize| data[y * stride + x / 8] >> (7 - x % 8) & 1;
                    let pixels = (0..rows).flat_map(|y| (0..whole).map(move |x| bit(x, y)));
                    Bitmap {
                        width: whole,
                        height: rows,
                        pixels: pixels.collect(),
                    }
                } else {
                    decode_mmr(reader.take(size)?, whole, rows)?.0
                };
                let mut x = 0;
                for width in pending {
                    symbols.push(Rc::new(bitmap.columns(x, width)));
                    x += width;
                }
            }
        }

        // Runs of symbols that are not given on and that are.
        let mut out = Vec::new();
        let (mut at, mut given) = (0, false);
        while at < total {
            let run = coder.number(&mut runs_seen, &Table::standard(1))??;
            let end = at.checked_add(usize::try_from(run).ok()?)?;
            let run = symbols.get(at..end)?;
            self.budget.spend(0, 0)?;
            if given {
                out.extend(run.iter().cloned());
            }
            (at, given) = (end, !given);
        }
        if out.len() != exported {
            return None;
        }
        Some(Segment::Symbols(out, (flags & 0x200 != 0).then_some(kept)))
    }

    /// A symbol made of others.
    #[expect(clippy::too_many_arguments)]
    fn aggregate(
        &mut self,
        (width, height): (usize, usize),
        symbols: &[Rc<Bitmap>],
        symbol_bits: u32,
        (template, moved): (u32, &[(i64, i64)]),
        tables: &TextTables,
        coder: &mut Coder,
        (contexts, instances_seen): (&mut TextContexts, &mut Numbers),
        refinement: &mut [Context],
        instances: &Table,
    ) -> Option<Bitmap> {
        let count = coder.number(instances_seen, instances)??;
        if count != 1 {
            let text = Text {
                width,
                height,
                symbols,
                symbol_bits,
                count: count.try_into().ok()?,
                strip_bits: 0,
                corner: (false, false),
                transposed: false,
                combine: Combine::Or,
                black: false,
                offset: 0,
                refine: true,
                template,
                moved,
                tables,
            };
            return text.decode(coder, contexts, refinement, &mut self.budget);
        }
        let symbol = match coder {
            Coder::Arithmetic(coder) => coder.symbol(&mut contexts.symbol, symbol_bits),
            Coder::Huffman(reader) => reader.bits(symbol_bits)? as usize,
        };
        let dx = coder.number(&mut contexts.x, &tables.x)??;
        let dy = coder.number(&mut contexts.y, &tables.y)??;
        let refine = Refinement {
            width,
            height,
            template,
            typical: false,
            moved,
            reference: symbols.get(symbol)?,
            dx,
            dy,
        };
        coder.refine(&refine, refinement, &tables.size)
    }
}

fn region(reader: &mut Reader) -> Option<Region> {
    Some(Region {
        width: reader.u32()? as usize,
        height: reader.u32()? as usize,
        x: reader.u32()?.into(),
        y: reader.u32()?.into(),
        combine: Combine::new(reader.bits(8)? & 7),
    })
}

/// The movable pixels of a refinement: one in the new and one in the old
/// bitmap.
fn moved_reference(reader: &mut Reader, template: u32) -> Option<Vec<(i64, i64)>> {
    if template != 0 {
        return Some(Vec::new());
    }
    let mut place = || Some((reader.signed_byte()?, reader.signed_byte()?));
    let (new, old) = (place()?, place()?);
    (new.1 < 0 || new.1 == 0 && new.0 < 0).then(|| vec![new, old])
}

/// A code table segment (B.2).
fn own_table(reader: &mut Reader) -> Option<Table> {
    let flags = reader.bits(8)?;
    let (length_bits, range_bits) = ((flags >> 1 & 7) + 1, (flags >> 4 & 7) + 1);
    let low = i64::from(reader.u32()? as i32);
    let high = i64::from(reader.u32()? as i32);
    let mut lines = Vec::new();
    let mut at = low;
    while at < high {
        let length = reader.bits(length_bits)?;
        let bits = reader.bits(range_bits)?;
        if bits > 32 {
            return None;
        }
        lines.push((length, Range::Up(at, bits)));
        at += 1i64 << bits;
    }
    lines.push((reader.bits(length_bits)?, Range::Down(low - 1)));
    lines.push((reader.bits(length_bits)?, Range::Up(at, 32)));
    if flags & 1 != 0 {
        lines.push((reader.bits(length_bits)?, Range::OutOfBand));
    }
    Some(Table::new(&lines))
}

/// The codes of the symbols of a text region (7.4.3.1.7).
fn symbol_codes(reader: &mut Reader, count: usize) -> Option<Table> {
    let mut lines = Vec::new();
    for run in 0..35 {
        lines.push((reader.bits(4)?, Range::Up(run, 0)));
    }
    let runs = Table::new(&lines);
    let mut lengths: Vec<u32> = Vec::new();
    while lengths.len() < count {
        let (length, repeat) = match reader.number(&runs)?? {
            32 => (*lengths.last()?, reader.bits(2)? + 3),
            33 => (0, reader.bits(3)? + 3),
            34 => (0, reader.bits(7)? + 11),
            length => (length as u32, 1),
        };
        lengths.extend((0..repeat).map(|_| length));
    }
    lengths.truncate(count);
    reader.align();
    let lines = lengths.iter().enumerate();
    let lines = lines.map(|(index, length)| (*length, Range::Up(index as i64, 0)));
    Some(Table::new(&lines.collect::<Vec<_>>()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(text: &str) -> Vec<u8> {
        let digits: Vec<u8> = text.bytes().filter(u8::is_ascii_hexdigit).collect();
        let byte = |pair: &[u8]| u8::from_str_radix(str::from_utf8(pair).unwrap(), 16);
        digits.chunks(2).map(|pair| byte(pair).unwrap()).collect()
    }

    /// The test sequence of Annex H.2.
    #[test]
    fn arithmetic_coding() {
        let coded = hex("84C73BFC E1A14304 02200000 410DBB86 F4317FFF 88FF3747 1ADB6ADF FFAC");
        let plain = hex("00020051 000000C0 0352872A AAAAAAAA 82C02000 FCD79EF6 BF7FED90 4F46A3BF");
        let mut coder = Arithmetic::new(&coded);
        let mut context = 0;
        for (index, byte) in plain.into_iter().enumerate() {
            let got = (0..8).fold(0, |byte, _| byte << 1 | coder.bit(&mut context));
            assert_eq!(got, u32::from(byte), "byte {index}");
        }
    }

    /// The codes of a full table leave nothing over.
    #[test]
    fn standard_tables_are_complete() {
        for (index, (lines, low, high, out)) in STANDARD.iter().enumerate() {
            let lengths = lines.iter().map(|line| line.0);
            let more = [low.map(|low| low.0), high.map(|high| high.0), *out];
            let lengths = lengths.chain(more.into_iter().flatten());
            let sum: f64 = lengths.map(|length| 0.5f64.powi(length as i32)).sum();
            assert_eq!(sum, 1.0, "B.{}", index + 1);
            // And the ranges follow one another.
            for pair in lines
                .windows(2)
                .filter(|pair| pair[0].2 != -256 && pair[0].2 != -255)
            {
                assert_eq!(pair[0].2 + (1 << pair[0].1), pair[1].2, "B.{}", index + 1);
            }
        }
    }

    /// Splits a stand-alone file into what a PDF stream would hold.
    fn embedded(file: &[u8]) -> Vec<u8> {
        let flags = file[8];
        let start = if flags & 2 == 0 { 13 } else { 9 };
        if flags & 1 == 1 {
            return file[start..].to_vec();
        }
        // All headers come before all data.
        let mut reader = Reader::new(file);
        reader.at = start * 8;
        let mut headers = Vec::new();
        loop {
            let from = reader.at / 8;
            let header = header(&mut reader).unwrap();
            headers.push((from..reader.at / 8, header.length as usize));
            if header.kind == 51 {
                break;
            }
        }
        let mut out = Vec::new();
        let mut at = reader.at / 8;
        for (header, length) in headers {
            out.extend(&file[header]);
            out.extend(&file[at..at + length]);
            at += length;
        }
        out
    }

    /// The file of Annex H.1 without its header. The first page uses Huffman
    /// codes and MMR, the second one arithmetic coding, the third refinement.
    const ANNEX_H: &str = "
        000000000001000000001800010000000100000001E9CBF40026AF04BFF0782FE00040000000013000010000
        001300000040000000380000000000000000010000000000020001010000001C00010000000200000002E5CD
        F80079E0841081F08210861079F0008000000003074200020100000031000000250000000800000004000000
        01000C0900100000000501100000000000000000000000000000000C4007087041D000000004270001000000
        2C000000360000002C000000040000000B000126A071CEA7FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF8
        F0000000051001010000002D0104040000000F20D184611845F2F97C8F11C39E45F2F97D42850AAA84622FEE
        EC446222352A0A83B9DCEE77800000000617200501000000570000002000000024000000100000000F000100
        00000800000009000000000000000004000000AAAAAAAA8008008036D5556B5AD40040042EE952D2D2D28AA5
        4A00200223E09524B4928A4A925492D24A292A49400400400000000731000100000000000000083000020000
        001300000040000000380000000000000000010000000000090001020000001B080002FF0000000200000002
        4FE78C200E1DC7CF0111C4B26FFFAC0000000A07400009020000001F00000025000000080000000400000001
        000C08000000058D6E5A124085FFAC0000000B27000200000023000000360000002C000000040000000B0008
        03FFFDFF02FEFEFE04EEED87FBCB2BFFAC0000000C1001020000001C0604040000000F90716B6D99A7AA497D
        F2E5481FDC68BC6E40BBFFAC0000000D17200C020000003E0000002000000024000000100000000F00020000
        00080000000900000000000000000400000087CB821E66A414EB3C4A15FACCD6F3B16F4CEDBFA7BFFFAC0000
        000E310002000000000000000F30000300000013000000250000000800000000000000000100000000001000
        010000000016080002FF00000001000000014FE78D681B142F3FFFAC000000110021100300000020080202FF
        FFFFFFFF00000003000000024FE9D7D590C3B526A7FB6D14983FFFAC00000012072011030000002500000025
        000000080000000000000000008C1200000004A95C8BF4C37D966A28E5768FFFAC0000001331000300000000
        0000001433000000000000";

    #[test]
    fn the_example_of_the_standard() {
        let file = hex(ANNEX_H);
        let rows = |page: Option<Page>| -> Vec<String> {
            let page = page.unwrap();
            let rows = page.data.chunks(page.width.div_ceil(8));
            let row = |row: &[u8]| {
                let bits: String = row.iter().map(|byte| format!("{byte:08b}")).collect();
                bits.replace('0', ".").replace('1', "#")
            };
            rows.map(row).collect()
        };
        let first = rows(decode(&[], &file, 1 << 20));
        assert_eq!((first.len(), first[0].len()), (56, 64));
        assert_eq!(
            first[1..9],
            [
                ".....####....####...####....####....####........................",
                "....#....#.......#..#...#.......#..#....#.......................",
                "....#........#####..#...#...#####..#............................",
                "....#.......#....#..#...#..#....#..#............................",
                "....#....#..#....#..####...#....#..#....#.......................",
                ".....####....#####..#.......#####...####........................",
                "....................#...........................................",
                "....................#...........................................",
            ]
        );
        // A frame around a halftone.
        assert_eq!(first[11], format!("....{}......", "#".repeat(54)));
        let frame = |inside: &str| format!("....##........{inside}........##......");
        assert_eq!(first[14], frame(&".".repeat(34)));
        assert_eq!(first[50], frame("...#...#...##..##..##..##..#######"));
        // The second page shows the same. Both use the first segment.
        let (globals, second, third) = (&file[..35], &file[387..669], &file[669..]);
        assert_eq!(rows(decode(globals, second, 1 << 20)), first);
        // The third one has only the letters, some made of others.
        let letters: Vec<&str> = first[1..9].iter().map(|row| &row[4..44]).collect();
        assert_eq!(rows(decode(&[], third, 1 << 20)), letters);
    }

    /// `JBIG2_FOLDER` holds the test files of SerenityOS, which all show the
    /// same picture, and that one as `bitmap.bmp`.
    #[test]
    #[ignore = "needs files"]
    fn files_of_all_kinds() {
        let folder = std::path::PathBuf::from(std::env::var("JBIG2_FOLDER").unwrap());
        let bmp = std::fs::read(folder.join("bitmap.bmp")).unwrap();
        let number = |at: usize| u32::from_le_bytes(bmp[at..at + 4].try_into().unwrap()) as usize;
        let (start, width, height) = (number(10), number(18), number(22));
        let first_is_black = number(54) & 0xff_ffff == 0;
        let stride = width.div_ceil(32) * 4;
        let mut failed = Vec::new();
        let mut count = 0;
        for entry in std::fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if !name.ends_with(".jbig2") || name == "annex-h.jbig2" {
                continue;
            }
            count += 1;
            let file = std::fs::read(&path).unwrap();
            let Some(page) = decode(&[], &embedded(&file), 1 << 28) else {
                failed.push(format!("{name}: nothing"));
                continue;
            };
            let mut wrong = 0;
            for y in 0..height {
                for x in 0..width {
                    let bit = bmp[start + (height - 1 - y) * stride + x / 8] >> (7 - x % 8) & 1;
                    let black = (bit == 0) == first_is_black;
                    let at = y * page.width.div_ceil(8) + x / 8;
                    let got = page.data.get(at).is_some_and(|b| b >> (7 - x % 8) & 1 == 1);
                    wrong += usize::from(got != black);
                }
            }
            if wrong > 0 || (page.width, page.height) != (width, height) {
                failed.push(format!(
                    "{name}: {}x{}, {wrong} wrong",
                    page.width, page.height
                ));
            }
        }
        failed.sort();
        println!("{count} files");
        assert!(count > 100);
        assert!(
            failed.is_empty(),
            "{} failed:\n{}",
            failed.len(),
            failed.join("\n")
        );
    }
}
