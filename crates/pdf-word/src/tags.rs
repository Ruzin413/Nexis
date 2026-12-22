//! The structure that programs such as Word add to a file for screen
//! readers: which text is one paragraph, and what kind of paragraph it is.

use std::collections::{HashMap, HashSet};

use ed_pdf_read::{Dict, Document, Object, text_string};

const MAX_ELEMENTS: i64 = 2_000_000;
const MAX_DEPTH: usize = 128;

#[derive(Default)]
pub struct Tags {
    /// The paragraph of each marked piece of a page.
    marks: HashMap<(usize, i64), i64>,
    /// The levels of the paragraphs that are headings, from 1.
    pub headings: HashMap<i64, u8>,
    /// The alternative texts of the pictures by page, in their order.
    pub pictures: HashMap<usize, Vec<String>>,
}

struct Step {
    object: Object,
    page: Option<usize>,
    paragraph: Option<i64>,
    in_cell: bool,
    depth: usize,
}

impl Tags {
    pub fn read(document: &Document) -> Self {
        let mut out = Self::default();
        let root = document.catalog().ok();
        let root = root.and_then(|root| document.lookup(&root, "StructTreeRoot").ok());
        let Some(root) = root.as_ref().and_then(Object::as_dict) else {
            return out;
        };
        let roles = document.lookup(root, "RoleMap").ok();
        let roles = roles.as_ref().and_then(Object::as_dict);
        let pages = document.page_indexes();
        let page_of = |dict: &Dict| {
            let number = dict.get("Pg").and_then(Object::as_reference)?.number;
            pages.get(&number).copied()
        };
        let mut seen = HashSet::new();
        let mut paragraphs: i64 = 0;
        let mut waiting: Vec<Step> = Vec::new();
        waiting.extend(root.get("K").map(|kids| Step {
            object: kids.clone(),
            page: None,
            paragraph: None,
            in_cell: false,
            depth: 0,
        }));
        while let Some(step) = waiting.pop() {
            if step.depth > MAX_DEPTH || paragraphs > MAX_ELEMENTS {
                continue;
            }
            if let Some(reference) = step.object.as_reference()
                && !seen.insert(reference.number)
            {
                continue;
            }
            let object = match document.resolve(&step.object) {
                Ok(object) => object,
                Err(_) => continue,
            };
            match &object {
                Object::Int(number) => {
                    if let (Some(page), Some(paragraph)) = (step.page, step.paragraph) {
                        out.marks.insert((page, *number), paragraph);
                    }
                }
                Object::Array(kids) => waiting.extend(kids.iter().rev().map(|kid| Step {
                    object: kid.clone(),
                    depth: step.depth + 1,
                    ..step
                })),
                Object::Dict(dict) => {
                    let page = page_of(dict).or(step.page);
                    if let Some(number) = dict.get("MCID").and_then(Object::as_int) {
                        if let (Some(page), Some(paragraph)) = (page, step.paragraph) {
                            out.marks.insert((page, number), paragraph);
                        }
                        continue;
                    }
                    let name = dict.get("S").and_then(Object::as_name).unwrap_or_default();
                    let standard = roles.and_then(|roles| roles.get_bytes(name));
                    let name = standard.and_then(Object::as_name).unwrap_or(name);
                    let mut paragraph = step.paragraph;
                    let level = match name {
                        b"H" => Some(1),
                        [b'H', level @ b'1'..=b'9'] => Some(level - b'0'),
                        _ => None,
                    };
                    let is_paragraph = level.is_some()
                        || matches!(
                            name,
                            b"P" | b"LI"
                                | b"TD"
                                | b"TH"
                                | b"Caption"
                                | b"Title"
                                | b"BlockQuote"
                                | b"Note"
                                | b"TOCI"
                                | b"Figure"
                        );
                    let in_cell = step.in_cell || matches!(name, b"TD" | b"TH");
                    if is_paragraph {
                        paragraphs += 1;
                        paragraph = Some(if in_cell { -paragraphs } else { paragraphs });
                    }
                    if let Some(level) = level {
                        out.headings.insert(paragraphs, level);
                    }
                    if name == b"Figure"
                        && let Some(page) = page
                    {
                        let text = document.lookup(dict, "Alt").ok();
                        let text = text.as_ref().and_then(Object::as_string).map(text_string);
                        let texts = out.pictures.entry(page).or_default();
                        texts.push(text.unwrap_or_default());
                    }
                    waiting.extend(dict.get("K").map(|kids| Step {
                        object: kids.clone(),
                        page,
                        paragraph,
                        in_cell,
                        depth: step.depth + 1,
                    }));
                }
                _ => {}
            }
        }
        out
    }

    /// The number of the paragraph that a marked piece of a page is in,
    /// below zero in the cell of a table.
    pub fn paragraph(&self, page: usize, mark: i64) -> Option<i64> {
        self.marks.get(&(page, mark)).copied()
    }
}
