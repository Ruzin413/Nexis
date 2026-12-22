//! Ways through the document: links, bookmarks and the names of pages.

use std::collections::BTreeMap;

use ed_render::{Point, Rect};

use crate::Error;
use crate::export::text_string;
use crate::file::PdfFile;
use crate::object::Object;

/// With more bookmarks than this only the top ones show at first.
const MOST_OPEN: usize = 40;

/// A place in the document.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// Counted from 0.
    pub page: usize,
    /// In the units of that page's display list. A reader scrolls so that it
    /// is at the top of the window.
    pub at: Point,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// A web or mail address, such as `https://example.org`.
    Address(String),
    Place(Place),
    /// A place given with [`crate::PdfExport::add_place`], before or later.
    Named(String),
}

/// A part of a page that leads elsewhere.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    /// In the units of the display list. A link over several lines needs one
    /// for each line.
    pub rect: Rect,
    pub target: Target,
    /// Tells where it leads, for a screen reader or as a hint. If it is empty,
    /// the address or the text under the link says so.
    pub description: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bookmark {
    /// 1 for the top ones; a deeper one belongs to the nearest one before it
    /// that is less deep.
    pub level: u8,
    pub title: String,
    pub target: Target,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabelStyle {
    /// 1, 2, 3
    Numbers,
    /// i, ii, iii
    Roman,
    /// I, II, III
    UpperRoman,
    /// a, b, c
    Letters,
    /// A, B, C
    UpperLetters,
    /// Only the prefix.
    None,
}

/// How the pages from `first_page` on are called.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageLabels {
    /// Counted from 0.
    pub first_page: usize,
    pub style: LabelStyle,
    pub prefix: String,
    /// The number of the first page.
    pub start: u32,
}

/// What places are found by: the number, height and scale of each page.
pub(crate) struct Pages<'a> {
    pub pages: &'a [(u32, f64, f64)],
    pub places: &'a BTreeMap<String, Place>,
}

fn entry(key: &str, value: Object) -> (String, Object) {
    (key.to_string(), value)
}

fn name(name: &str) -> Object {
    Object::Name(name.to_string())
}

impl Pages<'_> {
    /// The entry of an annotation or bookmark that leads to `target`, unless
    /// there is no such place.
    pub fn action(&self, target: &Target) -> Option<(String, Object)> {
        let place = match target {
            Target::Address(address) => {
                let action = Object::Dict(vec![
                    entry("S", name("URI")),
                    entry("URI", Object::String(web_address(address))),
                ]);
                return Some(entry("A", action));
            }
            Target::Place(place) => place,
            Target::Named(name) => self.places.get(name)?,
        };
        let (page, height, scale) = self.pages.get(place.page)?;
        let (x, y) = (
            f64::from(place.at.x) * scale,
            height - f64::from(place.at.y) * scale,
        );
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        let round = |v: f64| Object::Real((v * 100.0).round() / 100.0);
        let goal = vec![
            Object::Reference(*page),
            name("XYZ"),
            round(x),
            round(y),
            Object::Int(0),
        ];
        Some(entry("Dest", Object::Array(goal)))
    }
}

/// Addresses are ASCII: other bytes are written with percent signs.
fn web_address(address: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for byte in address.trim().bytes() {
        if byte.is_ascii_graphic() {
            out.push(byte);
        } else {
            out.extend_from_slice(format!("%{byte:02X}").as_bytes());
        }
    }
    out
}

