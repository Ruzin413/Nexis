//! Transitions by a key: the element's name with its settings, such as
//! `split orient=vert dir=in`. Every key of the gallery has its element
//! here, and the newer ones the namespace they need.

use crate::xml::{self, Node};

const P14: &str = "http://schemas.microsoft.com/office/powerpoint/2010/main";
const P15: &str = "http://schemas.microsoft.com/office/powerpoint/2012/main";
const P159: &str = "http://schemas.microsoft.com/office/powerpoint/2015/09/main";

const FIRST: [&str; 21] = [
    "blinds",
    "checker",
    "circle",
    "dissolve",
    "comb",
    "cover",
    "cut",
    "diamond",
    "fade",
    "newsflash",
    "plus",
    "pull",
    "push",
    "random",
    "randomBar",
    "split",
    "strips",
    "wedge",
    "wheel",
    "wipe",
    "zoom",
];
const SECOND: [&str; 18] = [
    "vortex",
    "switch",
    "flip",
    "ripple",
    "honeycomb",
    "prism",
    "doors",
    "window",
    "ferris",
    "gallery",
    "conveyor",
    "pan",
    "glitter",
    "warp",
    "flythrough",
    "flash",
    "shred",
    "reveal",
];

fn plain(s: &str) -> bool {
    let sign = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.');
    !s.is_empty() && s.len() <= 40 && s.chars().all(sign)
}

/// The key of an effect's element.
pub(crate) fn key(element: &str, node: &Node) -> String {
    let mut key = node.local.clone();
    let attrs = xml::tag_attrs(node.tag(element), "").unwrap_or_default();
    for (name, value) in attrs.iter().take(8) {
        let name = xml::local_of(name);
        if plain(name) && plain(value) && !name.starts_with("xmlns") {
            key.push_str(&format!(" {name}={value}"));
        }
    }
    key
}

/// The element of a key, and the prefix with the address of the namespace
/// it needs if that is a newer one. `None` for a key no file can hold.
pub(crate) fn element(key: &str) -> Option<(String, Option<(&'static str, &'static str)>)> {
    let mut words = key.split_ascii_whitespace();
    let name = words.next()?;
    let (prefix, space) = match name {
        n if FIRST.contains(&n) => ("p", None),
        n if SECOND.contains(&n) || n == "wheelReverse" => ("p14", Some(("p14", P14))),
        "prstTrans" => ("p15", Some(("p15", P15))),
        "morph" => ("p159", Some(("p159", P159))),
        _ => return None,
    };
    let mut out = format!("<{prefix}:{name}");
    for w in words {
        let (k, v) = w.split_once('=')?;
        if !plain(k) || !plain(v) {
            return None;
        }
        out.push_str(&format!(r#" {k}="{v}""#));
    }
    out.push_str("/>");
    Some((out, space))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::look::{read_transition, transition_xml};
    use ed_model::slides::{Transition, TransitionKind};

    #[test]
    fn elements_are_as_powerpoint_writes_them() {
        let of = |key| element(key).map(|(e, space)| (e, space.map(|s| s.0)));
        let split = r#"<p:split orient="vert"/>"#.to_string();
        assert_eq!(of("split orient=vert"), Some((split, None)));
        let doors = r#"<p14:doors dir="vert"/>"#.to_string();
        assert_eq!(of("doors dir=vert"), Some((doors, Some("p14"))));
        let morph = r#"<p159:morph option="byObject"/>"#.to_string();
        assert_eq!(of("morph option=byObject"), Some((morph, Some("p159"))));
        // Nothing gets out of its attribute, and no name is made up.
        for bad in [r#"split a="b"#, "split x=<y>", "made-up", "", "split dir"] {
            assert_eq!(of(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_chosen_transition_comes_back_as_it_was() {
        for key in [
            "split orient=vert dir=in",
            "wheel spokes=8",
            "wheelReverse spokes=1",
            "vortex dir=r",
            "prstTrans prst=fallOver invX=1",
            "morph option=byWord",
            "random",
        ] {
            let mut t = Transition::new(TransitionKind::Other {
                name: key.into(),
                raw: "".into(),
            });
            (t.duration, t.on_click, t.after) = (1250, false, Some(3000));
            let back = read_transition(&transition_xml(&t, None).unwrap()).unwrap();
            assert!(matches!(&back.kind, TransitionKind::Other { name, .. } if name == key));
            assert_eq!(
                (back.duration, back.on_click, back.after),
                (1250, false, Some(3000)),
                "{key}"
            );
        }
    }
}
