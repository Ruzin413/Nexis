//! Which installed fonts to try for a character that the document's font does
//! not have.

use std::ops::RangeInclusive;

use crate::catalogue::Catalogue;

/// First and last character, the bit of the `OS/2` table that says a font
/// has them, and the families of Windows for them, the best first.
type Script = (RangeInclusive<u32>, u32, &'static [&'static str]);

const EMOJI: &[&str] = &["Segoe UI Emoji", "Segoe UI Symbol"];
const SIGNS: &[&str] = &[
    "Segoe UI Symbol",
    "Cambria Math",
    "Segoe UI Emoji",
    "MS Gothic",
];
const INDIC: &[&str] = &["Nirmala UI"];
const LATIN: &[&str] = &["Segoe UI", "Arial", "Times New Roman", "Tahoma"];
const HAN: &[&str] = &[
    "Microsoft YaHei",
    "SimSun",
    "Yu Gothic",
    "Microsoft JhengHei",
    "Malgun Gothic",
];
const KANA: &[&str] = &["Yu Gothic", "MS Gothic", "Meiryo", "Microsoft YaHei"];

/// By the first character; what is in none of them has no font of its own.
const SCRIPTS: &[Script] = &[
    (0x0000..=0x024F, 0, LATIN),
    (0x0250..=0x02AF, 4, LATIN),
    (0x02B0..=0x036F, 5, LATIN),
    (0x0370..=0x03FF, 7, LATIN),
    (0x0400..=0x052F, 9, LATIN),
    (0x0530..=0x058F, 10, &["Segoe UI", "Sylfaen"]),
    (0x0590..=0x05FF, 11, LATIN),
    (0x0600..=0x077F, 13, LATIN),
    (0x0780..=0x07BF, 72, &["MV Boli"]),
    (0x0900..=0x097F, 15, &["Mangal", "Nirmala UI", "Kokila"]),
    (0x0980..=0x09FF, 16, INDIC),
    (0x0A00..=0x0A7F, 17, INDIC),
    (0x0A80..=0x0AFF, 18, INDIC),
    (0x0B00..=0x0B7F, 19, INDIC),
    (0x0B80..=0x0BFF, 20, INDIC),
    (0x0C00..=0x0C7F, 21, INDIC),
    (0x0C80..=0x0CFF, 22, INDIC),
    (0x0D00..=0x0D7F, 23, INDIC),
    (0x0D80..=0x0DFF, 73, INDIC),
    (0x0E00..=0x0E7F, 24, &["Leelawadee UI", "Tahoma"]),
    (0x0E80..=0x0EFF, 25, &["Leelawadee UI"]),
    (0x0F00..=0x0FFF, 70, &["Microsoft Himalaya"]),
    (0x1000..=0x109F, 74, &["Myanmar Text"]),
    (0x10A0..=0x10FF, 26, &["Segoe UI", "Sylfaen"]),
    (0x1100..=0x11FF, 28, &["Malgun Gothic"]),
    (0x1200..=0x139F, 75, &["Ebrima", "Nyala"]),
    (0x13A0..=0x13FF, 76, &["Gadugi"]),
    (0x1400..=0x167F, 77, &["Gadugi", "Euphemia"]),
    (0x1780..=0x17FF, 80, &["Leelawadee UI"]),
    (0x1800..=0x18AF, 81, &["Mongolian Baiti"]),
    (0x1CD0..=0x1CFF, 15, INDIC),
    (0x1E00..=0x1EFF, 29, LATIN),
    (0x1F00..=0x1FFF, 30, LATIN),
    (
        0x2000..=0x209F,
        31,
        &["Segoe UI", "Segoe UI Symbol", "Cambria Math"],
    ),
    (0x20A0..=0x20CF, 33, LATIN),
    (0x20D0..=0x23FF, 38, SIGNS),
    (0x2400..=0x25FF, 45, SIGNS),
    (0x2600..=0x27BF, 46, SIGNS),
    (0x27C0..=0x2BFF, 38, SIGNS),
    (0x2D30..=0x2D7F, 97, &["Ebrima"]),
    (0x2E80..=0x2FDF, 59, HAN),
    (0x3000..=0x303F, 48, KANA),
    (0x3040..=0x30FF, 49, KANA),
    (
        0x3100..=0x312F,
        51,
        &["Microsoft JhengHei", "Microsoft YaHei"],
    ),
    (0x3130..=0x318F, 52, &["Malgun Gothic"]),
    (0x3190..=0x33FF, 54, KANA),
    (0x3400..=0x9FFF, 59, HAN),
    (0xA000..=0xA4CF, 83, &["Microsoft Yi Baiti"]),
    (0xA8E0..=0xA8FF, 15, INDIC),
    (0xAC00..=0xD7FF, 56, &["Malgun Gothic"]),
    (0xF900..=0xFAFF, 61, HAN),
    (0xFB00..=0xFDFF, 63, LATIN),
    (0xFE30..=0xFE6F, 65, HAN),
    (0xFE70..=0xFEFE, 67, LATIN),
    (0xFF00..=0xFFEF, 68, KANA),
    (0x1D400..=0x1D7FF, 89, &["Cambria Math", "Segoe UI Symbol"]),
    (0x1F000..=0x1FAFF, 57, EMOJI),
    (
        0x20000..=0x3FFFF,
        59,
        &["SimSun-ExtB", "MingLiU-ExtB", "Microsoft YaHei"],
    ),
];

