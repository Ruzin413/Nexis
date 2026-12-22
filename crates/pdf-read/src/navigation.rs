//! Where links and bookmarks lead.

use std::collections::{HashMap, HashSet};

use crate::Error;
use crate::document::{Document, Rect, text_string};
use crate::object::{Dict, Object};

const MAX_BOOKMARKS: usize = 100_000;
const MAX_DEPTH: usize = 64;

/// The index of each page by its object number.
type PageIndexes = HashMap<u32, usize>;

/// Where a link or bookmark leads.
#[derive(Clone, Debug, PartialEq)]
pub enum Goal {
    /// A web or mail address.
    Address(String),
    /// A page, counted from 0, and the place on it in page units if the file
    /// says one.
    Page { index: usize, at: [Option<f64>; 2] },
}

#[derive(Clone, Debug, PartialEq)]
pub struct PageLink {
    /// In page units: y grows upwards.
    pub rect: Rect,
    pub goal: Goal,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bookmark {
    /// How many others it lies in.
    pub depth: usize,
    pub title: String,
    pub goal: Option<Goal>,
}

impl Document {
    /// The links on the page at `index`.
    pub fn links(&self, index: usize) -> Result<Vec<PageLink>, Error> {
        let page = self.page(index)?;
        let mut links = self.annotation_dicts(&page.dict);
        links.retain(|(_, dict)| {
            let kind = self.lookup(dict, "Subtype");
            kind.is_ok_and(|kind| kind.is_name("Link"))
        });
        if links.is_empty() {
            return Ok(Vec::new());
        }
        let pages = self.page_indexes();
        let links = links.into_iter().filter_map(|(_, dict)| {
            let rect = self.rect(&self.lookup(&dict, "Rect").ok()?)?;
            let goal = self.goal(&dict, &pages)?;
            Some(PageLink { rect, goal })
        });
        Ok(links.collect())
    }

    /// The bookmarks in the order in which a reader lists them.
    pub fn bookmarks(&self) -> Vec<Bookmark> {
        let mut out = Vec::new();
        let first = |dict: &Dict| dict.get("First").cloned();
        let root = self.catalog().ok();
        let root = root.and_then(|root| self.lookup(&root, "Outlines").ok());
        let Some(start) = root.as_ref().and_then(Object::as_dict).and_then(first) else {
            return out;
        };
        let pages = self.page_indexes();
        let mut seen = HashSet::new();
        let mut waiting = vec![(start, 0)];
        while let Some((object, depth)) = waiting.pop() {
            // Damaged files may lead in circles.
            let number = object.as_reference().map(|reference| reference.number);
            if out.len() >= MAX_BOOKMARKS || !number.is_some_and(|number| seen.insert(number)) {
                continue;
            }
            let Ok(Object::Dict(dict)) = self.resolve(&object) else {
                continue;
            };
            waiting.extend(dict.get("Next").map(|next| (next.clone(), depth)));
            if depth < MAX_DEPTH {
                waiting.extend(first(&dict).map(|first| (first, depth + 1)));
            }
            out.push(Bookmark {
                depth,
                title: self.text_of(&dict, "Title"),
                goal: self.goal(&dict, &pages),
            });
        }
        out
    }

    /// The index of each page by its object number, for references to pages.
    pub fn page_indexes(&self) -> HashMap<u32, usize> {
        let pages = self.pages().iter().enumerate();
        pages
            .filter_map(|(index, page)| Some((page.object.as_reference()?.number, index)))
            .collect()
    }

    /// Where the `/Dest` or the action of a link or bookmark leads.
    fn goal(&self, dict: &Dict, pages: &PageIndexes) -> Option<Goal> {
        let get = |dict: &Dict, key: &str| {
            let value = self.lookup(dict, key).ok()?;
            (value != Object::Null).then_some(value)
        };
        if let Some(place) = get(dict, "Dest") {
            return self.goal_of_place(place, pages, 0);
        }
        let action = get(dict, "A")?;
        let action = action.as_dict()?;
        let kind = get(action, "S")?;
        if kind.is_name("URI") {
            let address = get(action, "URI")?;
            return Some(Goal::Address(text_string(address.as_string()?)));
        }
        if kind.is_name("GoTo") {
            return self.goal_of_place(get(action, "D")?, pages, 0);
        }
        None
    }

    fn goal_of_place(&self, place: Object, pages: &PageIndexes, depth: usize) -> Option<Goal> {
        let place = match &place {
            Object::Name(name) => {
                let known = self.lookup(&self.catalog().ok()?, "Dests").ok()?;
                let found = known.as_dict()?.get_bytes(name)?.clone();
                self.resolve(&found).ok()?
            }
            Object::String(name) => {
                let names = self.lookup(&self.catalog().ok()?, "Names").ok()?;
                let tree = self.lookup(names.as_dict()?, "Dests").ok()?;
                self.find_name(tree.as_dict()?, name)?
            }
            _ => place,
        };
        let place = match &place {
            Object::Dict(dict) => self.lookup(dict, "D").ok()?,
            _ => place,
        };
        let parts = match &place {
            Object::Array(parts) => parts,
            // A name may stand for another one.
            Object::Name(_) | Object::String(_) if depth < 4 => {
                return self.goal_of_place(place, pages, depth + 1);
            }
            _ => return None,
        };
        let index = match parts.first()? {
            Object::Reference(page) => *pages.get(&page.number)?,
            Object::Int(index) => usize::try_from(*index).ok()?,
            _ => return None,
        };
        let number = |index: usize| parts.get(index).and_then(Object::as_number);
        let kind = parts.get(1).and_then(Object::as_name).unwrap_or_default();
        let at = match kind {
            b"XYZ" => [number(2), number(3)],
            b"FitH" | b"FitBH" => [None, number(2)],
            b"FitR" => [number(2), number(5)],
            _ => [None, None],
        };
        Some(Goal::Page { index, at })
    }

    /// Looks a name up in a name tree.
    fn find_name(&self, tree: &Dict, name: &[u8]) -> Option<Object> {
        let mut node = tree.clone();
        for _ in 0..MAX_DEPTH {
            if let Ok(Object::Array(names)) = self.lookup(&node, "Names") {
                let mut pairs = names.chunks_exact(2);
                let found = pairs.find(|pair| pair[0].as_string() == Some(name))?;
                return self.resolve(&found[1]).ok();
            }
            let kids = self.lookup(&node, "Kids").ok()?;
            let holds = |kid: &Object| {
                let Ok(Object::Dict(kid)) = self.resolve(kid) else {
                    return None;
                };
                let limits = self.lookup(&kid, "Limits").ok()?;
                let [low, high, ..] = limits.as_array()? else {
                    return None;
                };
                let is_in = low.as_string()? <= name && name <= high.as_string()?;
                is_in.then_some(kid)
            };
            node = kids.as_array()?.iter().find_map(holds)?;
        }
        None
    }
}
