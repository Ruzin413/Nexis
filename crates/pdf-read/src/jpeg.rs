//! Baseline and progressive JPEG decoder (ITU T.81).
//!
//! Most JPEG pictures go to the app as they are. This is for those that need
//! work on their pixels first: masks, CMYK, turning, odd clips.

const MAX_SCANS: usize = 200;

/// The order in which a block's coefficients are stored.
const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Info {
    pub width: usize,
    pub height: usize,
    pub components: usize,
    /// The colour transform by the Adobe marker.
    adobe: Option<u8>,
    /// The components are called R, G and B.
    named_rgb: bool,
}

impl Info {
    /// Whether the colours are stored as luminance and chrominance.
    fn is_transformed(&self, asked: Option<bool>) -> bool {
        match (self.adobe, asked) {
            (Some(transform), _) => transform != 0,
            (None, Some(asked)) => asked,
            (None, None) => self.components == 3 && !self.named_rgb,
        }
    }

    /// Whether a decoder that does not know the PDF file reads the colours in
    /// the same way.
    pub fn is_plain(&self, asked: Option<bool>) -> bool {
        self.components == 1
            || (self.components == 3 && self.is_transformed(asked) == self.is_transformed(None))
    }
}

struct Component {
    id: u8,
    /// Sampling factors.
    h: usize,
    v: usize,
    quantization: usize,
    /// Size in blocks, with those that only fill up the last unit.
    across: usize,
    down: usize,
    /// Samples, `across * 8` a row.
    plane: Vec<u8>,
    /// Coefficients of a progressive file.
    coefficients: Vec<[i16; 64]>,
    dc_table: usize,
    ac_table: usize,
    last_dc: i32,
}

struct Huffman {
    /// Length and value for every 9 bits that start with a short code.
    fast: Vec<(u8, u8)>,
    /// For each length the first code after those of that length, shifted
    /// left to 16 bits, and what to add to a code to get its index.
    ends: [u32; 17],
    offsets: [i32; 17],
    values: Vec<u8>,
}

const FAST: u32 = 9;

impl Huffman {
    fn new(counts: &[u8], values: &[u8]) -> Option<Self> {
        let mut table = Self {
            fast: vec![(0, 0); 1 << FAST],
            ends: [0; 17],
            offsets: [0; 17],
            values: values.to_vec(),
        };
        let (mut code, mut index) = (0u32, 0usize);
        for length in 1..=16u32 {
            let count = usize::from(counts[length as usize - 1]);
            table.offsets[length as usize] = index as i32 - code as i32;
            for _ in 0..count {
                if code >= 1 << length {
                    return None;
                }
                if length <= FAST {
                    let first = (code << (FAST - length)) as usize;
                    let same = 1 << (FAST - length);
                    table.fast[first..first + same].fill((length as u8, values[index]));
                }
                code += 1;
                index += 1;
            }
            table.ends[length as usize] = code << (16 - length);
            code <<= 1;
        }
        Some(table)
    }
}

/// Reads the bits of a scan. After its end come zeros.
struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
    window: u64,
    count: u32,
    /// Bits taken that were not there.
    missing: u32,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8], pos: usize) -> Self {
        Self {
            data,
            pos,
            window: 0,
            count: 0,
            missing: 0,
        }
    }

    fn fill(&mut self) {
        while self.count <= 48 {
            let byte = match (self.data.get(self.pos), self.data.get(self.pos + 1)) {
                (Some(0xFF), Some(0)) => {
                    self.pos += 2;
                    0xFF
                }
                (Some(0xFF), _) | (None, _) => {
                    self.missing = self.missing.saturating_add(8);
                    0
                }
                (Some(&byte), _) => {
                    self.pos += 1;
                    byte
                }
            };
            self.window = self.window << 8 | u64::from(byte);
            self.count += 8;
        }
    }

    /// Nothing is left but the zeros after the end.
    fn is_over(&self) -> bool {
        self.missing > self.count + 64
    }

    fn peek(&mut self, count: u32) -> u32 {
        if self.count < count {
            self.fill();
        }
        (self.window >> (self.count - count)) as u32 & ((1 << count) - 1)
    }

    fn take(&mut self, count: u32) -> u32 {
        let value = self.peek(count);
        self.count -= count;
        value
    }

    fn symbol(&mut self, table: &Huffman) -> Option<u8> {
        let ahead = self.peek(16);
        let (length, value) = table.fast[(ahead >> (16 - FAST)) as usize];
        if length > 0 {
            self.count -= u32::from(length);
            return Some(value);
        }
        let length = (FAST as usize + 1..=16).find(|&length| ahead < table.ends[length])?;
        self.count -= length as u32;
        let index = (ahead >> (16 - length)) as i32 + table.offsets[length];
        table.values.get(usize::try_from(index).ok()?).copied()
    }

    /// A number of `size` bits; those that start with 0 are negative.
    fn number(&mut self, size: u32) -> i32 {
        if size == 0 {
            return 0;
        }
        let value = self.take(size) as i32;
        if value < 1 << (size - 1) {
            value - (1 << size) + 1
        } else {
            value
        }
    }

    /// Goes past the next restart marker, if it is where the bits end.
    fn restart(&mut self) -> bool {
        (self.window, self.count, self.missing) = (0, 0, 0);
        while let Some(rest) = self.data.get(self.pos..).filter(|rest| rest.len() >= 2) {
            match (rest[0], rest[1]) {
                (0xFF, 0xD0..=0xD7) => {
                    self.pos += 2;
                    return true;
                }
                (0xFF, 0 | 0xFF) => self.pos += 1,
                (0xFF, _) => return false,
                _ => self.pos += 1,
            }
        }
        false
    }
}