/// Signs that are shown in colour unless the text asks otherwise.
fn is_emoji(c: char) -> bool {
    matches!(c as u32,
        0x231A..=0x231B | 0x23E9..=0x23EC | 0x23F0 | 0x23F3 | 0x25FD..=0x25FE
        | 0x2614..=0x2615 | 0x2648..=0x2653 | 0x267F | 0x2693 | 0x26A1 | 0x26AA..=0x26AB
        | 0x26BD..=0x26BE | 0x26C4..=0x26C5 | 0x26CE | 0x26D4 | 0x26EA | 0x26F2..=0x26F3
        | 0x26F5 | 0x26FA | 0x26FD | 0x2705 | 0x270A..=0x270B | 0x2728 | 0x274C | 0x274E
        | 0x2753..=0x2755 | 0x2757 | 0x2795..=0x2797 | 0x27B0 | 0x27BF | 0x2B1B..=0x2B1C
        | 0x2B50 | 0x2B55 | 0x1F000..=0x1FAFF)
}

fn script(c: char) -> Option<&'static Script> {
    let c = c as u32;
    let i = SCRIPTS.partition_point(|(range, _, _)| *range.end() < c);
    SCRIPTS.get(i).filter(|(range, _, _)| range.contains(&c))
}

/// Arrows, operators and other signs that fonts for equations have.
pub(crate) fn is_sign(c: char) -> bool {
    matches!(c as u32, 0x2000..=0x2BFF | 0x1D400..=0x1D7FF)
}

/// Families that come with Windows for a character, the best first.
pub(crate) fn families(c: char) -> &'static [&'static str] {
    if is_emoji(c) {
        return EMOJI;
    }
    script(c).map_or(&[], |s| s.2)
}

/// Installed families that say they have the script of a character: a few,
/// as each has to be read to be sure.
pub(crate) fn with_range(catalogue: &Catalogue, c: char) -> impl Iterator<Item = &str> {
    const TRIED: usize = 8;
    let bit = script(c).map(|s| s.1);
    let families = catalogue.families().iter();
    let has = move |ranges: u128| bit.is_some_and(|bit| ranges >> bit & 1 == 1);
    families
        .filter(move |f| f.faces.iter().any(|face| !face.symbol && has(face.ranges)))
        .map(|f| f.name.as_str())
        .take(TRIED)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_are_in_order() {
        for pair in SCRIPTS.windows(2) {
            assert!(pair[0].0.end() < pair[1].0.start(), "{:?}", pair[1].0);
        }
        assert!(SCRIPTS.iter().all(|s| s.1 < 128));
    }

    #[test]
    fn characters_have_the_fonts_of_windows() {
        assert_eq!(families('क')[0], "Mangal");
        assert_eq!(families('த'), ["Nirmala UI"]);
        assert_eq!(families('한'), ["Malgun Gothic"]);
        assert_eq!(families('😀')[0], "Segoe UI Emoji");
        assert_eq!(families('⭐')[0], "Segoe UI Emoji");
        assert_eq!(families('→')[0], "Segoe UI Symbol");
        assert!(families('\u{E000}').is_empty());
    }
}
