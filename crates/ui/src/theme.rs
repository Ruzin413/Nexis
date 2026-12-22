//! The app's colours, light and dark.
//!
//! Each constant is its light colour, 0xRRGGBB, with the number of its role
//! in the top byte. [`rgb`] shows a role as the current look has it, and
//! any other colour, such as one the user gave some text, as it is. GPUI's
//! own `rgb` ignores the top byte, so code that still uses it stays light.

use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{Rgba, WindowAppearance};

macro_rules! roles {
    ($($(#[$doc:meta])* $name:ident = $light:literal, $dark:literal;)*) => {
        #[allow(non_camel_case_types, clippy::upper_case_acronyms)]
        #[repr(u8)]
        enum Role { $($name),* }
        $($(#[$doc])* pub const $name: u32 = (Role::$name as u32 + 1) << 24 | $light;)*
        /// By role. Role 0 is for colours that have none.
        const DARK: &[u32] = &[$($dark),*];
    };
}

roles! {
    WORD = 0x185abd, 0x3a76c9;
    EXCEL = 0x107c41, 0x20824a;
    POWERPOINT = 0xc43e1c, 0xc4502c;
    PDF = 0x7a2e6b, 0xb0569d;
    /// Text and icons on the four colours above.
    ON_ACCENT = 0xffffff, 0xffffff;

    SURFACE = 0xffffff, 0x292929;
    RIBBON = 0xf5f5f5, 0x2f2f2f;
    CANVAS = 0xe6e6e6, 0x141414;
    PANEL = 0xf8f8f8, 0x202020;
    BORDER = 0xd4d4d4, 0x4a4a4a;
    GRID_LINE = 0xe1e1e1, 0x3d3d3d;
    HOVER = 0xe3e3e3, 0x3a3a3a;
    TEXT = 0x242424, 0xe8e8e8;
    MUTED = 0x6b6b6b, 0xa8a8a8;
    FOCUS = 0x0078d4, 0x62b0f2;
    /// Text and icons on [`FOCUS`].
    ON_FOCUS = 0xffffff, 0x101010;
    /// Background and border of a notice that needs attention.
    WARN = 0xfff4ce, 0x4a4326;
    WARN_BORDER = 0xf2d675, 0x6e6232;
    /// A formatting button that is on, such as Bold over bold text.
    PRESSED = 0xc9daf0, 0x35506e;
    /// The chosen row of a list.
    SELECTED = 0xe5f1fb, 0x1f3a52;
    /// Text that says something worked, and a tag's background under it.
    GOOD = 0x107c41, 0x5cc486;
    GOOD_FILL = 0xdff6dd, 0x1d3a28;
    /// Text that says something failed.
    BAD = 0xc42b1c, 0xff8a7a;
    /// What the AI proposes, as in the grid.
    PROPOSED = 0x6929c4, 0xb794f6;
    PROPOSED_FILL = 0xfbf8ff, 0x2c2638;
}

/// Light or dark, as the user picks it in Settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Look {
    #[default]
    Light,
    Dark,
    /// As Windows is set.
    System,
}

/// One look for every window of the app.
static IS_DARK: AtomicBool = AtomicBool::new(false);

pub fn is_dark() -> bool {
    IS_DARK.load(Ordering::Relaxed)
}

/// Uses `look` from the next frame on. True if that changes the colours:
/// the windows then need drawing again.
pub fn set_look(look: Look, system: WindowAppearance) -> bool {
    let dark = match look {
        Look::Light => false,
        Look::Dark => true,
        Look::System => matches!(
            system,
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        ),
    };
    IS_DARK.swap(dark, Ordering::Relaxed) != dark
}

/// Use this in place of `gpui::rgb`.
pub fn rgb(color: u32) -> Rgba {
    gpui::rgb(shown(color, is_dark()))
}

fn shown(color: u32, dark: bool) -> u32 {
    let in_dark = (color >> 24)
        .checked_sub(1)
        .and_then(|role| DARK.get(role as usize));
    match in_dark {
        Some(color) if dark => *color,
        _ => color & 0xff_ffff,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The contrast ratio of WCAG 2.2.
    fn contrast(a: u32, b: u32) -> f64 {
        let light = |c: u32| {
            let part = |shift: u32| {
                let v = f64::from(c >> shift & 255) / 255.0;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0) + 0.05
        };
        let (a, b) = (light(a), light(b));
        a.max(b) / a.min(b)
    }

    #[test]
    fn contrast_is_measured_as_wcag_does() {
        assert!((contrast(0xffffff, 0x000000) - 21.0).abs() < 1e-9);
        // WCAG's well-known "lightest grey that passes on white".
        assert!((contrast(0x767676, 0xffffff) - 4.54).abs() < 0.01);
    }

    #[test]
    fn everything_can_be_read_in_both_looks() {
        for dark in [false, true] {
            let check = |text: u32, back: u32, least: f64| {
                let (t, b) = (shown(text, dark), shown(back, dark));
                let c = contrast(t, b);
                assert!(c >= least, "dark {dark}: {t:06x} on {b:06x} is {c:.2}");
            };
            for back in [SURFACE, PANEL, RIBBON, HOVER, WARN, SELECTED] {
                check(TEXT, back, 7.0);
                check(MUTED, back, 4.0);
            }
            for back in [SURFACE, PANEL] {
                for text in [GOOD, BAD, PROPOSED] {
                    check(text, back, 4.5);
                }
                // Links and icons.
                for text in [FOCUS, WORD, EXCEL, POWERPOINT, PDF] {
                    check(text, back, 3.0);
                }
            }
            check(ON_FOCUS, FOCUS, 4.5);
            check(GOOD, GOOD_FILL, 4.5);
            check(PROPOSED, PROPOSED_FILL, 4.5);
            for back in [WORD, EXCEL, POWERPOINT, PDF] {
                check(ON_ACCENT, back, 4.5);
            }
        }
    }

    #[test]
    fn a_colour_without_a_role_stays_as_it_is() {
        for color in [0x000000, 0xffffff, 0xc00000, 0x242424] {
            assert_eq!(shown(color, true), color);
        }
        assert_eq!(shown(TEXT, false), 0x242424);
        assert_ne!(shown(TEXT, true), 0x242424);
    }
}