/// The part of the coefficients a scan has.
#[derive(Clone, Copy)]
struct Band {
    start: usize,
    end: usize,
    /// Bit positions, before and now.
    high: u32,
    low: u32,
}

pub struct Jpeg {
    info: Info,
    components: Vec<Component>,
    transformed: bool,
}

fn word(data: &[u8], at: usize) -> Option<usize> {
    let bytes = data.get(at..at + 2)?;
    Some(usize::from(bytes[0]) << 8 | usize::from(bytes[1]))
}

/// The markers of a file with their segments; `next` moves on.
fn segment<'a>(data: &'a [u8], pos: &mut usize) -> Option<(u8, &'a [u8])> {
    loop {
        // Anything before a marker is skipped.
        let rest = data.get(*pos..)?;
        *pos += rest
            .windows(2)
            .position(|w| w[0] == 0xFF && !matches!(w[1], 0 | 0xFF))?;
        let marker = data[*pos + 1];
        *pos += 2;
        match marker {
            0xD9 => return None,
            0x01 | 0xD0..=0xD8 => {}
            _ => {
                let length = word(data, *pos)?;
                let end = (*pos + length).min(data.len());
                let body = data.get(*pos + 2..end)?;
                *pos = end;
                return Some((marker, body));
            }
        }
    }
}

fn frame(body: &[u8]) -> Option<Info> {
    let components = usize::from(*body.get(5)?);
    let names = body.get(6..6 + components * 3)?;
    let info = Info {
        height: word(body, 1)?,
        width: word(body, 3)?,
        components,
        adobe: None,
        named_rgb: names.iter().step_by(3).eq(b"RGB"),
    };
    let fits = info.width > 0 && info.height > 0 && matches!(components, 1 | 3 | 4);
    (fits && body[0] == 8).then_some(info)
}

fn adobe(marker: u8, body: &[u8]) -> Option<u8> {
    (marker == 0xEE && body.starts_with(b"Adobe"))
        .then(|| body.get(11).copied())
        .flatten()
}

/// Reads the size and the kind of colours without decoding.
pub fn info(data: &[u8]) -> Option<Info> {
    let mut pos = 0;
    let mut transform = None;
    let mut info = None;
    while let Some((marker, body)) = segment(data, &mut pos) {
        transform = transform.or(adobe(marker, body));
        match marker {
            0xC0..=0xC2 => info = Some(frame(body)?),
            0xDA => break,
            _ => {}
        }
    }
    info.map(|info| Info {
        adobe: transform,
        ..info
    })
}

