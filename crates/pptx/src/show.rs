//! The set up of the slide show: custom shows in the presentation's part,
//! and the rest in `presProps.xml`.

use std::collections::HashMap;

use ed_model::doc::{Color, Theme};
use ed_model::slides::{
    ColorMap, CustomShow, MAX_SHOW_SLIDES, MAX_SHOWS, ShowKind, ShowRange, ShowSettings, SlideId,
};

use ed_opc::{Package, resolve_target};

use crate::props::{self, Ctx, attrs, toggle, u32v};
use crate::xml::{self, Node};
use crate::{Error, read::r_id};

pub(crate) const SETTINGS_CT: &str =
    "application/vnd.openxmlformats-officedocument.presentationml.presProps+xml";

/// The part with the set up of the show.
pub(crate) fn settings_part(package: &Package, main: &str) -> Option<String> {
    let rels = package.relationships(Some(main)).ok()?;
    let mut rels = rels.into_iter();
    let r = rels.find(|r| !r.external && r.rel_type.ends_with("/presProps"))?;
    resolve_target(Some(main), &r.target).ok()
}

/// The custom shows of a `p:custShowLst`; `slides` by their relationship.
pub(crate) fn read_shows(
    text: &str,
    list: &Node,
    slides: &HashMap<&str, SlideId>,
) -> Vec<CustomShow> {
    let Ok(tree) = xml::Tree::parse(text, list.range(), "") else {
        return Vec::new();
    };
    let mut shows: Vec<CustomShow> = Vec::new();
    for n in &tree.nodes {
        match n.local.as_str() {
            "custShow" if shows.len() < MAX_SHOWS => {
                let a = attrs(text, n);
                let id = u32v(xml::get(&a, "id")).unwrap_or(0);
                if shows.iter().any(|s| s.id == id) {
                    continue;
                }
                let name = xml::get(&a, "name").unwrap_or_default();
                let fits = |c: &char| ed_model::slides::slide_char(*c) && *c != '\n';
                shows.push(CustomShow {
                    id,
                    name: name.chars().filter(fits).collect(),
                    slides: Vec::new(),
                });
            }
            "sld" => {
                let id = r_id(text, n).and_then(|r| slides.get(r.as_str()).copied());
                if let (Some(id), Some(show)) = (id, shows.last_mut())
                    && show.slides.len() < MAX_SHOW_SLIDES
                {
                    show.slides.push(id);
                }
            }
            _ => {}
        }
    }
    shows
}

/// The markup of the custom shows; empty without any.
pub(crate) fn shows_xml(shows: &[CustomShow], rel: impl Fn(SlideId) -> Option<String>) -> String {
    if shows.is_empty() {
        return String::new();
    }
    let mut out = String::from("<p:custShowLst>");
    for s in shows {
        out.push_str(&format!(
            r#"<p:custShow name="{}" id="{}"><p:sldLst>"#,
            xml::escape_attr(&s.name),
            s.id
        ));
        for id in s.slides.iter().filter_map(|id| rel(*id)) {
            out.push_str(&format!(r#"<p:sld r:id="{}"/>"#, xml::escape_attr(&id)));
        }
        out.push_str("</p:sldLst></p:custShow>");
    }
    out.push_str("</p:custShowLst>");
    out
}

/// Reads `p:showPr` from the text of `presProps.xml` into `show`.
pub(crate) fn read_settings(text: &str, show: &mut ShowSettings) -> Option<()> {
    let root = xml::root(text, "").ok()?;
    let children = xml::children(text, &root, "").ok()?;
    let node = children.iter().find(|c| c.local == "showPr")?;
    let a = attrs(text, node);
    let on = |name, or| toggle(xml::get(&a, name)).unwrap_or(or);
    show.again = on("loop", false);
    show.narration = on("showNarration", false);
    show.animation = on("showAnimation", true);
    show.timings = on("useTimings", true);
    for c in xml::children(text, node, "").ok()? {
        let a = attrs(text, &c);
        let number = |name| u32v(xml::get(&a, name));
        match c.local.as_str() {
            "present" => show.kind = ShowKind::Speaker,
            "browse" => show.kind = ShowKind::Window,
            "kiosk" => show.kind = ShowKind::Kiosk,
            "sldAll" => show.range = ShowRange::All,
            "sldRg" => {
                if let (Some(first), Some(last)) = (number("st"), number("end")) {
                    show.range = ShowRange::Slides(first, last);
                }
            }
            "custShow" => {
                if let Some(id) = number("id") {
                    show.range = ShowRange::Custom(id);
                }
            }
            "penClr" => {
                let ctx = Ctx {
                    theme: &Theme::default(),
                    map: ColorMap::default(),
                    rels: &[],
                    part: "",
                    slides: &HashMap::new(),
                };
                let inside = xml::children(text, &c, "").ok()?;
                let color = inside.first().map(|n| n.text(text));
                if let Some(color) = color.and_then(|t| props::read_color(t, &ctx)) {
                    show.pen = color;
                }
            }
            _ => {}
        }
    }
    Some(())
}

/// The text of `presProps.xml` with this set up.
pub(crate) fn write_settings(text: &str, show: &ShowSettings) -> Result<String, Error> {
    const PART: &str = "presProps.xml";
    let root = xml::root(text, PART)?;
    let children = xml::children(text, &root, PART)?;
    let old = children.iter().find(|c| c.local == "showPr");
    let flag = |v: bool| if v { "1" } else { "0" };
    let kind = match show.kind {
        ShowKind::Speaker => "<p:present/>",
        ShowKind::Window => "<p:browse/>",
        ShowKind::Kiosk => "<p:kiosk/>",
    };
    let range = match show.range {
        ShowRange::Slides(first, last) => format!(r#"<p:sldRg st="{first}" end="{last}"/>"#),
        ShowRange::Custom(id) if show.show(id).is_some() => format!(r#"<p:custShow id="{id}"/>"#),
        _ => "<p:sldAll/>".into(),
    };
    // What PowerPoint keeps besides stays.
    let rest = match old {
        Some(n) => xml::children(text, n, PART)?
            .iter()
            .filter(|c| c.local == "extLst")
            .map(|c| c.text(text))
            .collect(),
        None => String::new(),
    };
    let new = format!(
        r#"<p:showPr{} showNarration="{}"{}{}>{kind}{range}<p:penClr>{}</p:penClr>{rest}</p:showPr>"#,
        if show.again { r#" loop="1""# } else { "" },
        flag(show.narration),
        if show.animation {
            ""
        } else {
            r#" showAnimation="0""#
        },
        if show.timings {
            ""
        } else {
            r#" useTimings="0""#
        },
        pen(&show.pen),
    );
    if let Some(n) = old {
        return Ok(xml::splice(text, vec![(n.range(), new)]));
    }
    // In the order of the format it comes after these.
    let before = ["htmlPubPr", "webPr", "prnPr"];
    let last = children
        .iter()
        .rfind(|c| before.contains(&c.local.as_str()));
    if root.empty {
        let tag = xml::open_tag(root.tag(text));
        let name = xml::tag_name(root.tag(text));
        let whole = format!("{tag}{new}</{name}>");
        return Ok(xml::splice(text, vec![(root.range(), whole)]));
    }
    let at = last.map_or(root.tag_end, |c| c.end);
    Ok(xml::splice(text, vec![(at..at, new)]))
}

fn pen(c: &Color) -> String {
    props::color_xml(c)
}

/// A new `presProps.xml`.
pub(crate) const EMPTY: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:presentationPr xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"></p:presentationPr>"#;

#[cfg(test)]
#[path = "show_tests.rs"]
mod tests;
