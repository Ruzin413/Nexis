//! The TrueType font program that goes into `/FontFile2`.
//!
//! The program is rebuilt from the font's table directory: one font out of a
//! collection, only the tables a PDF reader uses, and, when the licence
//! allows it, with the outlines of unused glyphs left empty. Glyph numbers
//! never change, so `/CIDToGIDMap /Identity`, `hmtx` and `/W` stay valid.

use std::collections::BTreeSet;
use std::ops::Range;

use crate::Error;

/// Tables kept in the embedded program. Layout tables (GSUB, GPOS, ...) only
/// matter for shaping, which is already done.
const KEPT: [&[u8; 4]; 14] = [
    b"OS/2", b"cmap", b"cvt ", b"fpgm", b"gasp", b"glyf", b"head", b"hhea", b"hmtx", b"loca",
    b"maxp", b"name", b"post", b"prep",
];

const REQUIRED: [&[u8; 4]; 6] = [b"glyf", b"head", b"hhea", b"hmtx", b"loca", b"maxp"];

pub(crate) struct FontProgram {
    data: Vec<u8>,
    version: u32,
    /// Kept tables in tag order, as byte ranges of `data`.
    tables: Vec<([u8; 4], Range<usize>)>,
    long_offsets: bool,
    glyph_count: usize,
    /// Byte range of every glyph inside `glyf`. Empty when `loca` is broken,
    /// and then the font is embedded whole.
    glyphs: Vec<Range<usize>>,
    may_subset: bool,
}

impl FontProgram {
    /// Reads font 0 of `data` and checks that its licence allows embedding.
    pub(crate) fn parse(data: &[u8]) -> Result<Self, Error> {
        let dir = if data.get(0..4) == Some(b"ttcf") {
            read_u32(data, 12)? as usize
        } else {
            0
        };
        let version = read_u32(data, dir)?;
        let count = usize::from(read_u16(data, dir + 4)?);
        let mut tables = Vec::new();
        for index in 0..count {
            let record = dir + 12 + index * 16;
            let tag: [u8; 4] = slice(data, record..record + 4)?
                .try_into()
                .map_err(|_| invalid("table directory"))?;
            let offset = read_u32(data, record + 8)? as usize;
            let length = read_u32(data, record + 12)? as usize;
            let range = offset..offset.checked_add(length).ok_or(invalid("table length"))?;
            slice(data, range.clone())?;
            if KEPT.contains(&&tag) && !tables.iter().any(|(seen, _)| *seen == tag) {
                tables.push((tag, range));
            }
        }
        tables.sort_by_key(|(tag, _)| *tag);
        for tag in REQUIRED {
            if !tables.iter().any(|(seen, _)| seen == tag) {
                return Err(invalid(&format!(
                    "the {} table is missing",
                    String::from_utf8_lossy(tag)
                )));
            }
        }

        let mut program = FontProgram {
            data: data.to_vec(),
            version,
            tables,
            long_offsets: false,
            glyph_count: 0,
            glyphs: Vec::new(),
            may_subset: true,
        };
        program.check_licence()?;

        let head = program.table(b"head");
        program.long_offsets = read_u16(head, 50)? != 0;
        program.glyph_count = usize::from(read_u16(program.table(b"maxp"), 4)?);
        match program.glyph_ranges() {
            Some(glyphs) => program.glyphs = glyphs,
            None => program.may_subset = false,
        }
        Ok(program)
    }

    /// OS/2 `fsType`: bits 0-3 say whether the font may be embedded at all,
    /// bit 8 forbids subsetting and bit 9 allows only bitmaps, which a
    /// TrueType program does not carry.
    fn check_licence(&mut self) -> Result<(), Error> {
        let os2 = self.table(b"OS/2");
        if os2.is_empty() {
            return Ok(());
        }
        let fs_type = read_u16(os2, 8)?;
        // With several usage bits set the least restrictive one applies, so
        // only "restricted" on its own forbids embedding.
        if fs_type & 0x000E == 0x0002 {
            return Err(Error::EmbeddingNotAllowed(
                "restricted licence embedding (fsType bit 1)".to_string(),
            ));
        }
        if fs_type & 0x0200 != 0 {
            return Err(Error::EmbeddingNotAllowed(
                "only bitmaps may be embedded (fsType bit 9)".to_string(),
            ));
        }
        self.may_subset = fs_type & 0x0100 == 0;
        Ok(())
    }

