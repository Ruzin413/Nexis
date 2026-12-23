//! The index at the back of a book: marks in the text (`XE` fields) and the
//! list made from them (an `INDEX` field).

use std::collections::BTreeMap;

use super::*;

/// What a place in the text is listed under.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct IndexMark {
    pub entry: String,
    /// The part of the entry it belongs to, or nothing.
    pub sub: String,
    /// Another entry to look at, shown instead of the page.
    pub see: String,
}

/// Quotes a word of a field code.
pub(super) fn quoted(text: &str) -> String {
    let text = clean_text(text.trim());
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// `main:sub:...` at the colons that are not escaped.
fn parts(entry: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut chars = entry.chars();
    while let Some(c) = chars.next() {
        let last = out.last_mut().expect("begins with one");
        match c {
            '\\' => last.extend(chars.next()),
            ':' => out.push(String::new()),
            c => last.push(c),
        }
    }
    out.iter_mut().for_each(|p| *p = p.trim().to_string());
    out.retain(|p| !p.is_empty());
    out
}

/// Entries are sorted as they are read, whatever their case.
pub(super) fn sort_key(s: &str) -> (String, String) {
    let letters = s
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == ' ' || is_mark(*c));
    (letters.collect::<String>().to_lowercase(), s.into())
}

/// A sign on a letter of Devanagari.
fn is_mark(c: char) -> bool {
    matches!(c, '\u{900}'..='\u{903}' | '\u{93A}'..='\u{94F}' | '\u{951}'..='\u{957}' | '\u{962}' | '\u{963}')
}

/// The letter an entry stands under.
fn letter(s: &str) -> String {
    let first = s.chars().find(|c| c.is_alphanumeric());
    match first {
        Some(c) if c.is_numeric() => "0\u{2013}9".into(),
        Some(c) => c.to_uppercase().collect(),
        None => "#".into(),
    }
}

/// The places of an entry: its pages, and other entries to look at.
#[derive(Default)]
struct Places {
    /// In reading order, as shown, with whether it is bold and italic.
    pages: Vec<(String, bool, bool)>,
    see: Vec<String>,
}

type Names = Vec<(String, String)>;

impl Doc {
    /// Marks the text before `at` for the index.
    pub fn insert_index_mark(&self, at: Pos, mark: &IndexMark) -> Result<Vec<DocOp>, DocError> {
        let colon = |s: &str| s.trim().replace(':', "\\:");
        let mut entry = colon(&mark.entry);
        if !mark.sub.trim().is_empty() {
            entry = format!("{entry}:{}", colon(&mark.sub));
        }
        // The colon keeps its backslash only in the entry, not in the code.
        let entry = quoted(&entry).replace("\\\\:", "\\:");
        let mut code = format!("XE {entry}");
        if !mark.see.trim().is_empty() {
            code = format!("{code} \\t {}", quoted(&mark.see));
        }
        self.insert_field(at, &code, "")
    }

    /// Every entry of the index as it is, with the number of places.
    pub fn index_entries(&self) -> Vec<(String, usize)> {
        // Each place counts, also two on one page.
        let found = self.index_places(&|p| Some(format!("{p:?}")), "");
        let name = |k: &Names| {
            let all: Vec<&str> = k.iter().map(|n| n.1.as_str()).collect();
            all.join(", ")
        };
        found
            .iter()
            .map(|(k, p)| (name(k), p.pages.len() + p.see.len()))
            .filter(|e| e.1 > 0)
            .collect()
    }

    fn index_places(&self, pages: PageLabels, only: &str) -> BTreeMap<Names, Places> {
        let mut out: BTreeMap<Names, Places> = BTreeMap::new();
        for f in self.fields() {
            // `args` takes the backslashes off, which the entry needs.
            let is = f.code.trim_start().get(..3);
            if !is.is_some_and(|n| n.eq_ignore_ascii_case("XE ")) {
                continue;
            }
            let args = f.args();
            if !args.switch('f').unwrap_or("").eq_ignore_ascii_case(only) {
                continue;
            }
            let Some(entry) = entry_of(&f.code) else {
                continue;
            };
            let names: Names = parts(&entry).iter().map(|p| sort_key(p)).collect();
            if names.is_empty() {
                continue;
            }
            // Entries above it are there too, though without pages.
            for n in 1..names.len() {
                out.entry(names[..n].to_vec()).or_default();
            }
            let place = out.entry(names).or_default();
            if let Some(see) = args.switch('t').filter(|t| !t.is_empty()) {
                if !place.see.iter().any(|s| s == see) {
                    place.see.push(see.into());
                }
                continue;
            }
            let on = |c| args.switch(c).is_some();
            let mut page = pages(f.start).unwrap_or_else(|| "?".into());
            if let Some(range) = args.switch('r')
                && let Some(b) = self.bookmark(range)
                && let (Some(from), Some(to)) = (pages(b.start), pages(b.end))
            {
                page = match from == to {
                    true => from,
                    false => format!("{from}\u{2013}{to}"),
                };
            }
            if !place.pages.iter().any(|p| p.0 == page) {
                place.pages.push((page, on('b'), on('i')));
            }
        }
        out
    }

