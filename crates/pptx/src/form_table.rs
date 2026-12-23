//! The table styles a file brings with it (`tableStyles.xml`). Those of the
//! gallery are known by their ids alone.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use ed_model::doc::{Color, Theme};
use ed_model::slides::{
    ColorChange, ColorMap, OPAQUE, TableArea, TableEdge, TableInk, TablePart, TableStyle,
};

use crate::Error;
use crate::props::{Ctx, read_color, toggle};
use crate::xml::{self, Tree};

/// More styles and more changes of a color than any file has.
const MOST_STYLES: usize = 1000;
const MOST_CHANGES: usize = 16;

const AREAS: [(&str, TableArea); 13] = [
    ("wholeTbl", TableArea::Whole),
    ("band1H", TableArea::Band1H),
    ("band2H", TableArea::Band2H),
    ("band1V", TableArea::Band1V),
    ("band2V", TableArea::Band2V),
    ("lastCol", TableArea::LastColumn),
    ("firstCol", TableArea::FirstColumn),
    ("lastRow", TableArea::LastRow),
    ("firstRow", TableArea::FirstRow),
    ("seCell", TableArea::BottomRight),
    ("swCell", TableArea::BottomLeft),
    ("neCell", TableArea::TopRight),
    ("nwCell", TableArea::TopLeft),
];

struct Reading<'a> {
    text: &'a str,
    tree: Tree,
    theme: Theme,
}

/// The styles in the text of the part, by their ids.
pub(crate) fn read(text: &str, part: &str) -> Result<BTreeMap<String, Arc<TableStyle>>, Error> {
    let r = Reading {
        text,
        tree: Tree::parse(text, 0..text.len(), part)?,
        theme: Theme::default(),
    };
    let styles = r.tree.nodes.iter().enumerate();
    let styles = styles.filter(|(_, n)| n.local == "tblStyle");
    Ok(styles
        .take(MOST_STYLES)
        .filter_map(|(i, n)| Some((xml::attr(text, n, "styleId")?, Arc::new(r.style(i)))))
        .collect())
}

impl Reading<'_> {
    fn name(&self, i: usize) -> &str {
        &self.tree.nodes[i].local
    }

    fn kids(&self, i: usize) -> &[usize] {
        &self.tree.nodes[i].children
    }

    fn kid(&self, i: usize, name: &str) -> Option<usize> {
        self.kids(i).iter().copied().find(|k| self.name(*k) == name)
    }

    fn number(&self, i: usize, name: &str) -> Option<i64> {
        let v = xml::attr(self.text, &self.tree.nodes[i], name)?;
        v.trim().parse().ok()
    }

    fn style(&self, i: usize) -> TableStyle {
        let mut s = TableStyle::default();
        for (name, area) in AREAS {
            if let Some(k) = self.kid(i, name) {
                s.parts[area as usize] = self.part(k);
            }
        }
        s.back = self.kid(i, "tblBg").and_then(|b| {
            if let Some(f) = self.kid(b, "fillRef") {
                let number = self.number(f, "idx")?.clamp(0, 1000) as u32;
                return Some((number, self.ink(*self.kids(f).first()?)?));
            }
            Some((1, self.fill(self.kid(b, "fill")?)?))
        });
        s
    }

    fn part(&self, i: usize) -> TablePart {
        let mut p = TablePart::default();
        if let Some(t) = self.kid(i, "tcTxStyle") {
            let on = |name| {
                let v = xml::attr(self.text, &self.tree.nodes[t], name)?;
                match v.as_str() {
                    "on" => Some(true),
                    "off" => Some(false),
                    v => toggle(Some(v)),
                }
            };
            (p.bold, p.italic) = (on("b"), on("i"));
            // The color stands beside the font, which has one too.
            p.text = self.kids(t).iter().find_map(|k| self.ink(*k));
        }
        let Some(s) = self.kid(i, "tcStyle") else {
            return p;
        };
        if let Some(f) = self.kid(s, "fill") {
            p.fill = Some(self.fill(f));
        } else if let Some(f) = self.kid(s, "fillRef") {
            let ink = || self.ink(*self.kids(f).first()?);
            p.fill = match self.number(f, "idx") {
                None | Some(0) => Some(None),
                _ => Some(ink()),
            };
        }
        if let Some(b) = self.kid(s, "tcBdr") {
            let edge = |name| self.edge(self.kid(b, name)?);
            p.left = edge("left");
            p.right = edge("right");
            p.top = edge("top");
            p.bottom = edge("bottom");
            p.inside_h = edge("insideH");
            p.inside_v = edge("insideV");
        }
        p
    }

    /// The color inside `a:fill`; of a gradient the first one.
    fn fill(&self, i: usize) -> Option<TableInk> {
        let kind = *self.kids(i).first()?;
        match self.name(kind) {
            "solidFill" => self.ink(*self.kids(kind).first()?),
            "gradFill" => {
                let stop = *self.kids(self.kid(kind, "gsLst")?).first()?;
                self.ink(*self.kids(stop).first()?)
            }
            _ => None,
        }
    }

    fn edge(&self, i: usize) -> Option<TableEdge> {
        let line = *self.kids(i).first()?;
        if self.name(line) == "lnRef" {
            return Some(match self.number(line, "idx")? {
                n @ 1..=1000 => TableEdge::Theme(n as u32, self.ink(*self.kids(line).first()?)?),
                _ => TableEdge::None,
            });
        }
        if self.kid(line, "noFill").is_some() {
            return Some(TableEdge::None);
        }
        let ink = self.ink(*self.kids(self.kid(line, "solidFill")?).first()?)?;
        let kind = xml::attr(self.text, &self.tree.nodes[line], "cmpd");
        Some(TableEdge::Line {
            width: self.number(line, "w").unwrap_or(9525).clamp(0, 20_116_800),
            double: kind.as_deref() == Some("dbl"),
            ink,
        })
    }

    /// A color with its changes kept apart: they follow another theme.
    fn ink(&self, i: usize) -> Option<TableInk> {
        let node = &self.tree.nodes[i];
        let ctx = Ctx {
            theme: &self.theme,
            map: ColorMap::default(),
            rels: &[],
            part: "",
            slides: &HashMap::new(),
        };
        let mut ink = TableInk {
            color: Color::Rgb(0),
            changes: Vec::new(),
            alpha: OPAQUE,
        };
        for k in self.kids(i).iter().take(MOST_CHANGES) {
            let Some(v) = self.number(*k, "val") else {
                continue;
            };
            let v = v.clamp(-1_000_000, 1_000_000) as i32;
            ink.changes.push(match self.name(*k) {
                "lumMod" => ColorChange::LumMod(v),
                "lumOff" => ColorChange::LumOff(v),
                "satMod" => ColorChange::SatMod(v),
                "satOff" => ColorChange::SatOff(v),
                "tint" => ColorChange::Tint(v),
                "shade" => ColorChange::Shade(v),
                "alpha" => {
                    ink.alpha = v.clamp(0, OPAQUE as i32) as u32;
                    continue;
                }
                _ => continue,
            });
        }
        // The element without what is in it.
        let bare = match node.empty {
            true => node.text(self.text).to_string(),
            false => {
                let tag = node.tag(self.text);
                format!("{}/>", tag.trim_end_matches('>'))
            }
        };
        ink.color = read_color(&bare, &ctx)?;
        Some(ink)
    }
}

#[cfg(test)]
#[path = "form_table_tests.rs"]
mod tests;
