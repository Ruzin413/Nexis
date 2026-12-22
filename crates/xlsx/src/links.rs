//! Parts that belong to a sheet: finding, adding and taking them away.

use std::collections::HashSet;

use ed_opc::{Package, Relationship, resolve_target};

use crate::{Error, REL_BASE};

/// What writing the parts of a sheet leaves to do elsewhere.
#[derive(Debug, Default)]
pub(crate) struct Links {
    /// Elements of the worksheet that name its parts, to be replaced: what
    /// goes between `<` and `/>`, or the whole element. An empty text takes
    /// it away.
    pub elements: Vec<(&'static str, String)>,
    /// Chart parts whose references are up to date.
    pub charts: Vec<String>,
}

impl Links {
    pub fn push(&mut self, element: (&'static str, String)) {
        self.elements.push(element);
    }
}

/// The id and name of the part `source` links to with this kind of
/// relationship.
pub(crate) fn linked(
    package: &Package,
    source: &str,
    suffix: &str,
) -> Result<Option<(String, String)>, Error> {
    for r in package.relationships(Some(source))? {
        if !r.external && r.rel_type.ends_with(suffix) {
            return Ok(Some((r.id, resolve_target(Some(source), &r.target)?)));
        }
    }
    Ok(None)
}

/// The part a relationship id of `source` leads to.
pub(crate) fn by_id(package: &Package, source: &str, id: &str) -> Result<Option<String>, Error> {
    let rels = package.relationships(Some(source))?;
    let rel = rels.iter().find(|r| r.id == id && !r.external);
    Ok(match rel {
        Some(r) => Some(resolve_target(Some(source), &r.target)?),
        None => None,
    })
}

/// Links `source` to `part` and returns the relationship's id.
pub(crate) fn link(
    package: &mut Package,
    source: &str,
    part: &str,
    kind: &str,
) -> Result<String, Error> {
    let id = package.unused_relationship_id(Some(source))?;
    let rel_type = match kind.starts_with("http") {
        true => kind.to_owned(),
        false => format!("{REL_BASE}{kind}"),
    };
    package.add_relationship(
        Some(source),
        Relationship {
            id: id.clone(),
            rel_type,
            target: part.to_owned(),
            external: false,
        },
    )?;
    Ok(id)
}

/// A part name that is free, such as `/xl/charts/chart3.xml`.
pub(crate) fn free_name(package: &Package, start: &str, end: &str) -> String {
    let mut n = 1;
    loop {
        let name = format!("{start}{n}{end}");
        if package.part(&name).is_none() {
            return name;
        }
        n += 1;
    }
}

/// Parts reachable from `start` through relationships, lowercased; the
/// start parts are included.
pub(crate) fn reachable(package: &Package, start: Vec<String>) -> HashSet<String> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut queue = start;
    while let Some(part) = queue.pop() {
        if package.part(&part).is_none() || !seen.insert(part.to_lowercase()) {
            continue;
        }
        for rel in package.relationships(Some(&part)).unwrap_or_default() {
            if rel.external {
                continue;
            }
            if let Ok(target) = resolve_target(Some(&part), &rel.target) {
                queue.push(target);
            }
        }
    }
    seen
}

/// Unlinks parts from `source`, then deletes those nothing else uses, with
/// what only they used.
pub(crate) fn unlink(package: &mut Package, source: &str, ids: &[String]) -> Result<(), Error> {
    let mut candidates = Vec::new();
    for id in ids {
        candidates.extend(by_id(package, source, id).ok().flatten());
        package.remove_relationship(Some(source), id)?;
    }
    if candidates.is_empty() {
        return Ok(());
    }
    let candidates = reachable(package, candidates);
    let mut roots = Vec::new();
    for r in package.relationships(None)? {
        if !r.external {
            roots.extend(resolve_target(None, &r.target).ok());
        }
    }
    let live = reachable(package, roots);
    for part in candidates.difference(&live) {
        package.remove_part(part);
        package.remove_part(&ed_opc::rels_part_name(Some(part)));
    }
    Ok(())
}
