//! The outline of a shape: `a:prstGeom` with its adjust values, `a:custGeom`,
//! and the heads at the ends of a line.

use std::sync::Arc;

use ed_model::slides::{
    AutoShape, CustomForm, Form, Geometry, LineEnds, Outline, Shape, ShapeKind, Warp,
};
use ed_shapes::{
    Custom, CustomCmd, CustomHandle, CustomPath, EndKind, EndSize, Fill, HandleRange, LineEnd,
    Value,
};

use crate::Error;
use crate::props::{attrs, set_children};
use crate::xml::{self, Node, Tree};

/// Points in one drawn outline; what is beyond is left out of the picture,
/// not out of the file.
const MOST_POINTS: usize = 200_000;

/// `a:prstGeom`.
pub(crate) fn read_preset(element: &str) -> (Geometry, Form) {
    let Ok(tree) = Tree::parse(element, 0..element.len(), "") else {
        return (Geometry::Rect, Form::default());
    };
    let Some(root) = tree.nodes.first() else {
        return (Geometry::Rect, Form::default());
    };
    let a = attrs(element, root);
    let geometry = Geometry::from_preset(xml::get(&a, "prst").unwrap_or("rect"));
    let form = Form {
        adjusts: read_adjusts(&tree, element),
        custom: None,
    };
    (geometry, form)
}

/// The values of the list of adjusts in the root.
fn read_adjusts(tree: &Tree, element: &str) -> Vec<ed_shapes::Adjust> {
    let guides = named(tree, element, 0, "avLst").into_iter();
    let value = |(name, formula): (String, String)| {
        let v = formula.strip_prefix("val ")?.trim().parse().ok()?;
        Some((name, v))
    };
    guides.filter_map(value).take(64).collect()
}

/// `a:prstTxWarp`, if it bends the text.
pub(crate) fn read_warp(element: &str) -> Option<Warp> {
    let tree = Tree::parse(element, 0..element.len(), "").ok()?;
    let a = attrs(element, tree.nodes.first()?);
    let name = xml::get(&a, "prst").filter(|n| *n != "textNoShape")?;
    Some(Warp {
        name: name.to_string(),
        adjusts: read_adjusts(&tree, element),
    })
}

pub(crate) fn warp_xml(w: &Warp) -> String {
    format!(
        r#"<a:prstTxWarp prst="{}">{}</a:prstTxWarp>"#,
        xml::escape_attr(&w.name),
        adjusts_xml(&w.adjusts)
    )
}

