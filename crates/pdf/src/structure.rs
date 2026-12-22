//! The structure tree: what is a heading, a paragraph, a table, and in which
//! order to read it.

use std::collections::BTreeMap;
use std::ops::Range;

use ed_render::Rect;

use crate::Error;
use crate::export::text_string;
use crate::file::PdfFile;
use crate::object::Object;

/// What a part of the document is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Section,
    /// From 1, the main heading, to 6; deeper ones count as 6.
    Heading(u8),
    Paragraph,
    Quote,
    /// A code listing.
    Code,
    /// Belongs in a [`Role::Figure`], [`Role::Table`] or section.
    Caption,
    /// Holds list items only.
    List(ListKind),
    /// Holds a [`Role::Label`] and a [`Role::ListBody`].
    ListItem,
    /// The bullet or number.
    Label,
    /// The paragraphs of an item, and lists inside it.
    ListBody,
    /// Holds rows only.
    Table,
    /// Holds cells only.
    Row,
    /// A cell that names a column or a row.
    HeaderCell {
        names: Names,
        columns: u16,
        rows: u16,
    },
    /// A cell over so many columns and rows, 1 for a plain one.
    Cell {
        columns: u16,
        rows: u16,
    },
    /// A picture, chart or drawing. Needs [`Element::alt`].
    Figure,
    /// An equation. Needs [`Element::alt`].
    Formula,
    /// A part of a line that needs its own language.
    Span,
    /// A footnote or endnote.
    Note,
    /// A table of contents; holds [`Role::ContentsEntry`] only.
    Contents,
    ContentsEntry,
    /// The text of a link. The writer makes these from [`crate::Link`].
    Link,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListKind {
    Bullets,
    Numbers,
    /// a, b, c
    Letters,
    /// i, ii, iii
    RomanNumbers,
}

/// What a header cell stands over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Names {
    Column,
    Row,
    Both,
}

/// An element of the structure tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Element {
    pub role: Role,
    /// What a picture shows, for those who cannot see it.
    pub alt: String,
    /// Such as `ne-NP`, where it differs from that of the document.
    pub language: String,
}

impl Element {
    pub fn new(role: Role) -> Self {
        Self {
            role,
            alt: String::new(),
            language: String::new(),
        }
    }

    pub fn with_alt(role: Role, alt: impl Into<String>) -> Self {
        Self {
            alt: alt.into(),
            ..Self::new(role)
        }
    }
}

/// An element that was added, by its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ElementId(pub(crate) usize);

/// Which part of a page's display list belongs to an element.
#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    /// Glyphs, counted as in [`crate::TextSpan`].
    Glyphs(Range<usize>),
    /// Items of the list, not counting those inside other items.
    Items(Range<usize>),
    /// All glyphs that start inside this rectangle, in the units of the list.
    /// For a figure or formula all items whose middle is inside as well.
    Area(Rect),
}

pub(crate) enum Kid {
    Element(usize),
    Marked {
        page: usize,
        number: usize,
    },
    /// A link annotation, by its place in the list of all links.
    Annotation {
        page: usize,
        link: usize,
    },
}

pub(crate) struct Node {
    pub element: Element,
    pub kids: Vec<Kid>,
    /// Where it lies on its page, in points: left, bottom, right and top.
    pub bounds: Option<[f64; 4]>,
}

impl Node {
    pub fn new(element: Element) -> Self {
        Self {
            element,
            kids: Vec::new(),
            bounds: None,
        }
    }
}

impl Role {
    pub(crate) fn tag(self) -> &'static str {
        match self {
            Role::Section => "Sect",
            Role::Heading(level) => {
                ["H1", "H2", "H3", "H4", "H5", "H6"][usize::from(level.clamp(1, 6)) - 1]
            }
            Role::Paragraph => "P",
            Role::Quote => "BlockQuote",
            Role::Code => "Code",
            Role::Caption => "Caption",
            Role::List(_) => "L",
            Role::ListItem => "LI",
            Role::Label => "Lbl",
            Role::ListBody => "LBody",
            Role::Table => "Table",
            Role::Row => "TR",
            Role::HeaderCell { .. } => "TH",
            Role::Cell { .. } => "TD",
            Role::Figure => "Figure",
            Role::Formula => "Formula",
            Role::Span => "Span",
            Role::Note => "Note",
            Role::Contents => "TOC",
            Role::ContentsEntry => "TOCI",
            Role::Link => "Link",
        }
    }

    pub(crate) fn takes_drawings(self) -> bool {
        matches!(self, Role::Figure | Role::Formula)
    }
}