/// Writes the bookmarks and gives the number of their root.
pub(crate) fn write_bookmarks(
    file: &mut PdfFile,
    bookmarks: &[Bookmark],
    pages: &Pages,
) -> Result<Option<u32>, Error> {
    let known: Vec<(&Bookmark, (String, Object))> = bookmarks
        .iter()
        .filter_map(|bookmark| Some((bookmark, pages.action(&bookmark.target)?)))
        .collect();
    if known.is_empty() {
        return Ok(None);
    }
    let root = file.add_object(Object::Null);
    let numbers: Vec<u32> = known
        .iter()
        .map(|_| file.add_object(Object::Null))
        .collect();
    // For each bookmark, and at the end for the root, those right below it.
    let mut kids: Vec<Vec<usize>> = vec![Vec::new(); known.len() + 1];
    let mut parents = vec![known.len(); known.len()];
    let mut open: Vec<usize> = Vec::new();
    for (index, (bookmark, _)) in known.iter().enumerate() {
        while open
            .last()
            .is_some_and(|last| known[*last].0.level >= bookmark.level)
        {
            open.pop();
        }
        if let Some(&parent) = open.last() {
            parents[index] = parent;
        }
        kids[parents[index]].push(index);
        open.push(index);
    }
    let is_open = known.len() <= MOST_OPEN;
    // How many would show below each if all were open.
    let mut below = vec![0i64; known.len()];
    for index in (0..known.len()).rev() {
        below[index] = kids[index].iter().map(|kid| 1 + below[*kid]).sum();
    }
    let ends = |kids: &[usize]| -> Vec<(String, Object)> {
        let ends = [("First", kids.first()), ("Last", kids.last())];
        let ends = ends.into_iter();
        ends.filter_map(|(key, kid)| Some(entry(key, Object::Reference(numbers[*kid?]))))
            .collect()
    };
    for list in &kids {
        for (place, &index) in list.iter().enumerate() {
            let (bookmark, action) = &known[index];
            let parent = numbers.get(parents[index]).copied().unwrap_or(root);
            let mut dict = vec![
                entry("Title", text_string(&bookmark.title)),
                entry("Parent", Object::Reference(parent)),
                action.clone(),
            ];
            if let Some(previous) = place.checked_sub(1) {
                dict.push(entry("Prev", Object::Reference(numbers[list[previous]])));
            }
            if let Some(next) = list.get(place + 1) {
                dict.push(entry("Next", Object::Reference(numbers[*next])));
            }
            dict.extend(ends(&kids[index]));
            if below[index] > 0 {
                let count = if is_open {
                    below[index]
                } else {
                    -(kids[index].len() as i64)
                };
                dict.push(entry("Count", Object::Int(count)));
            }
            file.set_object(numbers[index], Object::Dict(dict))?;
        }
    }
    let top = &kids[known.len()];
    let shown = if is_open { known.len() } else { top.len() };
    let mut dict = vec![entry("Type", name("Outlines"))];
    dict.extend(ends(top));
    dict.push(entry("Count", Object::Int(shown as i64)));
    file.set_object(root, Object::Dict(dict))?;
    Ok(Some(root))
}

pub(crate) fn page_labels(labels: &[PageLabels]) -> Option<Object> {
    let sorted: BTreeMap<usize, &PageLabels> = labels
        .iter()
        .map(|label| (label.first_page, label))
        .collect();
    if sorted.is_empty() {
        return None;
    }
    let mut entries = Vec::new();
    if !sorted.contains_key(&0) {
        // The first page needs an entry.
        entries.push(Object::Int(0));
        entries.push(Object::Dict(vec![entry("S", name("D"))]));
    }
    for (page, label) in sorted {
        let style = match label.style {
            LabelStyle::Numbers => Some("D"),
            LabelStyle::Roman => Some("r"),
            LabelStyle::UpperRoman => Some("R"),
            LabelStyle::Letters => Some("a"),
            LabelStyle::UpperLetters => Some("A"),
            LabelStyle::None => None,
        };
        let mut dict: Vec<(String, Object)> = style
            .into_iter()
            .map(|style| entry("S", name(style)))
            .collect();
        if !label.prefix.is_empty() {
            dict.push(entry("P", text_string(&label.prefix)));
        }
        if label.start > 1 {
            dict.push(entry("St", Object::Int(label.start.into())));
        }
        entries.push(Object::Int(page as i64));
        entries.push(Object::Dict(dict));
    }
    Some(Object::Dict(vec![entry("Nums", Object::Array(entries))]))
}