    pub(crate) fn may_subset(&self) -> bool {
        self.may_subset
    }

    fn table(&self, tag: &[u8; 4]) -> &[u8] {
        self.tables
            .iter()
            .find(|(seen, _)| seen == tag)
            .map(|(_, range)| &self.data[range.clone()])
            .unwrap_or(&[])
    }

    fn glyph_ranges(&self) -> Option<Vec<Range<usize>>> {
        let loca = self.table(b"loca");
        let glyf_len = self.table(b"glyf").len();
        let offset = |index: usize| -> Option<usize> {
            if self.long_offsets {
                read_u32(loca, index * 4).ok().map(|value| value as usize)
            } else {
                read_u16(loca, index * 2)
                    .ok()
                    .map(|value| usize::from(value) * 2)
            }
        };
        (0..self.glyph_count)
            .map(|index| match (offset(index), offset(index + 1)) {
                (Some(start), Some(end)) if start <= end && end <= glyf_len => Some(start..end),
                _ => None,
            })
            .collect()
    }

    fn outline(&self, gid: usize) -> &[u8] {
        match self.glyphs.get(gid) {
            Some(range) => &self.table(b"glyf")[range.clone()],
            None => &[],
        }
    }

    /// The program with only `used` glyphs (plus `.notdef` and the parts of
    /// composite glyphs) keeping their outlines. When the licence forbids
    /// subsetting, or `loca` cannot be trusted, every table is kept as it is.
    pub(crate) fn build(&self, used: &BTreeSet<u16>) -> Vec<u8> {
        let mut tables: Vec<([u8; 4], Vec<u8>)> = self
            .tables
            .iter()
            .map(|(tag, range)| (*tag, self.data[range.clone()].to_vec()))
            .collect();
        if self.may_subset {
            let (glyf, loca, long_offsets) = self.subset_outlines(used);
            for (tag, bytes) in &mut tables {
                match &*tag {
                    b"glyf" => *bytes = glyf.clone(),
                    b"loca" => *bytes = loca.clone(),
                    b"head" => {
                        bytes[50..52].copy_from_slice(&u16::from(long_offsets).to_be_bytes())
                    }
                    _ => {}
                }
            }
        }
        for (tag, bytes) in &mut tables {
            if tag == b"head" {
                bytes[8..12].fill(0);
            }
        }
        assemble(self.version, &tables)
    }

    /// New `glyf` and `loca` tables and whether `loca` uses long offsets.
    fn subset_outlines(&self, used: &BTreeSet<u16>) -> (Vec<u8>, Vec<u8>, bool) {
        let keep = self.closure(used);
        let mut glyf = Vec::new();
        let mut offsets = Vec::with_capacity(self.glyph_count + 1);
        for (gid, &kept) in keep.iter().enumerate() {
            offsets.push(glyf.len());
            if kept {
                glyf.extend_from_slice(self.outline(gid));
                // Short loca offsets count 16-bit words.
                if !self.long_offsets && glyf.len() % 2 == 1 {
                    glyf.push(0);
                }
            }
        }
        offsets.push(glyf.len());
        // A short loca addresses at most 128 KiB.
        let long_offsets = self.long_offsets || glyf.len() > 0x1FFFE;
        let mut loca = Vec::new();
        for offset in offsets {
            if long_offsets {
                loca.extend_from_slice(&(offset as u32).to_be_bytes());
            } else {
                loca.extend_from_slice(&((offset / 2) as u16).to_be_bytes());
            }
        }
        (glyf, loca, long_offsets)
    }

