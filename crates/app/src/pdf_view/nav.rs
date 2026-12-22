//! The outline (bookmarks) of a PDF file, its links, and where they lead.
//!
//! Only places in the file itself and web or mail addresses count. Whatever
//! else a file asks for, such as running a program or a script or opening
//! another file, is left out.

use std::collections::{HashMap, HashSet};

use ed_pdf_read::{Dict, Document, Object, text_string};
use ed_render::Rect;

use super::file::Placement;

const MAX_ENTRIES: usize = 20_000;
const MAX_LEVEL: usize = 32;
const MAX_LINKS: usize = 5_000;
const MAX_NAMES: usize = 200_000;
const MAX_URL: usize = 8_000;

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// A page, counted from 0, and how far down it, in points.
    Page { index: usize, y: Option<f32> },
    /// An address that [`web_address`] allows.
    Web(String),
}

/// A line of the outline.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub title: String,
    /// 0 for the outermost.
    pub level: usize,
    pub target: Option<Target>,
}

/// A place on a page that leads somewhere, in points from the top left.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub rect: Rect,
    pub target: Target,
}

/// Which pages the references in destinations mean, and the names given to
/// destinations.
#[derive(Default)]
pub struct Places {
    pages: HashMap<u32, usize>,
    names: HashMap<Vec<u8>, Object>,
}

/// `url` if it is one the app may hand to the browser or the mail program.
pub fn web_address(url: &str) -> Option<&str> {
    let url = url.trim();
    let (scheme, rest) = url.split_once(':')?;
    let web = ["http", "https"]
        .iter()
        .any(|s| scheme.eq_ignore_ascii_case(s));
    let good = if web {
        // `http:x` would mean something else to each program.
        rest.starts_with("//") && rest.len() > 2
    } else {
        scheme.eq_ignore_ascii_case("mailto") && !rest.is_empty()
    };
    let clean = |c: char| !c.is_control() && !c.is_whitespace() && !"\"<>\\^`{|}".contains(c);
    (good && url.len() <= MAX_URL && url.chars().all(clean)).then_some(url)
}

fn get(document: &Document, dict: &Dict, key: &str) -> Object {
    document.lookup(dict, key).unwrap_or(Object::Null)
}

impl Places {
    pub fn new(document: &Document) -> Places {
        let mut places = Places::default();
        let Ok(catalog) = document.catalog() else {
            return places;
        };
        places.number_pages(document, &catalog);
        if let Object::Dict(old) = get(document, &catalog, "Dests") {
            places.names.extend(old.entries.into_iter().take(MAX_NAMES));
        }
        if let Object::Dict(names) = get(document, &catalog, "Names") {
            places.read_names(document, names.get("Dests").cloned());
        }
        places
    }

    /// Counts the pages in the order in which [`Document`] does.
    fn number_pages(&mut self, document: &Document, catalog: &Dict) {
        let mut seen = HashSet::new();
        let mut waiting: Vec<Object> = catalog.get("Pages").cloned().into_iter().collect();
        let mut count = 0;
        while let Some(object) = waiting.pop() {
            let number = object.as_reference().map(|r| r.number);
            let known = number.is_some_and(|n| self.pages.contains_key(&n));
            if !known {
                let Ok(Object::Dict(node)) = document.resolve(&object) else {
                    continue;
                };
                if let Object::Array(kids) = get(document, &node, "Kids") {
                    if number.is_none_or(|n| seen.insert(n)) {
                        waiting.extend(kids.into_iter().rev());
                    }
                    continue;
                }
                if node.get("Type").and_then(Object::as_name) == Some(b"Pages") {
                    continue;
                }
                if let Some(number) = number {
                    self.pages.insert(number, count);
                }
            }
            count += 1;
            if count >= document.page_count() {
                break;
            }
        }
    }

    /// Reads a name tree.
    fn read_names(&mut self, document: &Document, root: Option<Object>) {
        let mut seen = HashSet::new();
        let mut waiting: Vec<Object> = root.into_iter().collect();
        while let Some(object) = waiting.pop() {
            if object
                .as_reference()
                .is_some_and(|r| !seen.insert(r.number))
            {
                continue;
            }
            let Ok(Object::Dict(node)) = document.resolve(&object) else {
                continue;
            };
            if let Object::Array(kids) = get(document, &node, "Kids") {
                waiting.extend(kids);
            }
            if let Object::Array(names) = get(document, &node, "Names") {
                for [name, target] in names.as_chunks().0 {
                    if self.names.len() >= MAX_NAMES {
                        return;
                    }
                    if let Ok(Object::String(name)) = document.resolve(name) {
                        self.names.entry(name).or_insert_with(|| target.clone());
                    }
                }
            }
        }
    }

