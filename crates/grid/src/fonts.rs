//! The fonts of cells, and the widths of columns, which Excel counts in
//! digits of the workbook's own font.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::OnceLock;

use ed_text::FontStore;
use gpui::{Font, TextSystem};

/// How GPUI finds a font of the PC, or one that stands in for it.
pub type Look = fn(&str, &TextSystem) -> Option<Font>;

static LOOK: OnceLock<Look> = OnceLock::new();

/// Set once by the app, which knows the fonts of the PC.
pub fn set_look(look: Look) {
    let _ = LOOK.set(look);
}

pub(crate) fn look(name: &str, system: &TextSystem) -> Option<Font> {
    thread_local! {
        static KNOWN: RefCell<HashMap<String, Option<Font>>> = RefCell::default();
    }
    let look = LOOK.get()?;
    // Asked for every cell of every frame.
    KNOWN.with_borrow_mut(|known| {
        if let Some(font) = known.get(name) {
            return font.clone();
        }
        let font = look(name, system);
        known.insert(name.to_owned(), font.clone());
        font
    })
}

/// Pixels of a column's `width` in a file: digits `digit` pixels wide, with
/// the padding already in it.
pub(crate) fn px(width: f64, digit: f64) -> f32 {
    (width.max(0.0) * digit).round() as f32
}

/// The width for the file, the inverse of [`px`].
pub(crate) fn width(px: f32, digit: f64) -> f64 {
    // Files keep 256ths, rounded down.
    (f64::from(px.max(0.0)) / digit * 256.0)
        .floor()
        .min(65_280.0)
        / 256.0
}

/// Pixels of a column that says nothing: eight digits and the padding, up to
/// a multiple of eight. Measured in Excel with eleven fonts in seven sizes.
pub(crate) fn default_px(digit: f64) -> f32 {
    let padding = 2.0 * (digit / 4.0).ceil() + 1.0;
    ((8.0 * digit + padding) / 8.0).ceil() as f32 * 8.0
}

/// The same in digits: 9.140625 in a new workbook.
pub(crate) fn default_width(name: &str, points: f64) -> f64 {
    let digit = digit(name, points);
    width(default_px(digit), digit)
}

/// Pixels of the widest digit of a font: 7 for Calibri at 11 points.
pub(crate) fn digit(name: &str, points: f64) -> f64 {
    thread_local! {
        /// The one asked for last. Most of the time there is only one.
        static LAST: RefCell<(String, f64, f64)> = const { RefCell::new((String::new(), 0.0, 7.0)) };
    }
    LAST.with_borrow_mut(|(of, size, digit)| {
        if of != name || *size != points {
            *digit = measure(name, points).unwrap_or(7.0);
            *of = name.to_owned();
            *size = points;
        }
        *digit
    })
}

/// Pixels of a row with text in a font: 20 for Calibri at 11 points. Found by
/// measuring 23 fonts in Excel: what the letters rise above their size, or
/// stay below it, counts twice.
pub(crate) fn row_px(name: &str, points: f64) -> f32 {
    thread_local! {
        static KNOWN: RefCell<HashMap<(String, u64), f32>> = RefCell::default();
    }
    KNOWN.with_borrow_mut(|known| {
        let slot = (name.to_owned(), points.to_bits());
        *known.entry(slot).or_insert_with(|| {
            let size = (points * 96.0 / 72.0).round().clamp(1.0, 546.0);
            let line = FontStore::shared().ok().and_then(|store| {
                let font = store.face(store.match_font(name).family, false, false)?;
                store.screen_line(font, size as u16)
            });
            let size = size as f32;
            line.map_or((size * 1.2207).round() + 2.0, |(up, down)| {
                up + down + (up - size).abs() + 1.0
            })
        })
    })
}

/// Excel measures letters of whole pixels.
fn measure(name: &str, points: f64) -> Option<f64> {
    let size = (points * 96.0 / 72.0).round().clamp(1.0, 255.0) as u8;
    // Calibri has pictures of its letters for this size, drawn by hand.
    let calibri = ["Calibri", "Carlito"].iter();
    if size == 15 && calibri.into_iter().any(|n| n.eq_ignore_ascii_case(name)) {
        return Some(7.0);
    }
    let store = FontStore::shared().ok()?;
    let font = store.face(store.match_font(name).family, false, false)?;
    let widths = ('0'..='9').filter_map(|c| store.screen_width(font, c, size));
    let widest = widths.fold(0.0, f32::max);
    (widest > 0.0).then(|| f64::from(widest).max(1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What Excel says: 64 pixels in a new workbook, 8.43 digits. Those with
    /// other digits are from a screen with 120 dots per inch.
    #[test]
    fn columns_are_as_wide_as_in_excel() {
        assert_eq!(digit("Calibri", 11.0), 7.0);
        assert_eq!(digit("Calibri", 12.0), 8.0);
        assert_eq!(digit("Calibri", 11.0), 7.0);
        for (digit, pixels) in [
            (6.0, 56.0),
            (7.0, 64.0),
            (8.0, 72.0),
            (9.0, 80.0),
            (10.0, 88.0),
            (11.0, 96.0),
            (12.0, 104.0),
            (14.0, 128.0),
        ] {
            assert_eq!(default_px(digit), pixels, "{digit}");
        }
        for (points, pixels) in [(8.0, 15.0), (11.0, 20.0), (18.0, 31.0), (24.0, 42.0)] {
            assert_eq!(row_px("Calibri", points), pixels, "{points}");
        }
        assert_eq!(px(9.140625, 7.0), 64.0);
        assert_eq!(width(64.0, 7.0), 9.140625);
        assert_eq!(px(width(200.0, 9.0), 9.0), 200.0);
    }
}