impl Jpeg {
    /// Decodes a file, using at most `limit` bytes of memory. `transform` is
    /// what the PDF file says about the colours. Damaged files give what was
    /// read before the damage.
    pub fn decode(data: &[u8], transform: Option<bool>, limit: usize) -> Option<Self> {
        let info = info(data)?;
        let mut jpeg = Self {
            info,
            components: Vec::new(),
            transformed: info.is_transformed(transform),
        };
        let mut quantization = [[1u16; 64]; 4];
        let mut dc: [Option<Huffman>; 4] = Default::default();
        let mut ac: [Option<Huffman>; 4] = Default::default();
        let mut progressive = false;
        let mut interval = 0;
        let mut scans = 0;
        let mut pos = 0;
        while let Some((marker, mut body)) = segment(data, &mut pos) {
            match marker {
                0xC0..=0xC2 if jpeg.components.is_empty() => {
                    progressive = marker == 0xC2;
                    jpeg.start(body, progressive, limit)?;
                }
                0xDB => {
                    while let [kind, rest @ ..] = body {
                        let wide = kind >> 4 != 0;
                        let size = if wide { 128 } else { 64 };
                        let (Some(values), Some(table)) = (
                            rest.get(..size),
                            quantization.get_mut(usize::from(kind & 15)),
                        ) else {
                            break;
                        };
                        for (index, &at) in ZIGZAG.iter().enumerate() {
                            table[at] = if wide {
                                word(values, index * 2)? as u16
                            } else {
                                values[index].into()
                            };
                        }
                        body = &rest[size..];
                    }
                }
                0xC4 => {
                    while let [kind, rest @ ..] = body {
                        let Some(counts) = rest.get(..16) else { break };
                        let total = counts
                            .iter()
                            .map(|&count| usize::from(count))
                            .sum::<usize>();
                        let tables = if kind >> 4 == 0 { &mut dc } else { &mut ac };
                        let (Some(values), Some(table)) = (
                            rest.get(16..16 + total),
                            tables.get_mut(usize::from(kind & 15)),
                        ) else {
                            break;
                        };
                        *table = Huffman::new(counts, values);
                        body = &rest[16 + total..];
                    }
                }
                0xDD => interval = word(body, 0)?,
                0xDA => {
                    scans += 1;
                    if scans > MAX_SCANS || jpeg.components.is_empty() {
                        break;
                    }
                    let tables = (&quantization, &dc, &ac);
                    let bits = Bits::new(data, pos);
                    let Some(end) = jpeg.scan(body, bits, progressive, interval, tables) else {
                        break;
                    };
                    pos = end;
                }
                _ => {}
            }
        }
        if jpeg.components.is_empty() || scans == 0 {
            return None;
        }
        if progressive {
            for component in &mut jpeg.components {
                let table = &quantization[component.quantization];
                let blocks = std::mem::take(&mut component.coefficients);
                for (index, block) in blocks.iter().enumerate() {
                    component.put(index, block, table);
                }
            }
        }
        Some(jpeg)
    }

    fn start(&mut self, body: &[u8], progressive: bool, limit: usize) -> Option<()> {
        let parts = body
            .get(6..6 + self.info.components * 3)?
            .as_chunks::<3>()
            .0;
        let sampling = |part: &[u8; 3]| (usize::from(part[1] >> 4), usize::from(part[1] & 15));
        let (most_h, most_v) = parts
            .iter()
            .map(sampling)
            .fold((1, 1), |most, (h, v)| (most.0.max(h), most.1.max(v)));
        let units_across = self.info.width.div_ceil(8 * most_h);
        let units_down = self.info.height.div_ceil(8 * most_v);
        let mut memory = 0usize;
        for part in parts {
            let (h, v) = sampling(part);
            if !(1..=4).contains(&h) || !(1..=4).contains(&v) || part[2] > 3 {
                return None;
            }
            let (across, down) = (units_across * h, units_down * v);
            let blocks = across.checked_mul(down)?;
            memory =
                memory.checked_add(blocks.checked_mul(if progressive { 192 } else { 64 })?)?;
            if memory > limit {
                return None;
            }
            self.components.push(Component {
                id: part[0],
                h,
                v,
                quantization: part[2].into(),
                across,
                down,
                plane: vec![128; blocks * 64],
                coefficients: if progressive {
                    vec![[0; 64]; blocks]
                } else {
                    Vec::new()
                },
                dc_table: 0,
                ac_table: 0,
                last_dc: 0,
            });
        }
        Some(())
    }

