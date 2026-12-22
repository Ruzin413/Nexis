//! Groups: several pictures, charts and shapes that are one object.

use ed_model::doc::*;

use crate::Error;
use crate::drawing::*;
use crate::xml;

/// Groups in groups beyond this are left out of the model.
const DEEPEST: usize = 12;

/// The kind of thing in a group that an element is.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Shape,
    Picture,
    Chart,
    Group,
}

fn kind_of(view: View, i: usize) -> Option<Kind> {
    Some(match view.tree.nodes[i].local.as_str() {
        "wsp" => Kind::Shape,
        "pic" => Kind::Picture,
        "grpSp" => Kind::Group,
        "graphicFrame" => {
            chart(view, i)?;
            Kind::Chart
        }
        _ => return None,
    })
}

/// The `c:chart` in a `wpg:graphicFrame`.
pub(crate) fn chart(view: View, i: usize) -> Option<usize> {
    let graphic = view.kid(i, "graphic")?;
    view.kid(view.kid(graphic, "graphicData")?, "chart")
}

/// What the element `i` of a group holds, without texts, with the
/// relationships of pictures and charts in place of their keys. The
/// elements of the parts are put into `nodes`: each before those in it.
pub(crate) fn read(view: View, i: usize, depth: usize, nodes: &mut Vec<usize>) -> ShapeGroup {
    let xfrm = view.xfrm(i);
    let at = view.pair(xfrm, "chOff", ["x", "y"]);
    let size = view.pair(xfrm, "chExt", ["cx", "cy"]);
    let size = size.or_else(|| view.pair(xfrm, "ext", ["cx", "cy"]));
    let ([x, y], [w, h]) = (at.unwrap_or_default(), size.unwrap_or_default());
    let mut out = ShapeGroup {
        space: [x, y, w.max(0), h.max(0)],
        parts: Vec::new(),
    };
    for &c in &view.tree.nodes[i].children {
        let Some(kind) = kind_of(view, c).filter(|k| *k != Kind::Group || depth < DEEPEST) else {
            continue;
        };
        nodes.push(c);
        let frame = view.part_frame(c);
        let [x, y] = frame.at;
        let object = match kind {
            Kind::Shape => Inline::Shape(view.shape_in(frame, c)),
            Kind::Group => {
                let group = read(view, c, depth + 1, nodes);
                Inline::Shape(group_shape(frame, group))
            }
            Kind::Picture | Kind::Chart => {
                let rel = match kind {
                    Kind::Chart => chart(view, c).and_then(|c| view.attr(c, "id")),
                    _ => view.blip(c).and_then(|b| view.attr(b, "embed")),
                };
                let mut image = Image {
                    media: rel.unwrap_or_default(),
                    width: frame.width,
                    height: frame.height,
                    rotation: frame.rotation,
                    flip: frame.flip,
                    name: frame.name,
                    description: frame.description,
                    decorative: frame.decorative,
                    hidden: frame.hidden,
                    ..Image::default()
                };
                if kind == Kind::Picture {
                    image.crop = view.crop(c);
                    view.dress(c, &mut image);
                }
                Inline::Image(image)
            }
        };
        out.parts.push(GroupPart { x, y, object });
    }
    out
}

/// A group as an object.
pub(crate) fn group_shape(frame: Frame, group: ShapeGroup) -> Shape {
    Shape {
        width: frame.width,
        height: frame.height,
        rotation: frame.rotation,
        flip: frame.flip,
        placement: frame.placement,
        fill: ShapeFill::None,
        line: None,
        name: frame.name,
        description: frame.description,
        decorative: frame.decorative,
        hidden: frame.hidden,
        group: Some(group),
        ..Shape::default()
    }
}

/// The frame of something in a group.
pub(crate) fn part_frame(p: &GroupPart) -> Frame {
    let frame = match &p.object {
        Inline::Image(i) => i.into(),
        Inline::Shape(s) => s.into(),
        _ => Frame::from(&Shape::default()),
    };
    Frame {
        at: [p.x, p.y],
        placement: None,
        ..frame
    }
}

/// Whether two groups hold the same things in the same order, however they
/// look.
pub(crate) fn alike(a: &ShapeGroup, b: &ShapeGroup) -> bool {
    a.parts.len() == b.parts.len()
        && a.parts
            .iter()
            .zip(&b.parts)
            .all(|(a, b)| match (&a.object, &b.object) {
                (Inline::Image(_), Inline::Image(_)) => true,
                (Inline::Shape(a), Inline::Shape(b)) => match (&a.group, &b.group) {
                    (Some(a), Some(b)) => alike(a, b),
                    (None, None) => true,
                    _ => false,
                },
                _ => false,
            })
}

/// The `cNvPr` of a new part.
pub(crate) fn about(prefix: &str, f: &Frame, n: u64, kind: &str) -> String {
    let name = match f.name.as_str() {
        "" => format!("{kind} {n}"),
        own => xml::escape_attr(own),
    };
    let mut out = format!("<{prefix}:cNvPr id=\"{n}\" name=\"{name}\"");
    if !f.description.is_empty() {
        out.push_str(&format!(" descr=\"{}\"", xml::escape_attr(&f.description)));
    }
    if f.hidden {
        out.push_str(" hidden=\"1\"");
    }
    match f.decorative {
        true => {
            format!("{out}><a:extLst xmlns:a=\"{A_NS}\">{DECORATIVE}</a:extLst></{prefix}:cNvPr>")
        }
        false => out + "/>",
    }
}

/// The `wpg:grpSpPr` of a new group.
pub(crate) fn properties(f: &Frame, group: &ShapeGroup) -> String {
    let [x, y, w, h] = group.space.map(|v| v.clamp(-MAX, MAX));
    let xfrm = new_xfrm(f);
    let xfrm = xfrm.trim_end_matches("</a:xfrm>");
    format!(
        "<wpg:grpSpPr>{xfrm}<a:chOff x=\"{x}\" y=\"{y}\"/><a:chExt cx=\"{}\" cy=\"{}\"/></a:xfrm></wpg:grpSpPr>",
        w.max(0),
        h.max(0)
    )
}

impl Patch<'_> {
    /// Another space for the parts of a group.
    pub fn space(&mut self, i: usize, now: &ShapeGroup) -> Result<(), Error> {
        let view = self.view();
        let xfrm = view.xfrm(i);
        let [x, y, w, h] = now.space.map(|v| Some(v.clamp(-MAX, MAX).to_string()));
        if let Some(e) = xfrm.and_then(|n| view.kid(n, "chOff")) {
            self.attrs(e, &[("x", x), ("y", y)])?;
        }
        if let Some(e) = xfrm.and_then(|n| view.kid(n, "chExt")) {
            self.attrs(e, &[("cx", w), ("cy", h)])?;
        }
        Ok(())
    }
}
