//! What Windows makes of a font on a screen with whole pixels. Excel gets
//! its columns and rows from it, also where it draws finer.

use skrifa::raw::TableProvider;
use skrifa::raw::types::Tag;

use crate::FontId;
use crate::fonts::FontStore;

impl FontStore {
    /// How far a character moves the pen, for letters `size` pixels high.
    pub fn screen_width(&self, font: FontId, c: char, size: u8) -> Option<f32> {
        let font = self.get(font)?;
        let glyph = font.font.charmap().map_unicode(c)?;
        let own = font.font.tables().hdmx().ok();
        let own = own.and_then(|t| t.record_for_size(size));
        if let Some(width) = own.and_then(|r| r.widths().get(glyph.to_u32() as usize).copied()) {
            return Some(width.into());
        }
        let advance = font.font.glyph_metrics().h_advance(glyph);
        // A half goes down.
        Some((advance * f32::from(size) / font.units_per_em - 0.5).ceil())
    }

    /// Ascent and descent of letters `size` pixels high, both positive.
    pub fn screen_line(&self, font: FontId, size: u16) -> Option<(f32, f32)> {
        let font = self.get(font)?;
        let tables = font.font.tables();
        let own = tables.data_for_tag(Tag::new(b"VDMX"));
        if let Some(line) = own.and_then(|t| line_in(t.as_bytes(), size)) {
            return Some(line);
        }
        let px = |v: u16| (f32::from(v) * f32::from(size) / font.units_per_em).round();
        if let Some((up, down)) = font.line {
            return Some((px(up), px(down)));
        }
        let os2 = tables.os2().ok()?;
        Some((px(os2.us_win_ascent()), px(os2.us_win_descent())))
    }
}

/// Looks `size` up in a `VDMX` table, which has groups of heights for
/// screens with pixels of different shapes.
fn line_in(table: &[u8], size: u16) -> Option<(f32, f32)> {
    let u16_at = |at: usize| Some(u16::from_be_bytes(table.get(at..at + 2)?.try_into().ok()?));
    let ratios = usize::from(u16_at(4)?);
    // One without numbers is for all; else width, and height from and to.
    let square = (0..ratios).find(|i| {
        let ratio = table.get(6 + 4 * i..10 + 4 * i);
        ratio.is_some_and(|r| r[1..] == [0, 0, 0] || (r[2]..=r[3]).contains(&r[1]))
    })?;
    let group = usize::from(u16_at(6 + 4 * ratios + 2 * square)?);
    let count = usize::from(u16_at(group)?);
    let entry = (0..count)
        .map(|i| group + 4 + 6 * i)
        .find(|&at| u16_at(at) == Some(size))?;
    let up = u16_at(entry + 2)? as i16;
    let down = u16_at(entry + 4)? as i16;
    Some((f32::from(up), -f32::from(down)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn heights_are_those_for_square_pixels() {
        let words: [u16; 20] = [
            0, 2, 2, // Version, groups, ratios.
            0x0102, 0x0101, // Pixels twice as wide as high.
            0x0101, 0x0101, // Square ones.
            18, 28, // Where the groups are.
            1, 0x1414, 20, 1, 0xFFFF, // Never this one.
            1, 0x1414, 20, 19, 0xFFFC, 0,
        ];
        let table: Vec<u8> = words.iter().flat_map(|w| w.to_be_bytes()).collect();
        assert_eq!(line_in(&table, 20), Some((19.0, 4.0)));
        assert_eq!(line_in(&table, 21), None);
    }

    proptest! {
        #[test]
        fn damaged_tables_never_panic(table in prop::collection::vec(any::<u8>(), 0..80), size: u16) {
            let _ = line_in(&table, size);
        }
    }
}
