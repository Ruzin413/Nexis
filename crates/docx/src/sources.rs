//! What the document cites: a `b:Sources` part in `customXml`.

use std::sync::Arc;

use ed_model::doc::{CiteStyle, Doc, Person, Source, SourceDate, SourceKind};
use ed_opc::{Package, Relationship, resolve_target};

use crate::props::W;
use crate::xml::{self, Node, Tree};
use crate::{DocxFile, Error, REL_BASE};

const NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/bibliography";
const PROPS_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/customXml";
const PROPS_CT: &str = "application/vnd.openxmlformats-officedocument.customXmlProperties+xml";

const KINDS: [(SourceKind, &str); 10] = [
    (SourceKind::Book, "Book"),
    (SourceKind::BookSection, "BookSection"),
    (SourceKind::JournalArticle, "JournalArticle"),
    (SourceKind::PeriodicalArticle, "ArticleInAPeriodical"),
    (SourceKind::ConferencePaper, "ConferenceProceedings"),
    (SourceKind::Report, "Report"),
    (SourceKind::WebPage, "InternetSite"),
    (SourceKind::Film, "Film"),
    (SourceKind::Interview, "Interview"),
    (SourceKind::Misc, "Misc"),
];

/// By the name of the style, and the file of Word's that makes it.
const STYLES: [(CiteStyle, &str, &str); 3] = [
    (CiteStyle::Apa, "APA", "\\APASixthEditionOfficeOnline.xsl"),
    (CiteStyle::Mla, "MLA", "\\MLASeventhEditionOfficeOnline.xsl"),
    (CiteStyle::Chicago, "Chicago", "\\CHICAGO.XSL"),
];

/// More than anybody cites; a file could say anything.
const MOST: usize = 20_000;

/// The part as it was read.
#[derive(Clone, Debug, Default)]
pub(crate) struct Sources {
    part: Option<String>,
    was: Vec<Source>,
    /// The markup of each source.
    raw: Vec<String>,
    style: CiteStyle,
}

/// The element of a source that says what it is part of.
fn within_name(kind: &SourceKind) -> &'static str {
    match kind {
        SourceKind::JournalArticle => "JournalName",
        SourceKind::PeriodicalArticle => "PeriodicalTitle",
        SourceKind::ConferencePaper => "ConferenceName",
        SourceKind::WebPage => "InternetSiteTitle",
        _ => "BookTitle",
    }
}

fn publisher_name(kind: &SourceKind) -> &'static str {
    match kind {
        SourceKind::Report => "Institution",
        SourceKind::Film => "ProductionCompany",
        _ => "Publisher",
    }
}

fn people(text: &str, list: &Node, w: &W, part: &str) -> Result<Vec<Person>, Error> {
    let mut out = Vec::new();
    for p in xml::children(text, list, part)? {
        if !p.is(w.p(), "Person") {
            continue;
        }
        let mut person = Person::default();
        for n in xml::children(text, &p, part)? {
            let value = xml::text_in(text, n.inner(), part)?;
            match n.local.as_str() {
                "Last" => person.last = value,
                "First" => person.first = value,
                "Middle" => person.middle = value,
                _ => {}
            }
        }
        out.push(person);
    }
    Ok(out)
}

fn read_source(text: &str, node: &Node, w: &W, part: &str) -> Result<Source, Error> {
    let kids = xml::children(text, node, part)?;
    let mut s = Source::default();
    let value = |n: &Node| xml::text_in(text, n.inner(), part).map(|t| t.trim().to_string());
    for k in kids.iter().filter(|k| k.is(w.p(), "SourceType")) {
        let name = value(k)?;
        let known = KINDS.iter().find(|n| n.1 == name).map(|n| n.0.clone());
        s.kind = known.unwrap_or(match name.as_str() {
            "DocumentFromInternetSite" => SourceKind::WebPage,
            _ => SourceKind::Other(name),
        });
    }
    let mut rest = String::new();
    for k in &kids {
        if k.prefix != w.p() {
            rest.push_str(k.text(text));
            continue;
        }
        let to = match k.local.as_str() {
            "Tag" => &mut s.tag,
            "Title" => &mut s.title,
            "Year" => &mut s.date.year,
            "Month" => &mut s.date.month,
            "Day" => &mut s.date.day,
            "City" => &mut s.city,
            "Edition" => &mut s.edition,
            "Volume" => &mut s.volume,
            "Issue" => &mut s.issue,
            "Pages" => &mut s.pages,
            "URL" => &mut s.url,
            "DOI" => &mut s.doi,
            "YearAccessed" => &mut s.accessed.year,
            "MonthAccessed" => &mut s.accessed.month,
            "DayAccessed" => &mut s.accessed.day,
            name if name == within_name(&s.kind) => &mut s.within,
            name if name == publisher_name(&s.kind) => &mut s.publisher,
            "SourceType" => continue,
            "Author" => {
                let mut others = String::new();
                for role in xml::children(text, k, part)? {
                    let list = xml::children(text, &role, part)?;
                    let names = list.iter().find(|n| n.is(w.p(), "NameList"));
                    let group = list.iter().find(|n| n.is(w.p(), "Corporate"));
                    match (role.local.as_str(), names, group) {
                        ("Author", Some(l), _) => s.authors = people(text, l, w, part)?,
                        ("Author", _, Some(g)) => s.group = value(g)?,
                        ("Editor", Some(l), _) => s.editors = people(text, l, w, part)?,
                        _ => others.push_str(role.text(text)),
                    }
                }
                if !others.is_empty() {
                    rest.push_str(&format!("<{0}>{others}</{0}>", w.q("Author")));
                }
                continue;
            }
            _ => {
                rest.push_str(k.text(text));
                continue;
            }
        };
        *to = value(k)?;
    }
    s.rest = Arc::from(rest);
    Ok(s)
}

