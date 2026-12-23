//! The table of authorities of a legal text: the laws and judgments it
//! cites, marked with `TA` fields, and the list made from them (`TOA`).

use std::collections::{BTreeMap, BTreeSet};

use super::index::{quoted, sort_key};
use super::*;

/// The kinds of authorities, by their numbers in files less one.
pub const AUTHORITIES: [&str; 7] = [
    "Cases",
    "Statutes",
    "Other Authorities",
    "Rules",
    "Treatises",
    "Regulations",
    "Constitutional Provisions",
];
/// From so many pages on it can say "passim": everywhere.
const PASSIM: usize = 5;

/// A law or judgment as it is listed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Citation {
    /// As the table shows it.
    pub long: String,
    /// As the text names it later on; it tells the authorities apart.
    pub short: String,
    /// The place in [`AUTHORITIES`].
    pub kind: usize,
}

/// By kind and name: what is shown, and the pages.
type Listed = BTreeMap<(usize, (String, String)), (Citation, Vec<String>)>;

impl Doc {
    /// Marks the text before `at` as a citation. The `first` one says how
    /// it is listed, the others only that it is there again.
    pub fn insert_citation_mark(
        &self,
        at: Pos,
        mark: &Citation,
        first: bool,
    ) -> Result<Vec<DocOp>, DocError> {
        let short = quoted(&mark.short);
        let code = match first {
            true => format!(
                "TA \\l {} \\s {short} \\c {}",
                quoted(&mark.long),
                mark.kind + 1
            ),
            false => format!("TA \\s {short}"),
        };
        self.insert_field(at, &code, "")
    }

    /// The paragraphs where an authority with this short name is marked.
    pub fn citation_places(&self, short: &str) -> Vec<BlockId> {
        let short = short.trim().to_lowercase();
        let marks = self.fields().into_iter().filter(|f| f.name() == "TA");
        marks
            .filter(|f| {
                let args = f.args();
                let own = args.switch('s').unwrap_or("");
                own.trim().to_lowercase() == short
            })
            .map(|f| f.start.block)
            .collect()
    }

    /// The authorities that are marked, by kind and name, each with the
    /// number of its places.
    pub fn citations(&self) -> Vec<(Citation, usize)> {
        // Each place counts, also two on one page.
        let all = self.authorities(&|p| Some(format!("{p:?}")));
        all.into_values().map(|(c, p)| (c, p.len())).collect()
    }

    fn authorities(&self, pages: PageLabels) -> Listed {
        let marks: Vec<(Field, Citation)> = self
            .fields()
            .into_iter()
            .filter(|f| f.name() == "TA")
            .map(|f| {
                let args = f.args();
                let text = |c| args.switch(c).unwrap_or("").trim().to_string();
                let kind = text('c').parse::<usize>().unwrap_or(1).clamp(1, 16) - 1;
                let (long, short) = (text('l'), text('s'));
                let mark = Citation { long, short, kind };
                (f, mark)
            })
            .collect();
        // What a short name stands for, wherever it is told.
        let mut full: HashMap<String, &Citation> = HashMap::new();
        for (_, m) in marks.iter().filter(|m| !m.1.long.is_empty()) {
            if !m.short.is_empty() {
                full.entry(m.short.to_lowercase()).or_insert(m);
            }
        }
        let mut out = Listed::new();
        for (f, mark) in &marks {
            let known = full.get(&mark.short.to_lowercase()).copied();
            let shown = match (mark.long.is_empty(), known) {
                (false, _) => mark,
                (true, Some(known)) => known,
                (true, None) if mark.short.is_empty() => continue,
                (true, None) => mark,
            };
            let name = match shown.long.is_empty() {
                true => &shown.short,
                false => &shown.long,
            };
            let place = out.entry((shown.kind, sort_key(name)));
            let place = place.or_insert_with(|| (shown.clone(), Vec::new()));
            let page = pages(f.start).unwrap_or_else(|| "?".into());
            if !place.1.contains(&page) {
                place.1.push(page);
            }
        }
        out
    }