fn adjusts_xml(adjusts: &[ed_shapes::Adjust]) -> String {
    let guide = |(name, v): &ed_shapes::Adjust| {
        let name = xml::escape_attr(name);
        format!(r#"<a:gd name="{name}" fmla="val {v}"/>"#)
    };
    let list: String = adjusts.iter().map(guide).collect();
    match list.is_empty() {
        true => "<a:avLst/>".to_string(),
        false => format!("<a:avLst>{list}</a:avLst>"),
    }
}

/// The names and formulas of a list of guides in node `i`.
fn named(tree: &Tree, element: &str, i: usize, list: &str) -> Vec<(String, String)> {
    let Some(list) = tree.children(i).find(|n| n.local == list) else {
        return Vec::new();
    };
    let guides = list.children.iter().map(|c| &tree.nodes[*c]);
    guides
        .filter(|n| n.local == "gd")
        .filter_map(|n| {
            let a = attrs(element, n);
            let get = |k| xml::get(&a, k).map(str::to_string);
            Some((get("name")?, get("fmla")?))
        })
        .collect()
}

/// `a:custGeom`.
pub(crate) fn read_custom(element: &str) -> (Geometry, Form) {
    let custom = custom(element).map(|c| CustomForm {
        raw: Arc::from(element),
        geometry: Arc::new(c.geometry()),
    });
    let form = Form {
        adjusts: Vec::new(),
        custom,
    };
    (Geometry::Custom, form)
}

fn custom(element: &str) -> Option<Custom> {
    let tree = Tree::parse(element, 0..element.len(), "").ok()?;
    if tree.nodes.is_empty() {
        return None;
    }
    let value = |a: &[(String, String)], k: &str| Value::from(xml::get(a, k).unwrap_or("0"));
    let of = |n: &Node| -> Vec<Node> {
        let all = n.children.iter().map(|c| tree.nodes[*c].clone());
        all.collect()
    };
    let list = |name: &str| -> Vec<Node> {
        let found = tree.children(0).find(|n| n.local == name);
        found.map(&of).unwrap_or_default()
    };
    let point = |n: &Node| -> [Value; 2] {
        let a = attrs(element, n);
        [value(&a, "x"), value(&a, "y")]
    };
    let pos = |n: &Node| {
        let p = of(n).into_iter().find(|c| c.local == "pos");
        p.map_or([Value::Number(0.0), Value::Number(0.0)], |p| point(&p))
    };
    let mut out = Custom {
        adjusts: named(&tree, element, 0, "avLst"),
        guides: named(&tree, element, 0, "gdLst"),
        ..Custom::default()
    };
    for n in list("ahLst") {
        let a = attrs(element, &n);
        let polar = n.local == "ahPolar";
        let range = |name: &str, min: &str, max: &str| {
            Some(HandleRange {
                adjust: xml::get(&a, name)?.to_string(),
                min: value(&a, min),
                max: value(&a, max),
            })
        };
        let (first, second) = if polar {
            (
                range("gdRefR", "minR", "maxR"),
                range("gdRefAng", "minAng", "maxAng"),
            )
        } else {
            (
                range("gdRefX", "minX", "maxX"),
                range("gdRefY", "minY", "maxY"),
            )
        };
        out.handles.push(CustomHandle {
            polar,
            first,
            second,
            at: pos(&n),
        });
    }
    for n in list("cxnLst") {
        let a = attrs(element, &n);
        let [x, y] = pos(&n);
        out.sites.push([value(&a, "ang"), x, y]);
    }
    if let Some(n) = tree.children(0).find(|n| n.local == "rect") {
        let a = attrs(element, n);
        out.text = Some(["l", "t", "r", "b"].map(|k| value(&a, k)));
    }
    let mut left = MOST_POINTS;
    for n in list("pathLst") {
        let a = attrs(element, &n);
        let size = |k| match value(&a, k) {
            Value::Number(v) => v.max(0.0),
            Value::Name(_) => 0.0,
        };
        let mut path = CustomPath {
            w: size("w"),
            h: size("h"),
            fill: Fill::from_name(xml::get(&a, "fill").unwrap_or("norm")),
            stroke: !matches!(xml::get(&a, "stroke"), Some("0" | "false")),
            cmds: Vec::new(),
        };
        for c in of(&n) {
            if left == 0 {
                break;
            }
            left -= 1;
            let mut at = of(&c).into_iter().map(|p| point(&p));
            let mut next = || at.next();
            let cmd = match c.local.as_str() {
                "close" => Some(CustomCmd::Close),
                "moveTo" => next().map(CustomCmd::MoveTo),
                "lnTo" => next().map(CustomCmd::LineTo),
                "arcTo" => {
                    let a = attrs(element, &c);
                    let v = ["wR", "hR", "stAng", "swAng"].map(|k| value(&a, k));
                    Some(CustomCmd::ArcTo(v))
                }
                "quadBezTo" => next().zip(next()).map(|([a, b], [c, d])| {
                    // Two points: the handle and the end.
                    CustomCmd::QuadTo([a, b, c, d])
                }),
                "cubicBezTo" => next()
                    .zip(next())
                    .zip(next())
                    .map(|(([a, b], [c, d]), [e, f])| CustomCmd::CubicTo([a, b, c, d, e, f])),
                _ => None,
            };
            path.cmds.extend(cmd);
        }
        out.paths.push(path);
    }
    Some(out)
}

/// The markup of the outline of a shape; empty for a placeholder that takes
/// it from the layout.
pub(crate) fn write(shape: &Shape) -> String {
    let (geometry, form) = match &shape.kind {
        ShapeKind::Auto(a) if shape.placeholder.is_some() && shape.transform.is_none() => {
            if a.geometry == Geometry::Rect {
                return String::new();
            }
            (&a.geometry, &shape.form)
        }
        ShapeKind::Auto(a) => (&a.geometry, &shape.form),
        _ => return r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom>"#.to_string(),
    };
    if let (Geometry::Custom, Some(c)) = (geometry, &form.custom) {
        return c.raw.to_string();
    }
    let list = adjusts_xml(&form.adjusts);
    format!(
        r#"<a:prstGeom prst="{}">{list}</a:prstGeom>"#,
        xml::escape_attr(geometry.preset_name())
    )
}

fn geometry(s: &Shape) -> Option<(&Geometry, &Form)> {
    match &s.kind {
        ShapeKind::Auto(AutoShape { geometry, .. }) => Some((geometry, &s.form)),
        _ => None,
    }
}

/// `p:spPr` with the outline of `new`, where it differs from that of `old`.
pub(crate) fn patch(
    element: String,
    old: &Shape,
    new: &Shape,
    order: &[&str],
) -> Result<String, Error> {
    if geometry(old) == geometry(new) {
        return Ok(element);
    }
    set_children(&element, &["prstGeom", "custGeom"], &write(new), order)
}

/// The heads that `a:ln` states.
pub(crate) fn read_ends(element: &str, children: &[Node]) -> LineEnds {
    let end = |name: &str| {
        let Some(n) = children.iter().find(|c| c.local == name) else {
            return LineEnd::default();
        };
        let a = attrs(element, n);
        let get = |k| xml::get(&a, k).unwrap_or_default();
        LineEnd {
            kind: EndKind::from_name(get("type")),
            width: EndSize::from_name(get("w")),
            length: EndSize::from_name(get("len")),
        }
    };
    LineEnds {
        start: end("headEnd"),
        end: end("tailEnd"),
    }
}

/// `a:ln` with the heads of `new`, where they differ from those of `old`.
pub(crate) fn patch_ends(
    mut element: String,
    old: &Outline,
    new: &Outline,
    order: &[&str],
) -> Result<String, Error> {
    let ends = |o: &Outline| [("headEnd", o.ends.start), ("tailEnd", o.ends.end)];
    for ((name, a), (_, b)) in ends(old).into_iter().zip(ends(new)) {
        if a == b {
            continue;
        }
        let e = match b.kind {
            EndKind::None => String::new(),
            _ => format!(
                r#"<a:{name} type="{}" w="{}" len="{}"/>"#,
                b.kind.name(),
                b.width.name(),
                b.length.name()
            ),
        };
        element = set_children(&element, &[name], &e, order)?;
    }
    Ok(element)
}
