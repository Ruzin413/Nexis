//! A font file with one font under another name, for programs that can only
//! ask for a font by its name.

/// Tables that no longer fit: the signature, and the old name.
const LEFT_OUT: [&[u8; 4]; 2] = [b"DSIG", b"name"];

fn u16_at(data: &[u8], at: usize) -> Option<usize> {
    let bytes = data.get(at..at.checked_add(2)?)?;
    Some(usize::from(u16::from_be_bytes([bytes[0], bytes[1]])))
}

fn u32_at(data: &[u8], at: usize) -> Option<usize> {
    Some(u16_at(data, at)? << 16 | u16_at(data, at.checked_add(2)?)?)
}

/// Font `index` of `data` as a file of its own, whose family is `name`.
pub(crate) fn alone(data: &[u8], index: u32, name: &str) -> Option<Vec<u8>> {
    let start = if data.starts_with(b"ttcf") {
        let index = usize::try_from(index).ok()?;
        if index >= u32_at(data, 8)? {
            return None;
        }
        u32_at(data, 12 + 4 * index)?
    } else {
        0
    };
    let count = u16_at(data, start + 4)?;
    let mut tables: Vec<([u8; 4], &[u8])> = Vec::with_capacity(count);
    let named = name_table(name);
    tables.push((*b"name", &named));
    for i in 0..count {
        let entry = data.get(start + 12 + 16 * i..start + 28 + 16 * i)?;
        let tag: [u8; 4] = entry[..4].try_into().ok()?;
        if LEFT_OUT.contains(&&tag) {
            continue;
        }
        let from = u32_at(entry, 8)?;
        tables.push((tag, data.get(from..from.checked_add(u32_at(entry, 12)?)?)?));
    }
    tables.sort_by_key(|(tag, _)| *tag);
    tables.dedup_by_key(|(tag, _)| *tag);

    let count = tables.len();
    let size: usize = tables
        .iter()
        .map(|(_, t)| t.len().next_multiple_of(4))
        .sum();
    let mut out = Vec::with_capacity(12 + 16 * count + size);
    out.extend(data.get(start..start + 4)?);
    let steps = count.ilog2();
    let search = 16usize << steps;
    for v in [count, search, steps as usize, 16 * count - search] {
        out.extend((v as u16).to_be_bytes());
    }
    let mut at = 12 + 16 * count;
    for (tag, table) in &tables {
        out.extend(tag);
        out.extend(sum(table).to_be_bytes());
        out.extend((at as u32).to_be_bytes());
        out.extend((table.len() as u32).to_be_bytes());
        at += table.len().next_multiple_of(4);
    }
    for (_, table) in &tables {
        out.extend(*table);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    Some(out)
}

fn sum(table: &[u8]) -> u32 {
    table.chunks(4).fold(0u32, |sum, part| {
        let mut word = [0; 4];
        word[..part.len()].copy_from_slice(part);
        sum.wrapping_add(u32::from_be_bytes(word))
    })
}

/// Family, style, full and PostScript name, for Windows in English.
fn name_table(name: &str) -> Vec<u8> {
    let texts = [(1u16, name), (2, "Regular"), (4, name), (6, name)];
    let mut out = Vec::new();
    let mut words: Vec<u8> = Vec::new();
    for v in [0, texts.len(), 6 + 12 * texts.len()] {
        out.extend((v as u16).to_be_bytes());
    }
    for (number, text) in texts {
        let from = words.len();
        words.extend(text.encode_utf16().flat_map(u16::to_be_bytes));
        let long = words.len() - from;
        for v in [3, 1, 0x409, number, long as u16, from as u16] {
            out.extend(v.to_be_bytes());
        }
    }
    out.extend(words);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use skrifa::raw::types::NameId;
    use skrifa::{Font, GlyphId};

    static CARLITO: &[u8] = include_bytes!("../../../assets/fonts/Carlito-Bold.ttf");

    /// Two fonts in one file, as Cambria comes.
    fn collection() -> Vec<u8> {
        let mut out = b"ttcf\0\x01\0\0\0\0\0\x02".to_vec();
        out.extend(20u32.to_be_bytes());
        out.extend(20u32.to_be_bytes());
        let mut font = CARLITO.to_vec();
        for i in 0..u16_at(CARLITO, 4).unwrap() {
            let at = 12 + 16 * i + 8;
            let moved = u32_at(CARLITO, at).unwrap() as u32 + 20;
            font[at..at + 4].copy_from_slice(&moved.to_be_bytes());
        }
        out.extend(font);
        out
    }

    #[test]
    fn a_font_gets_another_name_and_keeps_its_letters() {
        let old = Font::new(CARLITO, 0).unwrap();
        for data in [CARLITO.to_vec(), collection()] {
            let new = alone(&data, 0, "nexis 12").unwrap();
            let font = Font::new(new, 0).unwrap();
            let name = |id| -> String {
                let names = font.names();
                let name = names.get(id).unwrap().english_or_first().unwrap();
                name.name().chars().collect()
            };
            assert_eq!(name(NameId::FAMILY_NAME), "nexis 12");
            assert_eq!(font.num_glyphs(), old.num_glyphs());
            let glyph = old.charmap().map_unicode('g').unwrap();
            assert_eq!(font.charmap().map_unicode('g'), Some(glyph));
            let long = |f: &Font, g: GlyphId| f.glyph_metrics().h_advance(g);
            assert_eq!(long(&font, glyph), long(&old, glyph));
        }
        assert!(alone(&collection(), 2, "x").is_none());
    }

    proptest! {
        #[test]
        fn damaged_fonts_never_panic(
            at in 0usize..400,
            bytes in prop::collection::vec(any::<u8>(), 1..64),
            index in 0u32..4,
        ) {
            let mut data = collection();
            data[at..at + bytes.len()].copy_from_slice(&bytes);
            let _ = alone(&data, index, "x");
            let _ = alone(&bytes, index, "x");
        }
    }
}
