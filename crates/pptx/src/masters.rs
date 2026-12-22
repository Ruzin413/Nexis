//! What a shape's markup says about its layout.

use ed_model::slides::{Placeholder, PlaceholderKind};

use crate::Error;
use crate::xml::{self, Tree};

/// The markup of a shape that is now this placeholder. Only a shape that was
/// a placeholder can become another one.
pub(crate) fn set_placeholder(shape: String, p: &Placeholder) -> Result<String, Error> {
    let tree = Tree::parse(&shape, 0..shape.len(), "")?;
    let Some(n) = tree.nodes.iter().find(|n| n.local == "ph") else {
        return Ok(shape);
    };
    let kind = (p.kind != PlaceholderKind::Object).then(|| p.kind.name().to_string());
    let index = (p.index != 0).then(|| p.index.to_string());
    let changes = [
        ("type".to_string(), kind),
        ("idx".to_string(), index),
        // The size and direction it had on the other layout.
        ("sz".to_string(), None),
        ("orient".to_string(), None),
    ];
    let tag = xml::set_attrs(n.tag(&shape), &changes, "")?;
    Ok(xml::splice(&shape, vec![(n.start..n.tag_end, tag)]))
}