fn name(name: &str) -> Object {
    Object::Name(name.to_string())
}

fn entry(key: &str, value: Object) -> (String, Object) {
    (key.to_string(), value)
}

fn attributes(owner: &str, more: Vec<(String, Object)>) -> Object {
    let mut dict = vec![entry("O", name(owner))];
    dict.extend(more);
    Object::Dict(dict)
}

fn attributes_of(node: &Node) -> Option<Object> {
    match node.element.role {
        Role::List(kind) => {
            let kind = match kind {
                ListKind::Bullets => "Disc",
                ListKind::Numbers => "Decimal",
                ListKind::Letters => "LowerAlpha",
                ListKind::RomanNumbers => "LowerRoman",
            };
            Some(attributes("List", vec![entry("ListNumbering", name(kind))]))
        }
        Role::HeaderCell { columns, rows, .. } | Role::Cell { columns, rows } => {
            let mut dict = Vec::new();
            if let Role::HeaderCell { names, .. } = node.element.role {
                let scope = match names {
                    Names::Column => "Column",
                    Names::Row => "Row",
                    Names::Both => "Both",
                };
                dict.push(entry("Scope", name(scope)));
            }
            for (key, count) in [("ColSpan", columns), ("RowSpan", rows)] {
                if count > 1 {
                    dict.push(entry(key, Object::Int(count.into())));
                }
            }
            (!dict.is_empty()).then(|| attributes("Table", dict))
        }
        role if role.takes_drawings() => {
            let bounds = node.bounds?.map(Object::Real).to_vec();
            let dict = vec![
                entry("BBox", Object::Array(bounds)),
                entry("Placement", name("Block")),
            ];
            Some(attributes("Layout", dict))
        }
        _ => None,
    }
}

/// Where the content of an element starts, for the order of what is inside
/// one line.
fn starts(nodes: &[Node]) -> Vec<Option<(usize, usize)>> {
    let mut starts: Vec<Option<(usize, usize)>> = vec![None; nodes.len()];
    // Kids are added after their parents, so all kids of a node are done.
    for index in (0..nodes.len()).rev() {
        let of_kid = |kid: &Kid| match kid {
            Kid::Element(kid) => starts[*kid],
            Kid::Marked { page, number } => Some((*page, *number)),
            Kid::Annotation { .. } => None,
        };
        starts[index] = nodes[index].kids.iter().filter_map(of_kid).min();
    }
    starts
}

