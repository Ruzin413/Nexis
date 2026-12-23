//! Shapes written as markup by somebody else than PowerPoint: what makes
//! slides from templates draws them that way.

use std::collections::HashMap;

use ed_model::doc::Theme;
use ed_model::slides::{ColorMap, Shape, ShapeId};

use crate::props::Ctx;
use crate::{shapes, xml};

/// Reads shapes one after the other, as they stand in a `p:spTree`. They have
/// no pictures and no links; all have the id 0, see
/// [`ed_model::slides::Presentation::renew_shape_ids`].
pub fn read_shapes(markup: &str, theme: &Theme, map: ColorMap) -> Vec<Shape> {
    let tree = format!("<p:spTree>{markup}</p:spTree>");
    let nodes = xml::root(&tree, "").and_then(|r| xml::children(&tree, &r, ""));
    let ctx = Ctx {
        theme,
        map,
        rels: &[],
        part: "",
        slides: &HashMap::new(),
    };
    let one = |n: xml::Node| shapes::read_shape(n.text(&tree), ShapeId(0), &ctx, &|_| None);
    nodes.unwrap_or_default().into_iter().map(one).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_shapes_are_read() {
        let sp = |name: &str| {
            format!(
                r#"<p:sp><p:nvSpPr><p:cNvPr id="2" name="{name}"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="1" y="2"/><a:ext cx="3" cy="4"/></a:xfrm><a:prstGeom prst="ellipse"><a:avLst/></a:prstGeom></p:spPr></p:sp>"#
            )
        };
        let both = sp("One") + &sp("Two");
        let all = read_shapes(&both, &Theme::default(), ColorMap::default());
        let names: Vec<_> = all.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["One", "Two"]);
        assert_eq!(all[1].transform.unwrap().height, 4);
        assert!(read_shapes("<p:sp", &Theme::default(), ColorMap::default()).is_empty());
    }
}