    fn authority_lines(
        &self,
        code: &str,
        near: Option<BlockId>,
        pages: PageLabels,
        ops: &mut Vec<DocOp>,
    ) -> Vec<(ParaFormat, RichText)> {
        let args = FieldArgs::parse(code);
        let kind = args
            .switch('c')
            .and_then(|c| c.trim().parse::<usize>().ok());
        let on = |c| args.switch(c).is_some();
        let own = |c| args.switch(c).filter(|s| !s.is_empty()).map(clean_text);
        let between = own('l').unwrap_or_else(|| ", ".into());
        let found = self.authorities(pages);
        let mut lines = found
            .into_values()
            .filter(|(c, _)| kind.is_none_or(|k| k == c.kind + 1))
            .peekable();
        let plain = CharFormat::default();
        if lines.peek().is_none() {
            let text = RichText::plain("No table of authorities entries found.", plain);
            return vec![(ParaFormat::default(), text)];
        }
        let near = near.or(self.body().first().copied());
        let page = near.and_then(|b| self.section_page(self.section_of(b)?));
        let page = page.copied().unwrap_or(self.page);
        let width = page.columns.layout(page.text_width());
        let width = width.first().map_or(page.text_width(), |c| c.width);
        let mut out = Vec::new();
        if let Some(k) = kind.filter(|_| on('h')) {
            let title = AUTHORITIES.get(k.wrapping_sub(1));
            let title = title.map_or_else(|| k.to_string(), |t| t.to_string());
            let format = ParaFormat {
                style: self.need_style("toa heading", ops),
                ..ParaFormat::default()
            };
            out.push((format, RichText::plain(&title, plain.clone())));
        }
        let gap = own('e');
        let format = ParaFormat {
            style: self.need_style("table of authorities", ops),
            tabs: gap.is_none().then(|| {
                Arc::from(vec![TabStop {
                    pos: width,
                    align: TabAlign::Right,
                    leader: TabLeader::Dot,
                }])
            }),
            ..ParaFormat::default()
        };
        for (c, places) in lines {
            let name = if c.long.is_empty() { &c.short } else { &c.long };
            let places = match on('p') && places.len() >= PASSIM {
                true => "passim".to_string(),
                false => places.join(&between),
            };
            let gap = gap.as_deref().unwrap_or("\t");
            let text = format!("{}{gap}{places}", clean_text(name));
            out.push((format.clone(), RichText::plain(&text, plain.clone())));
        }
        out
    }

    /// Puts tables of authorities after a block of the body, or at its
    /// start: one of each kind that is cited, or only of `kind`. The pages
    /// are as for [`Doc::insert_toc`].
    pub fn insert_authorities(
        &mut self,
        after: Option<BlockId>,
        kind: Option<usize>,
        passim: bool,
        pages: PageLabels,
    ) -> Result<Vec<DocOp>, DocError> {
        if let Some(b) = after
            && self.parent(b) != Some(Container::Body)
        {
            return Err(DocError::NotInContainer(b));
        }
        let kinds: BTreeSet<usize> = match kind {
            Some(kind) => [kind].into(),
            None => self.citations().iter().map(|c| c.0.kind).collect(),
        };
        let mut ops = Vec::new();
        let mut after = after;
        for kind in kinds {
            let p = if passim { " \\p" } else { "" };
            let code = format!("TOA \\h \\c \"{}\"{p}", kind + 1);
            let lines = self.authority_lines(&code, after, pages, &mut ops);
            let blocks = self.field_blocks(None, &code, lines, &mut ops);
            let last = blocks.top.last().copied();
            ops.push(DocOp::InsertBlocks {
                parent: Container::Body,
                after,
                blocks,
            });
            after = last;
        }
        Ok(ops)
    }

