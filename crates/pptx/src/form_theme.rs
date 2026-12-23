//! The fills, lines and shadows of a theme, which the styles of shapes name
//! by number.

use std::collections::HashMap;

use ed_model::doc::{Emu, Theme};
use ed_model::slides::{ColorChange, ColorMap, ShadowSetting, ThemeFill};

use crate::look::read_shadow;
use crate::props::Ctx;
use crate::xml::{self, Tree};

/// More stops than any theme has.
const MOST_STOPS: usize = 64;

pub(crate) fn read(text: &str, tree: &Tree, theme: &mut Theme) {
    let Some(formats) = tree.nodes.iter().position(|n| n.local == "fmtScheme") else {
        return;
    };
    let colors = theme.clone();
    let ctx = &Ctx {
        theme: &colors,
        map: ColorMap::default(),
        rels: &[],
        part: "",
        slides: &HashMap::new(),
    };
    let to = &mut theme.effects;
    to.name = xml::attr(text, &tree.nodes[formats], "name").unwrap_or_default();
    let list = |name: &str| {
        let mut all = tree.nodes[formats].children.iter();
        all.find(|c| tree.nodes[**c].local == name)
            .map_or(&[][..], |c| &tree.nodes[*c].children)
    };
    let number = |i: usize, name: &str| {
        let v = xml::attr(text, &tree.nodes[i], name)?;
        v.parse::<i64>().ok()
    };
    for (i, width) in list("lnStyleLst").iter().zip(&mut to.lines) {
        *width = number(*i, "w").unwrap_or(9525).clamp(0, 20_116_800) as Emu;
    }
    for (i, shadow) in list("effectStyleLst").iter().zip(&mut to.shadows) {
        let effects = tree.children(*i).find(|n| n.local == "effectLst");
        *shadow = match effects.and_then(|n| read_shadow(n.text(text), ctx)) {
            Some(ShadowSetting::On(s)) => Some(s),
            _ => None,
        };
    }
    let color = |i: usize| -> Vec<ColorChange> {
        let change = |c: &usize| {
            let v = number(*c, "val")?.clamp(-1_000_000, 1_000_000) as i32;
            Some(match tree.nodes[*c].local.as_str() {
                "lumMod" => ColorChange::LumMod(v),
                "lumOff" => ColorChange::LumOff(v),
                "satMod" => ColorChange::SatMod(v),
                "satOff" => ColorChange::SatOff(v),
                "tint" => ColorChange::Tint(v),
                "shade" => ColorChange::Shade(v),
                _ => return None,
            })
        };
        let first = tree.nodes[i].children.first();
        let changes = first.map_or(&[][..], |c| &tree.nodes[*c].children);
        changes.iter().filter_map(change).take(16).collect()
    };
    let fill = |i: &usize| {
        let mut out = ThemeFill::default();
        match tree.nodes[*i].local.as_str() {
            "solidFill" => out.stops.push((0, color(*i))),
            "gradFill" => {
                for c in &tree.nodes[*i].children {
                    match tree.nodes[*c].local.as_str() {
                        "gsLst" => {
                            for s in tree.nodes[*c].children.iter().take(MOST_STOPS) {
                                let at = number(*s, "pos").unwrap_or(0).clamp(0, 100_000);
                                out.stops.push((at as u32, color(*s)));
                            }
                        }
                        "lin" => {
                            out.angle = number(*c, "ang").unwrap_or(0).rem_euclid(21_600_000) as i32
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        out
    };
    to.fills = list("fillStyleLst").iter().take(3).map(fill).collect();
}