    /// Reads one scan and gives the position after it.
    #[allow(clippy::type_complexity)]
    fn scan(
        &mut self,
        body: &[u8],
        mut bits: Bits,
        progressive: bool,
        interval: usize,
        (quantization, dc, ac): (
            &[[u16; 64]; 4],
            &[Option<Huffman>; 4],
            &[Option<Huffman>; 4],
        ),
    ) -> Option<usize> {
        let count = usize::from(*body.first()?);
        let mut chosen = Vec::new();
        for part in body.get(1..1 + count * 2)?.as_chunks::<2>().0 {
            let index = self.components.iter().position(|c| c.id == part[0])?;
            let component = &mut self.components[index];
            component.dc_table = usize::from(part[1] >> 4 & 3);
            component.ac_table = usize::from(part[1] & 3);
            component.last_dc = 0;
            chosen.push(index);
        }
        let last = body.get(1 + count * 2..4 + count * 2)?;
        let band = if progressive {
            Band {
                start: last[0].into(),
                end: last[1].into(),
                high: (last[2] >> 4).into(),
                low: (last[2] & 15).into(),
            }
        } else {
            Band {
                start: 0,
                end: 63,
                high: 0,
                low: 0,
            }
        };
        let fits = band.start <= band.end && band.end < 64 && band.low < 14;
        if !fits || chosen.is_empty() || chosen.len() > 4 {
            return None;
        }
        let (most_h, most_v) = self.sampling();
        // A scan of one component has only the blocks that hold samples.
        let single = chosen.len() == 1;
        let (across, down) = if single {
            let c = &self.components[chosen[0]];
            (
                (self.info.width * c.h).div_ceil(8 * most_h),
                (self.info.height * c.v).div_ceil(8 * most_v),
            )
        } else {
            (
                self.info.width.div_ceil(8 * most_h),
                self.info.height.div_ceil(8 * most_v),
            )
        };
        let mut run = 0u32;
        let mut until_restart = interval;
        for unit in 0..across * down {
            if interval > 0 && until_restart == 0 {
                if !bits.restart() {
                    break;
                }
                until_restart = interval;
                run = 0;
                self.components.iter_mut().for_each(|c| c.last_dc = 0);
            }
            until_restart = until_restart.wrapping_sub(1);
            if bits.is_over() {
                // The rest of the interval is lost, but not what follows it.
                if interval == 0 {
                    break;
                }
                continue;
            }
            let (x, y) = (unit % across, unit / across);
            for &index in &chosen {
                let c = &mut self.components[index];
                let (h, v) = if single { (1, 1) } else { (c.h, c.v) };
                for part in 0..h * v {
                    let block = (y * v + part / h) * c.across + x * h + part % h;
                    let (dc, ac) = (dc[c.dc_table].as_ref(), ac[c.ac_table].as_ref());
                    let read = if progressive {
                        let block = c.coefficients.get_mut(block)?;
                        progressive_block(&mut bits, block, band, dc, ac, &mut c.last_dc, &mut run)
                    } else {
                        let mut values = [0; 64];
                        let read = baseline_block(&mut bits, &mut values, dc, ac, &mut c.last_dc);
                        c.put(block, &values, &quantization[c.quantization]);
                        read
                    };
                    if read.is_none() {
                        // Damaged: go on at the next restart marker.
                        bits.missing = u32::MAX;
                    }
                }
            }
        }
        Some(bits.pos)
    }

    fn sampling(&self) -> (usize, usize) {
        let all = self.components.iter();
        all.fold((1, 1), |most, c| (most.0.max(c.h), most.1.max(c.v)))
    }

    /// The samples of one row, as the colour space of the picture has them:
    /// grey, RGB or CMYK.
    pub fn row(&self, y: usize, out: &mut Vec<u8>) {
        out.clear();
        let (most_h, most_v) = self.sampling();
        let count = self.components.len();
        out.resize(self.info.width * count, 0);
        for (index, c) in self.components.iter().enumerate() {
            let start = (y * c.v / most_v).min(c.down * 8 - 1) * c.across * 8;
            let row = &c.plane[start..start + c.across * 8];
            let out = out[index..].iter_mut().step_by(count);
            if c.h == most_h {
                out.zip(row).for_each(|(out, sample)| *out = *sample);
            } else {
                out.enumerate()
                    .for_each(|(x, out)| *out = row[x * c.h / most_h]);
            }
        }
        if !self.transformed || count < 3 {
            return;
        }
        for pixel in out.chunks_exact_mut(count) {
            let [y, cb, cr] = [pixel[0], pixel[1], pixel[2]].map(i32::from);
            let (cb, cr) = (cb - 128, cr - 128);
            let part = |v: i32| (y + ((v + 0x8000) >> 16)).clamp(0, 255) as u8;
            let rgb = [
                part(91881 * cr),
                part(-22554 * cb - 46802 * cr),
                part(116130 * cb),
            ];
            // Four components hold the inverse of these as CMY.
            let rgb = if count == 4 {
                rgb.map(|v| 255 - v)
            } else {
                rgb
            };
            pixel[..3].copy_from_slice(&rgb);
        }
    }
}