    /// Makes the tables of authorities in the document anew where they
    /// differ.
    pub fn update_authorities(&self, pages: PageLabels) -> Vec<DocOp> {
        self.update_lists("TOA", |f, ops| {
            self.authority_lines(&f.code, Some(f.start.block), pages, ops)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::Document;

    fn add(doc: &mut Doc, long: &str, short: &str, kind: usize, first: bool) {
        let p = Paragraph::new("x", Default::default());
        let b = doc.append(Container::Body, Block::Paragraph(p)).unwrap();
        let mark = Citation {
            long: long.into(),
            short: short.into(),
            kind,
        };
        let ops = doc.insert_citation_mark(Pos::new(b, 1), &mark, first);
        ops.unwrap()
            .iter()
            .for_each(|op| drop(doc.apply(op).unwrap()));
    }

    /// Every paragraph on a page of its own.
    fn page(doc: &Doc) -> impl Fn(Pos) -> Option<String> + use<> {
        let places = doc.body().iter().enumerate();
        let at: HashMap<BlockId, usize> = places.map(|(i, b)| (*b, i)).collect();
        move |p| Some(at.get(&p.block)?.to_string())
    }

    fn texts(doc: &Doc) -> Vec<String> {
        let text = |b: &BlockId| doc.paragraph(*b).unwrap().text.text.replace(OBJECT, "");
        doc.body()
            .iter()
            .map(text)
            .filter(|t| t != "x" && !t.is_empty())
            .collect()
    }

    #[test]
    fn each_kind_has_a_table_with_the_pages_of_its_authorities() {
        let mut doc = Doc::new();
        add(
            &mut doc,
            "Rai v. \"Thapa\", 12 NKP 4 (2020)",
            "Rai",
            0,
            true,
        );
        add(&mut doc, "नेपालको संविधान", "संविधान", 6, true);
        add(&mut doc, "", "rai", 0, false);
        add(&mut doc, "Adhikari v. Karki", "Adhikari", 0, true);
        for _ in 0..4 {
            add(&mut doc, "", "Rai", 0, false);
        }
        let page = page(&doc);
        assert_eq!(doc.citations().len(), 3);
        assert_eq!(doc.citations()[1].1, 6);
        let ops = doc.insert_authorities(None, None, true, &page).unwrap();
        ops.iter().for_each(|op| drop(doc.apply(op).unwrap()));
        assert_eq!(
            texts(&doc),
            [
                "Cases",
                "Adhikari v. Karki\t4",
                "Rai v. \"Thapa\", 12 NKP 4 (2020)\tpassim",
                "Constitutional Provisions",
                "नेपालको संविधान\t2",
            ]
        );
        assert!(doc.style_named("toa heading").is_some());
        assert!(doc.update_authorities(&page).is_empty());
        // One more, and the table has it.
        add(&mut doc, "Basnet v. State", "Basnet", 0, true);
        let ops = doc.update_authorities(&page);
        ops.iter().for_each(|op| drop(doc.apply(op).unwrap()));
        assert_eq!(texts(&doc)[2], "Basnet v. State\t?");
    }

    #[test]
    fn a_table_as_word_describes_it() {
        let mut doc = Doc::new();
        add(&mut doc, "A", "a", 1, true);
        add(&mut doc, "", "a", 0, false);
        let page = page(&doc);
        let lines = |code: &str| {
            let lines = doc.authority_lines(code, None, &page, &mut Vec::new());
            lines.into_iter().map(|l| l.1.text).collect::<Vec<_>>()
        };
        assert_eq!(lines(r#"TOA \c "2" \e "; " \l " and ""#), ["A; 1 and 2"]);
        assert_eq!(lines("TOA"), ["A\t1, 2"]);
        let none = "No table of authorities entries found.";
        assert_eq!(lines(r#"TOA \h \c "1" \p"#), [none]);
    }
}
