//! The outline of a shape that has one of its own, `a:custGeom`.

use std::sync::Arc;

use ed_model::slides::CustomForm;
use ed_shapes::{Custom, CustomCmd, CustomPath, Fill, Value};

use crate::drawing::View;

/// Points in one drawn outline; what is beyond is left out of the picture,
/// not out of the file.
const MOST_POINTS: usize = 200_000;

/// The outline that element `i` describes.
pub(crate) fn read(view: View, i: usize) -> CustomForm {
    let node = &view.tree.nodes[i];
    let custom = custom(view, i);
    // Markup goes to other places only when it stands on its own there.
    if node.prefix != "a" || node.tag(view.xml).contains("xmlns") {
        return CustomForm::new(&custom);
    }
    CustomForm {
        raw: Arc::from(node.text(view.xml)),
        geometry: Arc::new(custom.geometry()),
    }
}

fn custom(view: View, i: usize) -> Custom {
    let value = |n: usize, k: &str| Value::from(view.attr(n, k).as_deref().unwrap_or("0"));
    let kids = |n: usize| view.tree.nodes[n].children.iter().copied();
    let list = |name: &str| view.kid(i, name).into_iter().flat_map(kids);
    let point = |n: usize| [value(n, "x"), value(n, "y")];
    let guides = |name: &str| -> Vec<(String, String)> {
        let of = |n: usize| Some((view.attr(n, "name")?, view.attr(n, "fmla")?));
        list(name).filter_map(of).collect()
    };
    let mut out = Custom {
        adjusts: guides("avLst"),
        guides: guides("gdLst"),
        ..Custom::default()
    };
    if let Some(r) = view.kid(i, "rect") {
        out.text = Some(["l", "t", "r", "b"].map(|k| value(r, k)));
    }
    let mut left = MOST_POINTS;
    for p in list("pathLst") {
        let size = |k: &str| match value(p, k) {
            Value::Number(v) => v.max(0.0),
            Value::Name(_) => 0.0,
        };
        let mut path = CustomPath {
            w: size("w"),
            h: size("h"),
            fill: Fill::from_name(view.attr(p, "fill").as_deref().unwrap_or("norm")),
            stroke: !matches!(view.attr(p, "stroke").as_deref(), Some("0" | "false")),
            cmds: Vec::new(),
        };
        for c in kids(p) {
            if left == 0 {
                break;
            }
            left -= 1;
            let mut at = kids(c).map(point);
            let mut next = || at.next();
            let cmd = match view.tree.nodes[c].local.as_str() {
                "close" => Some(CustomCmd::Close),
                "moveTo" => next().map(CustomCmd::MoveTo),
                "lnTo" => next().map(CustomCmd::LineTo),
                "arcTo" => Some(CustomCmd::ArcTo(
                    ["wR", "hR", "stAng", "swAng"].map(|k| value(c, k)),
                )),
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
    out
}