fn baseline_block(
    bits: &mut Bits,
    block: &mut [i16; 64],
    dc: Option<&Huffman>,
    ac: Option<&Huffman>,
    last: &mut i32,
) -> Option<()> {
    let (dc, ac) = (dc?, ac?);
    let size = bits.symbol(dc)?;
    *last = last.wrapping_add(bits.number(u32::from(size.min(16))));
    block[0] = *last as i16;
    let mut k = 1;
    while k < 64 {
        let symbol = bits.symbol(ac)?;
        let (skip, size) = (usize::from(symbol >> 4), u32::from(symbol & 15));
        if size == 0 {
            if skip < 15 {
                break;
            }
            k += 16;
            continue;
        }
        k += skip;
        *block.get_mut(*ZIGZAG.get(k)?)? = bits.number(size) as i16;
        k += 1;
    }
    Some(())
}

fn progressive_block(
    bits: &mut Bits,
    block: &mut [i16; 64],
    band: Band,
    dc: Option<&Huffman>,
    ac: Option<&Huffman>,
    last: &mut i32,
    run: &mut u32,
) -> Option<()> {
    let bit = 1i16 << band.low;
    if band.start == 0 {
        if band.high == 0 {
            let size = bits.symbol(dc?)?;
            *last = last.wrapping_add(bits.number(u32::from(size.min(16))));
            block[0] = last.wrapping_shl(band.low) as i16;
        } else if bits.take(1) == 1 {
            block[0] |= bit;
        }
        return Some(());
    }
    let ac = ac?;
    if band.high == 0 {
        if *run > 0 {
            *run -= 1;
            return Some(());
        }
        let mut k = band.start;
        while k <= band.end {
            let symbol = bits.symbol(ac)?;
            let (skip, size) = (u32::from(symbol >> 4), u32::from(symbol & 15));
            if size == 0 {
                if skip < 15 {
                    *run = (1 << skip) - 1 + if skip > 0 { bits.take(skip) } else { 0 };
                    break;
                }
                k += 16;
                continue;
            }
            k += skip as usize;
            block[*ZIGZAG.get(k)?] = bits.number(size).wrapping_shl(band.low) as i16;
            k += 1;
        }
        return Some(());
    }
    // A further bit of the values that are not 0 yet, and new values.
    let refine = |bits: &mut Bits, value: &mut i16| {
        if bits.take(1) == 1 && *value & bit == 0 {
            *value = value.saturating_add(if *value > 0 { bit } else { -bit });
        }
    };
    let mut k = band.start;
    if *run == 0 {
        while k <= band.end {
            let symbol = bits.symbol(ac)?;
            let (mut skip, size) = (u32::from(symbol >> 4), symbol & 15);
            let mut new = 0;
            if size == 0 {
                if skip < 15 {
                    *run = (1 << skip) + if skip > 0 { bits.take(skip) } else { 0 };
                    break;
                }
            } else {
                new = if bits.take(1) == 1 { bit } else { -bit };
            }
            while k <= band.end {
                let value = &mut block[ZIGZAG[k]];
                k += 1;
                if *value != 0 {
                    refine(bits, value);
                } else if skip == 0 {
                    *value = new;
                    break;
                } else {
                    skip -= 1;
                }
            }
        }
    }
    if *run > 0 {
        *run -= 1;
        for &at in &ZIGZAG[k..=band.end.max(k.saturating_sub(1)).min(63)] {
            if block[at] != 0 {
                refine(bits, &mut block[at]);
            }
        }
    }
    Some(())
}

impl Component {
    /// Turns the coefficients of a block into samples.
    fn put(&mut self, index: usize, block: &[i16; 64], table: &[u16; 64]) {
        let stride = self.across * 8;
        let at = index / self.across * stride * 8 + index % self.across * 8;
        let Some(out) = self.plane.get_mut(at..) else {
            return;
        };
        if block[1..].iter().all(|v| *v == 0) {
            let value = f32::from(block[0]) * f32::from(table[0]) / 8.0;
            let value = (value + 128.5) as u8;
            out.chunks_mut(stride)
                .take(8)
                .for_each(|row| row[..8].fill(value));
            return;
        }
        let mut values = [0f32; 64];
        for ((value, coefficient), step) in values.iter_mut().zip(block).zip(table) {
            *value = f32::from(*coefficient) * f32::from(*step);
        }
        for x in 0..8 {
            let column = std::array::from_fn(|y| values[y * 8 + x]);
            for (y, value) in inverse_dct(column).into_iter().enumerate() {
                values[y * 8 + x] = value;
            }
        }
        let rows = values.as_chunks::<8>().0;
        for (row, out) in rows.iter().zip(out.chunks_mut(stride)) {
            let samples = inverse_dct(*row);
            for (out, sample) in out.iter_mut().zip(samples) {
                *out = (sample / 8.0 + 128.5) as u8;
            }
        }
    }
}

