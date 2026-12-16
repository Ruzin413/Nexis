//! The theme part: colours and fonts that styles and runs refer to.

use ed_model::doc::{Theme, ThemeFonts};

use crate::Error;
use crate::xml::{self, Tree};

const SLOTS: [&str; 12] = [
    "dk1", "lt1", "dk2", "lt2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6",
    "hlink", "folHlink",
];

pub(crate) fn read(text: &str, part: &str) -> Result<Theme, Error> {
    let mut theme = Theme::default();
    let tree = Tree::parse(text, 0..text.len(), part)?;
    let Some(&root) = tree.top.first() else {
        return Ok(theme);
    };
    if let Some(scheme) = tree.find(root, "clrScheme") {
        for c in tree.children(scheme) {
            let Some(slot) = SLOTS.iter().position(|s| *s == c.local) else {
                continue;
            };
            let Some(&inner) = c.children.first() else {
                continue;
            };
            let n = &tree.nodes[inner];
            let value = match n.local.as_str() {
                "srgbClr" => xml::attr(text, n, "val"),
                "sysClr" => xml::attr(text, n, "lastClr"),
                _ => None,
            };
            if let Some(v) = value.and_then(|v| u32::from_str_radix(&v, 16).ok()) {
                theme.colors[slot] = v & 0xFF_FFFF;
            }
        }
    }
    if let Some(fonts) = tree.find(root, "fontScheme") {
        for (name, target) in [
            ("majorFont", &mut theme.major),
            ("minorFont", &mut theme.minor),
        ] {
            let Some(group) = tree.children(fonts).position(|c| c.local == name) else {
                continue;
            };
            let group = tree.nodes[fonts].children[group];
            let mut f = ThemeFonts::default();
            for c in tree.children(group) {
                let face = xml::attr(text, c, "typeface").unwrap_or_default();
                match c.local.as_str() {
                    "latin" => f.latin = face,
                    "ea" => f.east_asia = face,
                    "cs" => f.cs = face,
                    "font" => {
                        if let Some(script) = xml::attr(text, c, "script") {
                            f.scripts.insert(script, face);
                        }
                    }
                    _ => {}
                }
            }
            *target = f;
        }
    }
    Ok(theme)
}