    fn index_lines(
        &self,
        code: &str,
        pages: PageLabels,
        ops: &mut Vec<DocOp>,
    ) -> Vec<(ParaFormat, RichText)> {
        let args = FieldArgs::parse(code);
        let found = self.index_places(pages, args.switch('f').unwrap_or(""));
        let plain = CharFormat::default();
        if found.is_empty() {
            let text = RichText::plain("No index entries found.", plain);
            return vec![(ParaFormat::default(), text)];
        }
        let before = args.switch('e').filter(|e| !e.is_empty()).unwrap_or(", ");
        let between = args.switch('l').filter(|l| !l.is_empty()).unwrap_or(", ");
        let headed = args.switch('h').is_some_and(|h| !h.trim().is_empty());
        let mut styles = HashMap::new();
        let mut format = |name: String, ops: &mut Vec<DocOp>| ParaFormat {
            style: styles
                .entry(name.clone())
                .or_insert_with(|| self.need_style(&name, ops))
                .clone(),
            ..ParaFormat::default()
        };
        let mut out = Vec::new();
        let mut under = String::new();
        for (names, places) in &found {
            let own = &names[names.len() - 1].1;
            if headed && names.len() == 1 {
                let now = letter(own);
                if now != under {
                    let text = RichText::plain(&now, plain.clone());
                    out.push((format("index heading".into(), ops), text));
                    under = now;
                }
            }
            let mut text = RichText::plain(&clean_text(own), plain.clone());
            for (i, (page, bold, italic)) in places.pages.iter().enumerate() {
                text.push_str(if i == 0 { before } else { between }, plain.clone());
                let look = CharFormat {
                    bold: bold.then_some(true),
                    italic: italic.then_some(true),
                    ..plain.clone()
                };
                text.push_str(page, look);
            }
            for see in &places.see {
                text.push_str(". ", plain.clone());
                let look = CharFormat {
                    italic: Some(true),
                    ..plain.clone()
                };
                text.push_str(&clean_text(see), look);
            }
            let level = names.len().min(9);
            out.push((format(format!("index {level}"), ops), text));
        }
        out
    }

    /// Puts an index after a block of the body, or at its start. The pages
    /// are as for [`Doc::insert_toc`].
    pub fn insert_index_list(
        &mut self,
        after: Option<BlockId>,
        title: Option<&str>,
        pages: PageLabels,
    ) -> Result<(BlockId, Vec<DocOp>), DocError> {
        let code = "INDEX \\h \"A\" \\z \"1033\"";
        if let Some(b) = after
            && self.parent(b) != Some(Container::Body)
        {
            return Err(DocError::NotInContainer(b));
        }
        let mut ops = Vec::new();
        let lines = self.index_lines(code, pages, &mut ops);
        let blocks = self.field_blocks(title, code, lines, &mut ops);
        let first = blocks.top[0];
        ops.push(DocOp::InsertBlocks {
            parent: Container::Body,
            after,
            blocks,
        });
        Ok((first, ops))
    }

    /// Makes the indexes in the document anew where they differ.
    pub fn update_index(&self, pages: PageLabels) -> Vec<DocOp> {
        let make = |f: &Field, ops: &mut Vec<DocOp>| self.index_lines(&f.code, pages, ops);
        self.update_lists("INDEX", make)
    }

    /// Makes the results of all fields called `name`, which are paragraphs,
    /// anew where they differ.
    pub(super) fn update_lists(
        &self,
        name: &str,
        make: impl Fn(&Field, &mut Vec<DocOp>) -> Vec<(ParaFormat, RichText)>,
    ) -> Vec<DocOp> {
        let mut out = Vec::new();
        let mut new_ids = 0;
        let mut fields = self.fields();
        fields.retain(|f| !f.simple && f.name() == name);
        // From the last one on, so that places stay right.
        for f in fields.iter().rev() {
            let mut ops = Vec::new();
            let lines = make(f, &mut ops);
            if self.shows_lines(f, &lines) {
                continue;
            }
            if self
                .replace_lines(f, lines, &mut new_ids, &mut ops)
                .is_some()
            {
                out.extend(ops);
            }
        }
        out
    }

    /// Whether the result of a field has these lines, in these styles.
    fn shows_lines(&self, f: &Field, lines: &[(ParaFormat, RichText)]) -> bool {
        let Some(siblings) = self.parent(f.start.block).and_then(|p| self.children(p)) else {
            return false;
        };
        let (Some(first), Some(last)) = (self.index_of(f.start.block), self.index_of(f.end.block))
        else {
            return false;
        };
        let Some(blocks) = siblings.get(first..=last) else {
            return false;
        };
        let mut old = Vec::new();
        for (i, b) in blocks.iter().enumerate() {
            let Some(p) = self.paragraph(*b) else {
                return false;
            };
            let from = if i == 0 { f.result.offset } else { 0 };
            let to = match i + 1 == blocks.len() {
                true => f.end.offset,
                false => p.text.len(),
            };
            // The end mark has a paragraph of its own.
            if i > 0 && i + 1 == blocks.len() && from == to {
                break;
            }
            old.push((&p.format.style, p.text.shown(from..to)));
        }
        old.len() == lines.len()
            && old
                .iter()
                .zip(lines)
                .all(|(o, n)| *o.0 == n.0.style && o.1 == n.1.text)
    }
}

