//! The theme part: colours and fonts that styles and runs refer to.

use ed_model::doc::{Theme, ThemeFonts};

use crate::Error;
use crate::drawing::A_NS;
use crate::xml::{self, Tree};

pub(crate) const THEME_CT: &str = "application/vnd.openxmlformats-officedocument.theme+xml";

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
        theme.color_name = xml::attr(text, &tree.nodes[scheme], "name").unwrap_or_default();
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
        theme.font_name = xml::attr(text, &tree.nodes[fonts], "name").unwrap_or_default();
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

/// The fills, lines and effects of a new theme: plain ones, since Word
/// wants three of each.
const FORMATS: &str = r#"<a:fmtScheme name="Office"><a:fillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:fillStyleLst><a:lnStyleLst><a:ln w="6350" cap="flat" cmpd="sng" algn="ctr"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:prstDash val="solid"/><a:miter lim="800000"/></a:ln><a:ln w="12700" cap="flat" cmpd="sng" algn="ctr"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:prstDash val="solid"/><a:miter lim="800000"/></a:ln><a:ln w="19050" cap="flat" cmpd="sng" algn="ctr"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:prstDash val="solid"/><a:miter lim="800000"/></a:ln></a:lnStyleLst><a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst><a:bgFillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:bgFillStyleLst></a:fmtScheme>"#;

/// A theme part for a document that has none.
pub(crate) fn new(theme: &Theme) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<a:theme xmlns:a=\"{A_NS}\" name=\"Office Theme\"><a:themeElements>{}{}{FORMATS}</a:themeElements></a:theme>",
        colors(theme),
        fonts(theme)
    )
}

fn colors(theme: &Theme) -> String {
    let all = SLOTS.iter().zip(theme.colors);
    let all = all.map(|(slot, c)| format!("<a:{slot}><a:srgbClr val=\"{c:06X}\"/></a:{slot}>"));
    let name = xml::escape_attr(&theme.color_name);
    let all: String = all.collect();
    format!("<a:clrScheme name=\"{name}\">{all}</a:clrScheme>")
}

fn fonts(theme: &Theme) -> String {
    let group = |tag: &str, f: &ThemeFonts| {
        let face =
            |tag: &str, face: &str| format!("<a:{tag} typeface=\"{}\"/>", xml::escape_attr(face));
        let scripts = f.scripts.iter().map(|(script, face)| {
            format!(
                "<a:font script=\"{}\" typeface=\"{}\"/>",
                xml::escape_attr(script),
                xml::escape_attr(face)
            )
        });
        let scripts: String = scripts.collect();
        format!(
            "<a:{tag}>{}{}{}{scripts}</a:{tag}>",
            face("latin", &f.latin),
            face("ea", &f.east_asia),
            face("cs", &f.cs)
        )
    };
    format!(
        "<a:fontScheme name=\"{}\">{}{}</a:fontScheme>",
        xml::escape_attr(&theme.font_name),
        group("majorFont", &theme.major),
        group("minorFont", &theme.minor)
    )
}

/// The theme part with other colours or fonts; its effects stay.
pub(crate) fn patch(text: &str, was: &Theme, now: &Theme, part: &str) -> Result<String, Error> {
    let tree = Tree::parse(text, 0..text.len(), part)?;
    let Some(&root) = tree.top.first() else {
        return Ok(new(now));
    };
    let colored = (was.colors, &was.color_name) != (now.colors, &now.color_name);
    let set = |t: &Theme| (t.major.clone(), t.minor.clone(), t.font_name.clone());
    let lettered = set(was) != set(now);
    let mut edits = Vec::new();
    for (name, changed, markup) in [
        ("clrScheme", colored, colors(now)),
        ("fontScheme", lettered, fonts(now)),
    ] {
        if !changed {
            continue;
        }
        let Some(at) = tree.find(root, name) else {
            return Ok(new(now));
        };
        // The part may use another prefix.
        let markup = markup.replacen(" name=", &format!(" xmlns:a=\"{A_NS}\" name="), 1);
        edits.push((tree.nodes[at].range(), markup));
    }
    Ok(xml::splice(text, edits))
}
