//! `theme1.xml`: colors, fonts and effects, read whole and written back with
//! only what changed.

use ed_model::doc::{Color, Effects, Theme, ThemeFonts};
use ed_model::sheet::{ThemeFace, face_of};
use ed_model::slides::Shadow;

use crate::Error;
use crate::xml::{self, Node};

pub(crate) const CT: &str = "application/vnd.openxmlformats-officedocument.theme+xml";
pub(crate) const FILE: &str = "theme/theme1.xml";
const PART: &str = "theme";
const A_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
/// As much as a line or a shadow may measure.
const MOST: i64 = 20_116_800;
const OPAQUE: u32 = 100_000;
const SLOTS: [&str; 12] = [
    "dk1", "lt1", "dk2", "lt2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6",
    "hlink", "folHlink",
];

fn child(text: &str, node: &Node, name: &str) -> Result<Option<Node>, Error> {
    let all = xml::children(text, node, PART)?;
    Ok(all.into_iter().find(|c| c.local == name))
}

fn attr(text: &str, node: &Node, name: &str) -> Result<Option<String>, Error> {
    let all = xml::tag_attrs(node.tag(text), PART)?;
    Ok(xml::get(&all, name).map(str::to_owned))
}

fn number(text: &str, node: &Node, name: &str) -> Result<Option<i64>, Error> {
    Ok(attr(text, node, name)?.and_then(|v| v.trim().parse().ok()))
}

pub(crate) fn read(text: &str) -> Result<Theme, Error> {
    let mut theme = Theme::default();
    let root = xml::root(text, PART)?;
    if let Some(name) = attr(text, &root, "name")? {
        theme.name = name;
    }
    let Some(parts) = child(text, &root, "themeElements")? else {
        return Ok(theme);
    };
    for part in xml::children(text, &parts, PART)? {
        let name = attr(text, &part, "name")?.unwrap_or_default();
        match part.local.as_str() {
            "clrScheme" => {
                theme.color_name = name;
                for c in xml::children(text, &part, PART)? {
                    let slot = SLOTS.iter().position(|s| *s == c.local);
                    let color = rgb_in(text, &c)?;
                    if let (Some(slot), Some((rgb, _))) = (slot, color) {
                        theme.colors[slot] = rgb;
                    }
                }
            }
            "fontScheme" => {
                theme.font_name = name;
                for group in xml::children(text, &part, PART)? {
                    match group.local.as_str() {
                        "majorFont" => theme.major = fonts_in(text, &group)?,
                        "minorFont" => theme.minor = fonts_in(text, &group)?,
                        _ => {}
                    }
                }
            }
            "fmtScheme" => {
                theme.effects.name = name;
                read_effects(text, &part, &mut theme.effects)?;
            }
            _ => {}
        }
    }
    Ok(theme)
}

/// The color in an element, and how opaque it is.
fn rgb_in(text: &str, node: &Node) -> Result<Option<(u32, u32)>, Error> {
    let Some(value) = xml::children(text, node, PART)?.into_iter().next() else {
        return Ok(None);
    };
    let hex = match value.local.as_str() {
        "srgbClr" => attr(text, &value, "val")?,
        "sysClr" => attr(text, &value, "lastClr")?,
        _ => None,
    };
    let Some(rgb) = hex.and_then(|h| u32::from_str_radix(&h, 16).ok()) else {
        return Ok(None);
    };
    let alpha = match child(text, &value, "alpha")? {
        Some(a) => number(text, &a, "val")?,
        None => None,
    };
    let alpha = alpha.map_or(OPAQUE, |a| a.clamp(0, i64::from(OPAQUE)) as u32);
    Ok(Some((rgb & 0xFF_FFFF, alpha)))
}

