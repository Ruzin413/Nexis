//! The settings of a printer as Windows keeps them: a `DEVMODEW` and what
//! the driver adds behind it.

use crate::{Settings, Sheet, Sides};

/// The length of a `DEVMODEW` without what the driver adds.
pub const LEAST: usize = 220;

const SIZE: usize = 68;
const EXTRA: usize = 70;
const FIELDS: usize = 72;
const ORIENTATION: usize = 76;
const PAPER: usize = 78;
const LENGTH: usize = 80;
const WIDTH: usize = 82;
const COPIES: usize = 86;
const COLOR: usize = 92;
const DUPLEX: usize = 94;
const COLLATE: usize = 100;

/// Aligned as Windows wants it.
#[derive(Clone, Debug)]
pub struct DevMode(Vec<u32>);

impl DevMode {
    /// Zeros with room for `bytes`.
    pub fn new(bytes: usize) -> DevMode {
        DevMode(vec![0; bytes.max(LEAST).div_ceil(4)])
    }

    pub fn as_ptr(&self) -> *const u32 {
        self.0.as_ptr()
    }

    pub fn as_mut_ptr(&mut self) -> *mut u32 {
        self.0.as_mut_ptr()
    }

    /// Whether the lengths a driver wrote are inside the buffer.
    pub fn is_whole(&self) -> bool {
        let size = usize::from(self.get(SIZE));
        size >= COLLATE + 2 && size + usize::from(self.get(EXTRA)) <= self.0.len() * 4
    }

    fn get(&self, at: usize) -> u16 {
        (self.0[at / 4] >> (at % 4 * 8)) as u16
    }

    fn set(&mut self, at: usize, value: u16) {
        let shift = at % 4 * 8;
        let word = &mut self.0[at / 4];
        *word = *word & !(0xFFFF << shift) | u32::from(value) << shift;
    }

    /// Sets a value and says that it counts.
    fn put(&mut self, at: usize, value: u16, flag: u32) {
        self.set(at, value);
        self.0[FIELDS / 4] |= flag;
    }

    pub fn paper(&self) -> u16 {
        self.get(PAPER)
    }

    pub fn apply(&mut self, settings: &Settings) {
        self.put(COPIES, settings.copies.clamp(1, 9999) as u16, 0x100);
        self.put(COLLATE, settings.collate.into(), 0x8000);
        let sides = match settings.sides {
            Sides::One => 1,
            Sides::LongEdge => 2,
            Sides::ShortEdge => 3,
        };
        self.put(DUPLEX, sides, 0x1000);
        self.put(COLOR, if settings.gray { 1 } else { 2 }, 0x800);
    }

    pub fn apply_sheet(&mut self, sheet: &Sheet) {
        self.put(ORIENTATION, if sheet.landscape { 2 } else { 1 }, 0x1);
        if sheet.code != 0 {
            self.put(PAPER, sheet.code, 0x2);
            // Its size follows from the number.
            self.0[FIELDS / 4] &= !0xC;
        } else {
            // Tenths of a millimeter; 256 says that the size is given.
            let tenths = |points: f32| (points / 72.0 * 254.0).round().clamp(1.0, 32_767.0) as u16;
            self.put(PAPER, 256, 0x2);
            self.put(LENGTH, tenths(sheet.height), 0x4);
            self.put(WIDTH, tenths(sheet.width), 0x8);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_lie_where_windows_looks_for_them() {
        let mut mode = DevMode::new(0);
        assert!(!mode.is_whole());
        mode.set(SIZE, 220);
        assert!(mode.is_whole());
        mode.set(EXTRA, 1);
        assert!(!mode.is_whole());
        mode.apply(&Settings {
            copies: 3,
            collate: true,
            sides: Sides::ShortEdge,
            gray: true,
            ..Default::default()
        });
        mode.apply_sheet(&Sheet {
            code: 9,
            width: 595.0,
            height: 842.0,
            landscape: true,
        });
        let at = |i| mode.get(i);
        assert_eq!((at(76), at(78), at(86)), (2, 9, 3));
        assert_eq!((at(92), at(94), at(100)), (1, 3, 1));
        assert_eq!(mode.0[18], 0x9903);
        mode.apply_sheet(&Sheet {
            code: 0,
            width: 72.0,
            height: 144.0,
            landscape: false,
        });
        assert_eq!((mode.get(78), mode.get(80), mode.get(82)), (256, 508, 254));
        assert_eq!(mode.0[18], 0x990F);
    }
}