fn prefix(text: &str, root: &Node) -> Option<W> {
    let used = &root.prefix;
    let tag = root.tag(text);
    let own = match used.is_empty() {
        true => tag.contains(&format!("xmlns=\"{NS}\"")),
        false => tag.contains(&format!("xmlns:{used}=\"{NS}\"")),
    };
    own.then(|| W(used.clone()))
}

/// The content of the control `i` when it is what Word puts around a
/// citation.
pub(crate) fn citation(tree: &Tree, i: usize, w: &W) -> Option<usize> {
    let pr = tree.child(i, w.p(), "sdtPr")?;
    tree.child(pr, w.p(), "citation")?;
    tree.child(i, w.p(), "sdtContent")
}

/// Reads the part, if one of those the document refers to is it.
pub(crate) fn read(package: &Package, rels: &[Relationship], main: &str, doc: &mut Doc) -> Sources {
    let customs = rels
        .iter()
        .filter(|r| !r.external && r.rel_type.ends_with("/customXml"));
    for r in customs {
        let Ok(part) = resolve_target(Some(main), &r.target) else {
            continue;
        };
        let bytes = package.part(&part).unwrap_or_default();
        let Ok(text) = xml::utf8(bytes, &part) else {
            continue;
        };
        // Any other data of a program can be here, of any size.
        if !text.contains(NS) {
            continue;
        }
        if let Ok(Some((found, raw, style))) = read_part(text, &part) {
            doc.sources = found.clone();
            doc.cite_style = style;
            return Sources {
                part: Some(part),
                was: found,
                raw,
                style,
            };
        }
    }
    Sources::default()
}

type Found = (Vec<Source>, Vec<String>, CiteStyle);

fn read_part(text: &str, part: &str) -> Result<Option<Found>, Error> {
    let root = xml::root(text, part)?;
    let Some(w) = prefix(text, &root).filter(|_| root.local == "Sources") else {
        return Ok(None);
    };
    let name = xml::attr(text, &root, "StyleName").unwrap_or_default();
    let file = xml::attr(text, &root, "SelectedStyle").unwrap_or_default();
    let says = format!("{name} {file}").to_uppercase();
    let style = STYLES.iter().find(|s| says.contains(&s.1.to_uppercase()));
    let style = style.map_or(CiteStyle::default(), |s| s.0);
    let (mut out, mut raw) = (Vec::new(), Vec::new());
    let kids = xml::children(text, &root, part)?;
    for k in kids.iter().filter(|k| k.is(w.p(), "Source")).take(MOST) {
        out.push(read_source(text, k, &w, part)?);
        raw.push(k.text(text).to_string());
    }
    Ok(Some((out, raw, style)))
}

fn write_people(people: &[Person], w: &W) -> String {
    let mut out = String::new();
    for p in people {
        let mut one = String::new();
        for (name, value) in [
            ("Last", &p.last),
            ("First", &p.first),
            ("Middle", &p.middle),
        ] {
            one.push_str(&element(name, value, w));
        }
        out.push_str(&format!("<{0}>{one}</{0}>", w.q("Person")));
    }
    format!("<{0}>{out}</{0}>", w.q("NameList"))
}

fn element(name: &str, value: &str, w: &W) -> String {
    match value.is_empty() {
        true => String::new(),
        false => format!("<{0}>{1}</{0}>", w.q(name), xml::escape_text(value)),
    }
}