    /// Where a destination leads: an array, or the name of one.
    fn destination(
        &self,
        document: &Document,
        object: &Object,
        pages: &[Placement],
    ) -> Option<Target> {
        let mut object = document.resolve(object).ok()?;
        if let Object::Name(name) | Object::String(name) = &object {
            object = document.resolve(self.names.get(name)?).ok()?;
        }
        if let Object::Dict(dict) = &object {
            object = document.lookup(dict, "D").ok()?;
        }
        let parts = object.as_array()?;
        let index = match parts.first()? {
            Object::Reference(r) => *self.pages.get(&r.number)?,
            // Against the rules, but some programs count pages.
            other => usize::try_from(other.as_int()?).ok()?,
        };
        let page = pages.get(index)?;
        let number = |i: usize| {
            let value = parts.get(i).and_then(|v| document.resolve(v).ok());
            value.and_then(|v| v.as_number())
        };
        let place = match parts.get(1).and_then(Object::as_name) {
            Some(b"XYZ") => number(3).map(|top| (number(2).unwrap_or(0.0), top)),
            Some(b"FitH" | b"FitBH") => number(2).map(|top| (0.0, top)),
            Some(b"FitR") => number(5).map(|top| (number(2).unwrap_or(0.0), top)),
            _ => None,
        };
        let y = place.map(|(x, y)| page.point([x, y]).y.clamp(0.0, page.height));
        Some(Target::Page { index, y })
    }

    /// Where an outline entry or a link leads.
    fn target(&self, document: &Document, dict: &Dict, pages: &[Placement]) -> Option<Target> {
        if let Some(place) = dict.get("Dest") {
            return self.destination(document, place, pages);
        }
        let Object::Dict(action) = get(document, dict, "A") else {
            return None;
        };
        match get(document, &action, "S").as_name()? {
            b"GoTo" => self.destination(document, action.get("D")?, pages),
            b"URI" => {
                let Object::String(url) = get(document, &action, "URI") else {
                    return None;
                };
                let url = String::from_utf8(url).ok()?;
                Some(Target::Web(web_address(&url)?.to_owned()))
            }
            _ => None,
        }
    }

    /// The links of a page, the topmost first.
    pub fn links(&self, document: &Document, index: usize, pages: &[Placement]) -> Vec<Link> {
        let (Ok(page), Some(place)) = (document.page(index), pages.get(index)) else {
            return Vec::new();
        };
        let Object::Array(notes) = get(document, &page.dict, "Annots") else {
            return Vec::new();
        };
        let link = |note: &Object| {
            let Object::Dict(note) = document.resolve(note).ok()? else {
                return None;
            };
            if get(document, &note, "Subtype").as_name() != Some(b"Link") {
                return None;
            }
            // Hidden, or not to be shown on a screen.
            if get(document, &note, "F").as_int().unwrap_or(0) & 0x22 != 0 {
                return None;
            }
            let rect = get(document, &note, "Rect");
            let mut corners = [0.0; 4];
            for (corner, value) in corners.iter_mut().zip(rect.as_array()?) {
                *corner = document.resolve(value).ok()?.as_number()?;
            }
            Some(Link {
                rect: place.rect(corners),
                target: self.target(document, &note, pages)?,
            })
        };
        notes
            .iter()
            .rev()
            .take(MAX_LINKS)
            .filter_map(link)
            .collect()
    }
}

