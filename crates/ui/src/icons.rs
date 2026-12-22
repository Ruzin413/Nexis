//! The logo and Lucide icons (ISC licence, see `icons/LICENSE`), embedded in
//! the program.

use std::borrow::Cow;

use gpui::{AssetSource, Result, SharedString, Styled, Svg, px, svg};

use crate::theme::rgb;

pub struct Icons;

/// Asset path of the Nexis logo, for `gpui::img`.
pub const LOGO: &str = "nexis.png";

/// Path and content of every file in `icons/`, sorted by path. To add an
/// icon, put its file there.
const ICONS: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/icons.rs"));

fn bytes(path: &str) -> Option<&'static [u8]> {
    if path == LOGO {
        return Some(include_bytes!("../../../assets/brand/nexis-192.png"));
    }
    let at = ICONS.binary_search_by(|(name, _)| (*name).cmp(path)).ok()?;
    Some(ICONS[at].1)
}

impl AssetSource for Icons {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(bytes(path).map(Cow::Borrowed))
    }
    fn list(&self, _: &str) -> Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

pub fn icon(name: &str, size: f32, color: u32) -> Svg {
    svg()
        .path(format!("icons/{name}.svg"))
        .size(px(size))
        .flex_none()
        .text_color(rgb(color))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_is_found() {
        assert!(ICONS.len() > 80);
        assert!(ICONS.is_sorted_by_key(|i| i.0));
        for (path, svg) in ICONS {
            assert_eq!(bytes(path), Some(*svg));
            let text = std::str::from_utf8(svg).unwrap();
            assert!(text.contains("<svg"), "{path}");
        }
        assert!(bytes(LOGO).is_some());
        assert_eq!(bytes("icons/none.svg"), None);
    }
}
