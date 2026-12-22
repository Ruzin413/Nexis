//! Commands of the Design tab beside the themes.

/// Slide sizes with the names people know, in EMU across and down.
pub const SLIDE_SIZES: [(&str, &str, (i64, i64)); 8] = [
    (
        "Widescreen (16:9)",
        "13.33 × 7.5 in",
        (12_192_000, 6_858_000),
    ),
    ("Standard (4:3)", "10 × 7.5 in", (9_144_000, 6_858_000)),
    ("Wide (16:10)", "12 × 7.5 in", (10_972_800, 6_858_000)),
    ("Square (1:1)", "7.5 × 7.5 in", (6_858_000, 6_858_000)),
    ("Phone (9:16)", "7.5 × 13.33 in", (6_858_000, 12_192_000)),
    ("A4 Paper", "29.7 × 21 cm", (10_692_000, 7_560_000)),
    (
        "A4 Paper, Portrait",
        "21 × 29.7 cm",
        (7_560_000, 10_692_000),
    ),
    ("Letter Paper", "11 × 8.5 in", (10_058_400, 7_772_400)),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlideDesignCommand {
    /// EMU across and down.
    Size(i64, i64),
    /// Opens the dialog for any size.
    AskSize,
    /// The variant at this index of [`SlideDesignState::variants`].
    Variant(usize),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SlideDesignState {
    /// EMU across and down.
    pub size: (i64, i64),
    /// The colors of the theme on lighter and darker backgrounds.
    pub variants: Option<[[u32; 12]; 4]>,
    pub variant: Option<usize>,
}