/// The one-dimensional inverse DCT of Loeffler, Ligtenberg and Moschytz,
/// larger by the square root of 8.
fn inverse_dct(s: [f32; 8]) -> [f32; 8] {
    let p = (s[2] + s[6]) * 0.541_196_1;
    let (t2, t3) = (p - s[6] * 1.847_759_1, p + s[2] * 0.765_366_9);
    let (t0, t1) = (s[0] + s[4], s[0] - s[4]);
    let even = [t0 + t3, t1 + t2, t1 - t2, t0 - t3];

    let (p3, p4) = (s[7] + s[3], s[5] + s[1]);
    let p5 = (p3 + p4) * 1.175_875_6;
    let p1 = p5 - (s[7] + s[1]) * 0.899_976_2;
    let p2 = p5 - (s[5] + s[3]) * 2.562_915_5;
    let (p3, p4) = (p3 * -1.961_570_6, p4 * -0.390_180_64);
    let odd = [
        s[1] * 1.501_321_1 + p1 + p4,
        s[3] * 3.072_711 + p2 + p3,
        s[5] * 2.053_12 + p2 + p4,
        s[7] * 0.298_631_34 + p1 + p3,
    ];
    std::array::from_fn(|i| {
        if i < 4 {
            even[i] + odd[i]
        } else {
            even[7 - i] - odd[7 - i]
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transform_matches_its_definition() {
        let input = [80.0, -30.0, 12.0, 7.0, -5.0, 3.0, 9.0, -2.0];
        let output = inverse_dct(input);
        for (x, value) in output.iter().enumerate() {
            let sum: f64 = (0..8)
                .map(|u| {
                    let scale = if u == 0 { 0.5f64.sqrt() } else { 1.0 };
                    let angle = (2 * x + 1) as f64 * u as f64 * std::f64::consts::PI / 16.0;
                    scale * f64::from(input[u]) * angle.cos()
                })
                .sum();
            // The definition has a factor of 1/2, and the root of 8 here.
            let expected = sum / 2.0 * 8f64.sqrt();
            assert!(
                (f64::from(*value) - expected).abs() < 1e-3,
                "{value} {expected}"
            );
        }
    }

    proptest::proptest! {
        #[test]
        fn random_scans_do_not_panic(
            kind in proptest::sample::select(vec![0xC0u8, 0xC2]),
            sampling in proptest::sample::select(vec![0x11u8, 0x21, 0x22, 0x41]),
            bands in proptest::collection::vec((0..64u8, 0..64u8, 0..40u8), 1..5),
            tables in proptest::collection::vec(0..4u8, 16),
            data in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..400),
        ) {
            let mut file = vec![0xFF, 0xD8];
            let mut add = |marker: u8, body: &[u8]| {
                file.extend([0xFF, marker, 0, body.len() as u8 + 2]);
                file.extend(body);
            };
            add(kind, &[8, 0, 33, 0, 41, 3, 1, sampling, 0, 2, 0x11, 0, 3, 0x11, 0]);
            for class in [0, 0x10] {
                let total: usize = tables.iter().map(|&count| usize::from(count)).sum();
                let values = data.iter().copied().chain(std::iter::repeat(0x12));
                let mut body = vec![class];
                body.extend(&tables);
                body.extend(values.take(total));
                add(0xC4, &body);
            }
            for (index, (start, end, bits)) in bands.iter().enumerate() {
                let body = match index % 2 {
                    0 => vec![3, 1, 0, 2, 0, 3, 0, 0, *end, *bits],
                    _ => vec![1, 2, 0, *start, *end, *bits],
                };
                file.extend([0xFF, 0xDA, 0, body.len() as u8 + 2]);
                file.extend(body);
                file.extend(&data);
            }
            if let Some(jpeg) = Jpeg::decode(&file, None, 1 << 20) {
                let mut row = Vec::new();
                jpeg.row(32, &mut row);
                proptest::prop_assert_eq!(row.len(), 41 * 3);
            }
            let _ = Jpeg::decode(&data, None, 1 << 20);
        }
    }
}