fn write_source(s: &Source, w: &W) -> String {
    let kind = match &s.kind {
        SourceKind::Other(name) => name.as_str(),
        known => {
            let kind = KINDS.iter().find(|k| k.0 == *known);
            kind.map_or("Misc", |k| k.1)
        }
    };
    let mut out = element("Tag", &s.tag, w) + &element("SourceType", kind, w);
    let role = |name: &str, inner: String| format!("<{0}>{inner}</{0}>", w.q(name));
    let mut who = String::new();
    if !s.authors.is_empty() {
        who.push_str(&role("Author", write_people(&s.authors, w)));
    } else if !s.group.is_empty() {
        who.push_str(&role("Author", element("Corporate", &s.group, w)));
    }
    if !s.editors.is_empty() {
        who.push_str(&role("Editor", write_people(&s.editors, w)));
    }
    // Translators and the like stay beside them.
    let mut rest = s.rest.to_string();
    let author = w.q("Author");
    let others = rest.strip_prefix(&format!("<{author}>"));
    if let Some((inner, after)) = others.and_then(|o| o.split_once(&format!("</{author}>"))) {
        who.push_str(inner);
        rest = after.to_string();
    }
    if !who.is_empty() {
        out.push_str(&role("Author", who));
    }
    let SourceDate { year, month, day } = &s.date;
    let seen = &s.accessed;
    for (name, value) in [
        ("Title", &s.title),
        (within_name(&s.kind), &s.within),
        ("Year", year),
        ("Month", month),
        ("Day", day),
        ("City", &s.city),
        (publisher_name(&s.kind), &s.publisher),
        ("Edition", &s.edition),
        ("Volume", &s.volume),
        ("Issue", &s.issue),
        ("Pages", &s.pages),
        ("URL", &s.url),
        ("DOI", &s.doi),
        ("YearAccessed", &seen.year),
        ("MonthAccessed", &seen.month),
        ("DayAccessed", &seen.day),
    ] {
        out.push_str(&element(name, value, w));
    }
    format!("<{0}>{out}{rest}</{0}>", w.q("Source"))
}

impl DocxFile {
    pub(crate) fn save_sources(&self, doc: &Doc, package: &mut Package) -> Result<(), Error> {
        let had = &self.cited;
        if doc.sources == had.was && doc.cite_style == had.style {
            return Ok(());
        }
        let style = STYLES.iter().find(|s| s.0 == doc.cite_style);
        let (_, name, file) = style.unwrap_or(&STYLES[0]);
        let old = match &had.part {
            Some(part) => xml::utf8(package.part(part).unwrap_or_default(), part)?.to_string(),
            None => format!("<b:Sources xmlns:b=\"{NS}\" xmlns=\"{NS}\"/>"),
        };
        let part = had.part.as_deref().unwrap_or("sources");
        let root = xml::root(&old, part)?;
        let w = W(root.prefix.clone());
        let mut inner = String::new();
        for s in &doc.sources {
            match had.was.iter().position(|o| o == s) {
                Some(i) => inner.push_str(&had.raw[i]),
                None => inner.push_str(&write_source(s, &w)),
            }
        }
        let mut tag = root.tag(&old).to_string();
        if doc.cite_style != had.style || had.part.is_none() {
            let attrs = [
                ("SelectedStyle".to_string(), Some(file.to_string())),
                ("StyleName".to_string(), Some(name.to_string())),
            ];
            tag = xml::set_attrs(&tag, &attrs, part)?;
        }
        let new = format!("{}{inner}</{}>", xml::open_tag(&tag), w.q("Sources"));
        let text = xml::splice(&old, vec![(root.range(), new)]);
        match &had.part {
            Some(part) => crate::replace(package, part, "application/xml", text),
            None => self.add_sources(package, text),
        }
    }

    /// A new part with the part of its own that says what it is.
    fn add_sources(&self, package: &mut Package, text: String) -> Result<(), Error> {
        let free = |i: &usize| package.part(&format!("/customXml/item{i}.xml")).is_none();
        let i = (1..).find(free).unwrap_or(1);
        let item = format!("/customXml/item{i}.xml");
        let head = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"no\"?>\n";
        package.set_part(&item, "application/xml", format!("{head}{text}"))?;
        let id = package.unused_relationship_id(Some(&self.main.part))?;
        let rel = Relationship {
            id,
            rel_type: format!("{REL_BASE}customXml"),
            target: item.clone(),
            external: false,
        };
        package.add_relationship(Some(&self.main.part), rel)?;
        // Only has to differ from those of other parts in this file.
        let guid = format!("{{7C1E5A40-52B3-4B0E-9D11-{i:012X}}}");
        let props = format!(
            "{head}<ds:datastoreItem ds:itemID=\"{guid}\" xmlns:ds=\"{PROPS_NS}\"><ds:schemaRefs>\
             <ds:schemaRef ds:uri=\"{NS}\"/></ds:schemaRefs></ds:datastoreItem>"
        );
        let name = format!("/customXml/itemProps{i}.xml");
        package.set_part(&name, PROPS_CT, props)?;
        let rel = Relationship {
            id: "rId1".into(),
            rel_type: format!("{REL_BASE}customXmlProps"),
            target: format!("itemProps{i}.xml"),
            external: false,
        };
        package.add_relationship(Some(&item), rel)?;
        Ok(())
    }
}