/// The entry in the code of an `XE` field, with its escaped colons.
fn entry_of(code: &str) -> Option<String> {
    let rest = code.trim_start()[2..].trim_start();
    let mut chars = rest.chars();
    if !matches!(chars.next()?, '"' | '\u{201C}' | '\u{201D}') {
        return rest.split_whitespace().next().map(str::to_string);
    }
    let mut out = String::new();
    while let Some(c) = chars.next() {
        match c {
            '"' | '\u{201C}' | '\u{201D}' => return Some(out),
            '\\' => match chars.next()? {
                // Still a part of the name for `parts`.
                c @ (':' | '\\') => out.extend(['\\', c]),
                c => out.push(c),
            },
            c => out.push(c),
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::Document;

    fn book(marks: &[(&str, &str, &str)]) -> Doc {
        let mut doc = Doc::new();
        for (entry, sub, see) in marks {
            let b = doc
                .append(
                    Container::Body,
                    Block::Paragraph(Paragraph::new("x", Default::default())),
                )
                .unwrap();
            let mark = IndexMark {
                entry: entry.to_string(),
                sub: sub.to_string(),
                see: see.to_string(),
            };
            for op in doc.insert_index_mark(Pos::new(b, 1), &mark).unwrap() {
                doc.apply(&op).unwrap();
            }
        }
        doc
    }

    /// Two paragraphs on a page.
    fn page(doc: &Doc) -> impl Fn(Pos) -> Option<String> + use<> {
        let at: HashMap<BlockId, usize> = doc
            .body()
            .iter()
            .enumerate()
            .map(|(i, b)| (*b, i))
            .collect();
        move |p| Some((at.get(&p.block)? / 2 + 1).to_string())
    }

    fn lines(doc: &Doc) -> Vec<String> {
        let f = doc
            .fields()
            .into_iter()
            .find(|f| f.name() == "INDEX")
            .unwrap();
        let from = doc.index_of(f.start.block).unwrap();
        let to = doc.index_of(f.end.block).unwrap();
        let text = |b: &BlockId| doc.paragraph(*b).unwrap().text.text.replace(OBJECT, "");
        doc.body()[from..to].iter().map(text).collect()
    }

    #[test]
    fn an_index_sorts_its_entries_under_letters() {
        let marks = [
            ("rice", "", ""),
            ("Rice", "red", ""),
            ("rice", "", ""),
            ("apple", "", ""),
            ("rice", "", ""),
            ("नेपाल", "", ""),
            ("paddy", "", "See rice"),
            ("a: \"b\" \\ c", "", ""),
        ];
        let mut doc = book(&marks);
        let page = page(&doc);
        let (_, ops) = doc.insert_index_list(None, Some("Index"), &page).unwrap();
        ops.iter().for_each(|op| drop(doc.apply(op).unwrap()));
        assert_eq!(
            lines(&doc),
            [
                "A",
                "a: \"b\" \\ c, 5",
                "apple, 3",
                "P",
                "paddy. See rice",
                "R",
                "Rice",
                "red, 2",
                "rice, 1, 2, 3",
                "न",
                "नेपाल, 4"
            ]
        );
        assert!(doc.update_index(&page).is_empty());
        let style = |name: &str| doc.style_named(name).is_some();
        assert!(style("index 1") && style("index 2") && style("index heading"));
        // One more entry, and the index has it.
        let b = doc.body()[doc.body().len() - 1];
        let mark = IndexMark {
            entry: "zinc".into(),
            ..IndexMark::default()
        };
        for op in doc.insert_index_mark(Pos::new(b, 0), &mark).unwrap() {
            doc.apply(&op).unwrap();
        }
        let ops = doc.update_index(&page);
        ops.iter().for_each(|op| drop(doc.apply(op).unwrap()));
        let all = lines(&doc);
        assert_eq!(all[9..11], ["Z", "zinc, 5"]);
        assert_eq!(doc.index_entries().len(), 7);
    }

    #[test]
    fn marks_as_word_writes_them() {
        for (code, names) in [
            (r#"XE "Trees:oak:red" \b"#, vec!["Trees", "oak", "red"]),
            (r#"XE "Time\: now""#, vec!["Time: now"]),
            ("XE \u{201C}curly\u{201D}", vec!["curly"]),
            ("XE plain more", vec!["plain"]),
            (r#"XE """#, vec![]),
        ] {
            assert_eq!(parts(&entry_of(code).unwrap()), names, "{code}");
        }
    }

    #[test]
    fn a_document_without_marks_says_so() {
        let mut doc = Doc::new();
        let (_, ops) = doc.insert_index_list(None, None, &|_| None).unwrap();
        ops.iter().for_each(|op| drop(doc.apply(op).unwrap()));
        assert_eq!(lines(&doc), ["No index entries found."]);
    }
}