fn fonts_in(text: &str, group: &Node) -> Result<ThemeFonts, Error> {
    let mut out = ThemeFonts::default();
    for c in xml::children(text, group, PART)? {
        let face = attr(text, &c, "typeface")?.unwrap_or_default();
        match c.local.as_str() {
            "latin" => out.latin = face,
            "ea" => out.east_asia = face,
            "cs" => out.cs = face,
            "font" => {
                if let Some(script) = attr(text, &c, "script")? {
                    out.scripts.insert(script, face);
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

fn read_effects(text: &str, formats: &Node, to: &mut Effects) -> Result<(), Error> {
    if let Some(lines) = child(text, formats, "lnStyleLst")? {
        for (line, width) in xml::children(text, &lines, PART)?.iter().zip(&mut to.lines) {
            *width = number(text, line, "w")?.unwrap_or(9525).clamp(0, MOST);
        }
    }
    if let Some(styles) = child(text, formats, "effectStyleLst")? {
        for (style, shadow) in xml::children(text, &styles, PART)?
            .iter()
            .zip(&mut to.shadows)
        {
            let list = child(text, style, "effectLst")?;
            let cast = list.map(|l| child(text, &l, "outerShdw")).transpose()?;
            *shadow = cast.flatten().map(|s| shadow_in(text, &s)).transpose()?;
        }
    }
    Ok(())
}

fn shadow_in(text: &str, node: &Node) -> Result<Shadow, Error> {
    let size =
        |name| -> Result<i64, Error> { Ok(number(text, node, name)?.unwrap_or(0).clamp(0, MOST)) };
    let (rgb, alpha) = rgb_in(text, node)?.unwrap_or((0, OPAQUE));
    Ok(Shadow {
        color: Color::Rgb(rgb),
        alpha,
        blur: size("blurRad")?,
        distance: size("dist")?,
        direction: (number(text, node, "dir")?.unwrap_or(0) % 21_600_000) as i32,
    })
}

/// A theme part for a workbook that has none.
pub(crate) fn new(theme: &Theme) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n\
<a:theme xmlns:a=\"{A_NS}\" name=\"{}\"><a:themeElements>{}{}{}</a:themeElements></a:theme>",
        xml::escape_attr(&theme.name),
        colors(theme),
        fonts(theme),
        formats(&theme.effects)
    )
}

/// The part with what changed; the rest stays.
pub(crate) fn patch(text: &str, was: &Theme, now: &Theme) -> Result<String, Error> {
    let root = xml::root(text, PART)?;
    let Some(parts) = child(text, &root, "themeElements")? else {
        return Ok(new(now));
    };
    let mut edits = Vec::new();
    if was.name != now.name {
        let tag = root.tag(text);
        let named = xml::set_attrs(tag, &[("name", Some(&now.name))], PART)?;
        edits.push((root.start..root.tag_end, named));
    }
    let colored = (was.colors, &was.color_name) != (now.colors, &now.color_name);
    let lettered =
        (&was.major, &was.minor, &was.font_name) != (&now.major, &now.minor, &now.font_name);
    for (name, changed, markup) in [
        ("clrScheme", colored, colors(now)),
        ("fontScheme", lettered, fonts(now)),
        (
            "fmtScheme",
            was.effects != now.effects,
            formats(&now.effects),
        ),
    ] {
        if !changed {
            continue;
        }
        let Some(old) = child(text, &parts, name)? else {
            return Ok(new(now));
        };
        // The part may use another prefix.
        let markup = markup.replacen(" name=", &format!(" xmlns:a=\"{A_NS}\" name="), 1);
        edits.push((old.range(), markup));
    }
    Ok(xml::splice(text, edits))
}

fn colors(theme: &Theme) -> String {
    let all = SLOTS.iter().zip(theme.colors);
    let all = all.map(|(slot, c)| format!("<a:{slot}><a:srgbClr val=\"{c:06X}\"/></a:{slot}>"));
    let all: String = all.collect();
    let name = xml::escape_attr(&theme.color_name);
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

/// Fills, lines and effects: Excel wants three of each.
fn formats(e: &Effects) -> String {
    const FILL: &str = "<a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>";
    let fills = FILL.repeat(3);
    let lines = e.lines.map(|w| {
        format!(
            "<a:ln w=\"{}\" cap=\"flat\" cmpd=\"sng\" algn=\"ctr\">{FILL}<a:prstDash val=\"solid\"/>\
<a:miter lim=\"800000\"/></a:ln>",
            w.clamp(0, MOST)
        )
    });
    let shadows = e.shadows.each_ref().map(|s| {
        let s = s.as_ref().map(shadow).unwrap_or_default();
        format!("<a:effectStyle><a:effectLst>{s}</a:effectLst></a:effectStyle>")
    });
    format!(
        "<a:fmtScheme name=\"{}\"><a:fillStyleLst>{fills}</a:fillStyleLst>\
<a:lnStyleLst>{}</a:lnStyleLst><a:effectStyleLst>{}</a:effectStyleLst>\
<a:bgFillStyleLst>{fills}</a:bgFillStyleLst></a:fmtScheme>",
        xml::escape_attr(&e.name),
        lines.concat(),
        shadows.concat()
    )
}

fn shadow(s: &Shadow) -> String {
    let rgb = match s.color {
        Color::Rgb(rgb) => rgb,
        _ => 0,
    };
    format!(
        "<a:outerShdw blurRad=\"{}\" dist=\"{}\" dir=\"{}\" algn=\"ctr\" rotWithShape=\"0\">\
<a:srgbClr val=\"{rgb:06X}\"><a:alpha val=\"{}\"/></a:srgbClr></a:outerShdw>",
        s.blur.clamp(0, MOST),
        s.distance.clamp(0, MOST),
        s.direction.rem_euclid(21_600_000),
        s.alpha.min(OPAQUE)
    )
}

/// `text`, a part with fonts, in which those of the theme have the names
/// that they have in `now`. `None` when none does.
pub(crate) fn rename_faces(text: &str, was: &Theme, now: &Theme) -> Result<Option<String>, Error> {
    let same = |face| face_of(was, face) == face_of(now, face);
    if same(ThemeFace::Major) && same(ThemeFace::Minor) || !text.contains("scheme") {
        return Ok(None);
    }
    let mut edits = Vec::new();
    let root = xml::root(text, PART)?;
    find_faces(text, &root, 0, &mut |scheme, name| {
        let face = match xml::get(&xml::tag_attrs(scheme.tag(text), PART)?, "val") {
            Some("major") => ThemeFace::Major,
            Some("minor") => ThemeFace::Minor,
            _ => return Ok(()),
        };
        let attrs = xml::tag_attrs(name.tag(text), PART)?;
        if xml::get(&attrs, "val") == Some(face_of(was, face)) {
            let new = [("val", Some(face_of(now, face)))];
            let tag = xml::set_attrs(name.tag(text), &new, PART)?;
            edits.push((name.start..name.tag_end, tag));
        }
        Ok(())
    })?;
    Ok((!edits.is_empty()).then(|| xml::splice(text, edits)))
}

/// Calls `f` with every `<scheme>` and the name of its font.
fn find_faces(
    text: &str,
    node: &Node,
    deep: usize,
    f: &mut dyn FnMut(&Node, &Node) -> Result<(), Error>,
) -> Result<(), Error> {
    let children = xml::children(text, node, PART)?;
    let named = |c: &&Node| matches!(c.local.as_str(), "name" | "rFont");
    if let Some(scheme) = children.iter().find(|c| c.local == "scheme") {
        return match children.iter().find(named) {
            Some(name) => f(scheme, name),
            None => Ok(()),
        };
    }
    for c in children.iter().filter(|c| deep < 4 && !c.empty) {
        if c.local != "t" {
            find_faces(text, c, deep + 1, f)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed_model::doc::THEMES;
    use proptest::prelude::*;

    #[test]
    fn a_theme_comes_back_from_its_own_part() {
        for set in &THEMES {
            let mut theme = Theme::default().with_all(set);
            theme.minor.scripts.insert("Deva".into(), "Mangal".into());
            theme.minor.cs = "Nirmala UI & Co".into();
            assert_eq!(read(&new(&theme)).unwrap(), theme, "{}", set.name);
        }
    }

    #[test]
    fn a_patch_leaves_alone_what_did_not_change() {
        let was = Theme::default();
        let text = new(&was).replace(
            "</a:themeElements>",
            "</a:themeElements><a:extLst><a:ext uri=\"x\"/></a:extLst>",
        );
        let now = was.with_fonts("Mine", "Georgia", "Mangal");
        let patched = patch(&text, &was, &now).unwrap();
        assert_eq!(read(&patched).unwrap(), now);
        assert!(patched.contains("<a:ext uri=\"x\"/>"));
        assert!(patched.contains(&colors(&was)));
        assert_eq!(patch(&text, &was, &was).unwrap(), text);
    }

    #[test]
    fn only_fonts_of_the_theme_get_its_new_names() {
        let was = Theme::default();
        let now = was.with_fonts("Mine", "Georgia", "Mangal");
        let text = "<sst><si><r><rPr><rFont val=\"Calibri\"/><scheme val=\"minor\"/></rPr><t>a</t></r>\
<r><rPr><rFont val=\"Calibri\"/></rPr><t>b</t></r></si></sst>";
        let new = rename_faces(text, &was, &now).unwrap().unwrap();
        assert_eq!(new.matches("Mangal").count(), 1);
        assert_eq!(new.matches("Calibri").count(), 1);
        assert_eq!(rename_faces(text, &was, &was).unwrap(), None);
    }

    proptest! {
        #[test]
        fn damaged_themes_do_not_panic(cut in 0usize..3000, junk in ".{0,20}") {
            let text = new(&Theme::default());
            let at = (0..=cut.min(text.len())).rev().find(|i| text.is_char_boundary(*i)).unwrap();
            let broken = format!("{}{junk}{}", &text[..at], &text[(at + 3).min(text.len())..]);
            let _ = read(&broken);
            let _ = patch(&broken, &Theme::default(), &Theme::default().with_effects(3));
            let _ = rename_faces(&broken, &Theme::default(), &Theme::default().with_fonts("a", "b", "c"));
        }
    }
}