/// Writes the tree. `annotations` are the numbers of the link annotations.
/// Gives the numbers of the tree and of its parent tree, whose entries from
/// `pages.len()` on are the links.
pub(crate) fn write(
    file: &mut PdfFile,
    nodes: &[Node],
    pages: &[u32],
    annotations: &[u32],
) -> Result<u32, Error> {
    let starts = starts(nodes);
    let root = file.add_object(Object::Null);
    let numbers: Vec<u32> = nodes
        .iter()
        .map(|_| file.add_object(Object::Null))
        .collect();
    // For each page the element of each marked piece, and of each link.
    let mut owners: Vec<BTreeMap<usize, u32>> = pages.iter().map(|_| BTreeMap::new()).collect();
    let mut link_owners = BTreeMap::new();
    let mut parents = vec![root; nodes.len()];
    for (node, &number) in nodes.iter().zip(&numbers) {
        for kid in &node.kids {
            if let Kid::Element(kid) = kid {
                parents[*kid] = number;
            }
        }
    }
    for (index, node) in nodes.iter().enumerate() {
        let number = numbers[index];
        let mut kids: Vec<&Kid> = node.kids.iter().collect();
        if kids.iter().any(|kid| matches!(kid, Kid::Marked { .. })) {
            let mut last = None;
            let mut keyed: Vec<_> = kids
                .into_iter()
                .map(|kid| {
                    let start = match kid {
                        Kid::Element(kid) => starts[*kid],
                        Kid::Marked { page, number } => Some((*page, *number)),
                        Kid::Annotation { .. } => None,
                    };
                    last = start.or(last);
                    (last, kid)
                })
                .collect();
            keyed.sort_by_key(|(start, _)| *start);
            kids = keyed.into_iter().map(|(_, kid)| kid).collect();
        }
        let own_page = kids.iter().find_map(|kid| match kid {
            Kid::Marked { page, .. } | Kid::Annotation { page, .. } => Some(*page),
            Kid::Element(_) => None,
        });
        let mut objects = Vec::new();
        for kid in kids {
            objects.push(match *kid {
                Kid::Element(kid) => Object::Reference(numbers[kid]),
                Kid::Marked { page, number: at } => {
                    owners[page].insert(at, number);
                    let at = Object::Int(at as i64);
                    if own_page == Some(page) {
                        at
                    } else {
                        Object::Dict(vec![
                            entry("Type", name("MCR")),
                            entry("Pg", Object::Reference(pages[page])),
                            entry("MCID", at),
                        ])
                    }
                }
                Kid::Annotation { page, link } => {
                    link_owners.insert(link, number);
                    Object::Dict(vec![
                        entry("Type", name("OBJR")),
                        entry("Pg", Object::Reference(pages[page])),
                        entry("Obj", Object::Reference(annotations[link])),
                    ])
                }
            });
        }
        let element = &node.element;
        let tag = if index == 0 {
            "Document"
        } else {
            element.role.tag()
        };
        let mut dict = vec![
            entry("S", name(tag)),
            entry("P", Object::Reference(parents[index])),
        ];
        if let Some(page) = own_page {
            dict.push(entry("Pg", Object::Reference(pages[page])));
        }
        if objects.len() == 1 {
            dict.extend(objects.pop().map(|kid| entry("K", kid)));
        } else if !objects.is_empty() {
            dict.push(entry("K", Object::Array(objects)));
        }
        if !element.alt.is_empty() {
            dict.push(entry("Alt", text_string(&element.alt)));
        }
        if !element.language.is_empty() {
            dict.push(entry("Lang", text_string(&element.language)));
        }
        if element.role == Role::Note {
            // PDF/UA asks for one.
            let id = format!("note{index}").into_bytes();
            dict.push(entry("ID", Object::String(id)));
        }
        dict.extend(attributes_of(node).map(|value| entry("A", value)));
        file.set_object(number, Object::Dict(dict))?;
    }

    let mut entries = Vec::new();
    for (page, owners) in owners.iter().enumerate() {
        let list = owners.values().map(|owner| Object::Reference(*owner));
        entries.push(Object::Int(page as i64));
        entries.push(Object::Array(list.collect()));
    }
    for (link, owner) in link_owners {
        entries.push(Object::Int((pages.len() + link) as i64));
        entries.push(Object::Reference(owner));
    }
    let tree = file.add_object(Object::Dict(vec![entry("Nums", Object::Array(entries))]));
    let mut dict = vec![
        entry("Type", name("StructTreeRoot")),
        entry("K", Object::Array(vec![Object::Reference(numbers[0])])),
        entry("ParentTree", Object::Reference(tree)),
        entry(
            "ParentTreeNextKey",
            Object::Int((pages.len() + annotations.len()) as i64),
        ),
    ];
    let notes: Vec<Object> = nodes
        .iter()
        .enumerate()
        .filter(|(_, node)| node.element.role == Role::Note)
        .map(|(index, _)| (format!("note{index}"), numbers[index]))
        .collect::<BTreeMap<_, _>>()
        .into_iter()
        .flat_map(|(id, number)| [Object::String(id.into_bytes()), Object::Reference(number)])
        .collect();
    if !notes.is_empty() {
        let names = Object::Dict(vec![entry("Names", Object::Array(notes))]);
        dict.push(entry("IDTree", names));
    }
    file.set_object(root, Object::Dict(dict))?;
    Ok(root)
}