    fn closure(&self, used: &BTreeSet<u16>) -> Vec<bool> {
        let mut keep = vec![false; self.glyph_count];
        let mut pending: Vec<usize> = std::iter::once(0)
            .chain(used.iter().map(|&gid| usize::from(gid)))
            .collect();
        while let Some(gid) = pending.pop() {
            match keep.get_mut(gid) {
                Some(seen) if !*seen => *seen = true,
                _ => continue,
            }
            pending.extend(components(self.outline(gid)));
        }
        keep
    }
}

/// The glyphs a composite glyph refers to. Stops quietly at a truncated
/// record: the outline is copied as it is either way.
fn components(outline: &[u8]) -> Vec<usize> {
    let mut found = Vec::new();
    let Ok(contours) = read_u16(outline, 0) else {
        return found;
    };
    if (contours as i16) >= 0 {
        return found;
    }
    let mut at = 10;
    while let (Ok(flags), Ok(gid)) = (read_u16(outline, at), read_u16(outline, at + 2)) {
        found.push(usize::from(gid));
        let arguments = if flags & 0x0001 != 0 { 4 } else { 2 };
        let transform = if flags & 0x0008 != 0 {
            2
        } else if flags & 0x0040 != 0 {
            4
        } else if flags & 0x0080 != 0 {
            8
        } else {
            0
        };
        at += 4 + arguments + transform;
        if flags & 0x0020 == 0 {
            break;
        }
    }
    found
}

/// Writes a table directory and the tables, each padded to four bytes, with
/// table checksums and `head.checkSumAdjustment` filled in.
fn assemble(version: u32, tables: &[([u8; 4], Vec<u8>)]) -> Vec<u8> {
    let count = tables.len();
    let mut power = 1usize;
    let mut selector = 0u16;
    while power * 2 <= count {
        power *= 2;
        selector += 1;
    }
    let search_range = power * 16;

    let mut out = Vec::new();
    out.extend_from_slice(&version.to_be_bytes());
    out.extend_from_slice(&(count as u16).to_be_bytes());
    out.extend_from_slice(&(search_range as u16).to_be_bytes());
    out.extend_from_slice(&selector.to_be_bytes());
    out.extend_from_slice(&((count * 16 - search_range) as u16).to_be_bytes());

    let mut offset = 12 + count * 16;
    let mut head_at = None;
    for (tag, bytes) in tables {
        out.extend_from_slice(tag);
        out.extend_from_slice(&checksum(bytes).to_be_bytes());
        out.extend_from_slice(&(offset as u32).to_be_bytes());
        out.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
        if tag == b"head" {
            head_at = Some(offset);
        }
        offset += padded(bytes.len());
    }
    for (_, bytes) in tables {
        out.extend_from_slice(bytes);
        out.resize(padded(out.len()), 0);
    }
    if let Some(head) = head_at {
        let adjustment = 0xB1B0_AFBAu32.wrapping_sub(checksum(&out));
        out[head + 8..head + 12].copy_from_slice(&adjustment.to_be_bytes());
    }
    out
}

fn padded(length: usize) -> usize {
    (length + 3) & !3
}

fn checksum(bytes: &[u8]) -> u32 {
    bytes.chunks(4).fold(0u32, |sum, chunk| {
        let mut word = [0u8; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        sum.wrapping_add(u32::from_be_bytes(word))
    })
}

fn invalid(what: &str) -> Error {
    Error::InvalidFont(format!("bad TrueType data: {what}"))
}

fn slice(data: &[u8], range: Range<usize>) -> Result<&[u8], Error> {
    data.get(range)
        .ok_or_else(|| invalid("a table lies outside the file"))
}

fn read_u16(data: &[u8], at: usize) -> Result<u16, Error> {
    let bytes = slice(data, at..at + 2)?;
    Ok(u16::from_be_bytes([bytes[0], bytes[1]]))
}

fn read_u32(data: &[u8], at: usize) -> Result<u32, Error> {
    let bytes = slice(data, at..at + 4)?;
    Ok(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}
