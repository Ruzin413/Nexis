//! Sources of citations in files.

use ed_model::doc::{CiteStyle, Person, Source, SourceDate, SourceKind};

use super::*;

fn source(tag: &str, author: &str, title: &str) -> Source {
    Source {
        tag: tag.into(),
        authors: Person::list(author),
        title: title.into(),
        date: SourceDate::year("2020"),
        ..Source::default()
    }
}

fn set(doc: &mut Doc, sources: Vec<Source>, style: CiteStyle) {
    doc.apply(&DocOp::SetSources { sources, style }).unwrap();
}

#[test]
fn sources_are_read_as_word_wrote_them() {
    // Made and saved by Word.
    let bytes = data_file("sources.docx");
    let (doc, file) = open(&bytes).unwrap();
    assert_eq!(doc.cite_style, CiteStyle::Apa);
    let of = |tag: &str| doc.sources.iter().find(|s| s.tag == tag).unwrap();
    let book = of("Smi20");
    assert_eq!(book.kind, SourceKind::Book);
    assert_eq!(Person::text(&book.authors), "Smith, John A.");
    assert_eq!(
        (&*book.city, &*book.publisher),
        ("Kathmandu", "Himal Press")
    );
    let article = of("Rai18");
    assert_eq!(article.kind, SourceKind::JournalArticle);
    assert_eq!(article.within, "Journal of Water");
    assert_eq!(
        (&*article.volume, &*article.issue, &*article.pages),
        ("4", "2", "11-19")
    );
    assert!(changed_parts(&bytes, &file.save(&doc).unwrap()).is_empty());
    // What Word shows for them, and that both are found in its text.
    let fields = doc.fields();
    let field = |name: &str| fields.iter().find(|f| f.name() == name).unwrap();
    let cited = doc.citation_text(&field("CITATION").code);
    assert_eq!(
        cited.as_deref(),
        Some("(Smith, 2020, p. 12; Rai & Gurung, 2018)")
    );
    assert!(!field("BIBLIOGRAPHY").code.is_empty());

    // One changes; the other keeps the markup Word gave it.
    let mut d = doc.clone();
    let mut all = doc.sources.clone();
    let i = all.iter().position(|s| s.tag == "Smi20").unwrap();
    all[i].title = "Soils & rivers".into();
    all.push(source("शर्मा20", "शर्मा, प्रकाश", "नदीहरू"));
    set(&mut d, all, CiteStyle::Chicago);
    let saved = file.save(&d).unwrap();
    let part = "/customXml/item1.xml";
    let (was, now) = (part_text(&bytes, part), part_text(&saved, part));
    let raw = |t: &str| {
        let from = t.find("<b:Source><b:Tag>Rai18").unwrap();
        t[from..from + t[from..].find("</b:Source>").unwrap()].to_string()
    };
    assert_eq!(raw(&was), raw(&now));
    assert!(
        now.contains("<b:Title>Soils &amp; rivers</b:Title>"),
        "{now}"
    );
    assert!(now.contains("StyleName=\"Chicago\""), "{now}");
    let again = open(&saved).unwrap().0;
    assert_eq!(again.sources.len(), 3);
    assert_eq!(again.sources[2], d.sources[2]);
    assert_eq!(again.cite_style, CiteStyle::Chicago);
}

#[test]
fn a_new_document_gets_a_part_for_its_sources() {
    let mut doc = blank();
    let report = Source {
        kind: SourceKind::Report,
        group: "Water Office".into(),
        publisher: "Water Office".into(),
        editors: Person::list("Rai, Asha"),
        url: "https://example.org/?a=1&b=2".into(),
        accessed: SourceDate {
            year: "2026".into(),
            month: "December".into(),
            day: "22".into(),
        },
        ..source("Wat20", "", "Wells")
    };
    set(&mut doc, vec![report.clone()], CiteStyle::Mla);
    let saved = save_new(&doc).unwrap();
    let text = part_text(&saved, "/customXml/item1.xml");
    assert!(
        text.contains("<b:Corporate>Water Office</b:Corporate>"),
        "{text}"
    );
    assert!(part_text(&saved, "/customXml/itemProps1.xml").contains("bibliography"));
    let (mut again, file) = open(&saved).unwrap();
    assert_eq!(again.sources, vec![report]);
    assert_eq!(again.cite_style, CiteStyle::Mla);
    // Nothing is left behind when all are taken out.
    set(&mut again, Vec::new(), CiteStyle::Mla);
    let saved = file.save(&again).unwrap();
    assert!(open(&saved).unwrap().0.sources.is_empty());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(100))]

    #[test]
    fn damaged_sources_never_panic(
        at in any::<usize>(),
        junk in proptest::collection::vec(any::<u8>(), 1..12),
    ) {
        let mut package = ed_opc::Package::open(&data_file("sources.docx")).unwrap();
        let part = "/customXml/item1.xml";
        let mut bytes = package.part(part).unwrap().to_vec();
        let at = at % bytes.len();
        let end = (at + junk.len()).min(bytes.len());
        bytes.splice(at..end, junk);
        package.set_part(part, "application/xml", bytes).unwrap();
        if let Ok((mut doc, file)) = open(&package.save().unwrap()) {
            let _ = file.save(&doc);
            let mut all = doc.sources.clone();
            all.push(source("New", "Rai, Asha", "Wells"));
            set(&mut doc, all, CiteStyle::Chicago);
            let _ = file.save(&doc);
        }
    }
}