/// The outline in reading order.
pub fn outline(document: &Document, places: &Places, pages: &[Placement]) -> Vec<Entry> {
    let mut entries = Vec::new();
    let Ok(catalog) = document.catalog() else {
        return entries;
    };
    let Object::Dict(root) = get(document, &catalog, "Outlines") else {
        return entries;
    };
    let mut seen = HashSet::new();
    let mut waiting: Vec<(Object, usize)> = Vec::new();
    waiting.extend(root.get("First").map(|first| (first.clone(), 0)));
    while let Some((object, level)) = waiting.pop() {
        // Entries are always referred to, so a circle comes back to a number.
        let fresh = object.as_reference().is_some_and(|r| seen.insert(r.number));
        if !fresh || entries.len() >= MAX_ENTRIES {
            continue;
        }
        let Ok(Object::Dict(entry)) = document.resolve(&object) else {
            continue;
        };
        let title = match get(document, &entry, "Title") {
            Object::String(title) => text_string(&title),
            _ => String::new(),
        };
        entries.push(Entry {
            title: title.split_whitespace().collect::<Vec<_>>().join(" "),
            level,
            target: places.target(document, &entry, pages),
        });
        waiting.extend(entry.get("Next").map(|next| (next.clone(), level)));
        if level + 1 < MAX_LEVEL {
            waiting.extend(entry.get("First").map(|first| (first.clone(), level + 1)));
        }
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::super::file::PdfFile;
    use super::*;

    const FILE: &[u8] = b"%PDF-1.4
1 0 obj<</Type/Catalog/Pages 2 0 R/Outlines 6 0 R/Names<</Dests 12 0 R>>/Dests<</old[4 0 R/Fit]>>>>endobj
2 0 obj<</Type/Pages/Kids[3 0 R 5 0 R]/Count 2/MediaBox[0 0 200 300]>>endobj
3 0 obj<</Type/Page/Parent 2 0 R/Annots[
<</Subtype/Link/Rect[10 280 60 290]/A<</S/URI/URI(https://example.org/a?b=1)>>>>
<</Subtype/Link/Rect[10 260 60 270]/Dest(part two)>>
<</Subtype/Link/Rect[10 240 60 250]/A<</S/Launch/F(calc.exe)>>>>
<</Subtype/Link/Rect[10 220 60 230]/A<</S/URI/URI(file:///C:/Windows)>>>>
<</Subtype/Link/Rect[10 200 60 210]/A<</S/JavaScript/JS(app.alert(1))>>>>
<</Subtype/Text/Rect[10 180 60 190]/A<</S/GoTo/D[4 0 R/Fit]>>>>
]>>endobj
4 0 obj<</Type/Page/Parent 5 0 R/Rotate 90>>endobj
5 0 obj<</Type/Pages/Parent 2 0 R/Kids[4 0 R]/Count 1>>endobj
6 0 obj<</Type/Outlines/First 7 0 R/Last 9 0 R>>endobj
7 0 obj<</Title(First  part)/Dest[3 0 R/XYZ 0 250 null]/Next 9 0 R/First 8 0 R>>endobj
8 0 obj<</Title<FEFF0928092E0938094D0924>/A<</S/GoTo/D/old>>/Next 7 0 R>>endobj
9 0 obj<</Title(Script)/A<</S/JavaScript/JS(x)>>>>endobj
12 0 obj<</Kids[13 0 R 12 0 R]>>endobj
13 0 obj<</Limits[(part two)(part two)]/Names[(part two)<</D[4 0 R/FitH 100]>>]>>endobj
trailer<</Root 1 0 R>>
";

    #[test]
    fn the_outline_leads_to_pages_and_ends_despite_circles() {
        let file = PdfFile::open(FILE.to_vec(), "").unwrap();
        let titles = file.outline.iter().map(|e| (e.title.as_str(), e.level));
        let titles: Vec<_> = titles.collect();
        assert_eq!(
            titles,
            [
                ("First part", 0),
                ("\u{928}\u{92e}\u{938}\u{94d}\u{924}", 1),
                ("Script", 0)
            ]
        );
        let page = |index, y| Some(Target::Page { index, y });
        assert_eq!(file.outline[0].target, page(0, Some(50.0)));
        assert_eq!(file.outline[1].target, page(1, None));
        assert_eq!(file.outline[2].target, None);
    }

    #[test]
    fn links_lead_into_the_file_or_to_the_web_only() {
        let file = PdfFile::open(FILE.to_vec(), "").unwrap();
        let links = file.places.links(&file.document, 0, &file.pages);
        assert_eq!(links.len(), 2);
        assert_eq!(
            links[1].target,
            Target::Web("https://example.org/a?b=1".into())
        );
        assert_eq!(links[1].rect, Rect::new(10.0, 10.0, 50.0, 10.0));
        // On the turned page y = 100 is x = 100 from the left; its x = 0 is
        // the top.
        assert_eq!(
            links[0].target,
            Target::Page {
                index: 1,
                y: Some(0.0)
            }
        );
        assert_eq!((file.pages[1].width, file.pages[1].height), (300.0, 200.0));
    }

    #[test]
    fn only_web_and_mail_addresses_are_opened() {
        for good in [
            "https://a.org",
            "HTTP://a.org/x",
            " mailto:a@b.np ",
            "https://ne.wikipedia.org/wiki/नेपाल",
        ] {
            assert_eq!(web_address(good), Some(good.trim()));
        }
        for bad in [
            "file:///c:/x",
            "javascript:alert(1)",
            "C:\\Windows\\notepad.exe",
            "a.org",
            "",
            "https:",
            "https://",
            "http:/x",
            "https://a b",
            "https://a\n.org",
            "ms-settings:x",
            "\\\\server\\share",
            "https://a.org\" & calc",
            "mailto:",
        ] {
            assert_eq!(web_address(bad), None, "{bad}");
        }
    }
}
