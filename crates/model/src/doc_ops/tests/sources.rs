//! Citations and the list of sources.

use super::*;

fn run(doc: &mut Doc, ops: Vec<DocOp>) {
    let before = doc.clone();
    let mut after = doc.clone();
    let inverses: Vec<DocOp> = ops.iter().map(|op| after.apply(op).unwrap()).collect();
    *doc = after.clone();
    for i in inverses.iter().rev() {
        after.apply(i).unwrap();
    }
    assert_eq!(after, before);
}

fn people(text: &str) -> Vec<Person> {
    Person::list(text)
}

/// Asha Rai's and John Smith's works, as a library would name them.
fn works() -> Vec<Source> {
    let book = Source {
        tag: "Smi20".into(),
        authors: people("Smith, John A."),
        title: "Soils of the Terai".into(),
        date: SourceDate::year("2020"),
        city: "Kathmandu".into(),
        publisher: "Himal Press".into(),
        ..Source::default()
    };
    let article = Source {
        tag: "Rai18".into(),
        kind: SourceKind::JournalArticle,
        authors: people("Asha Rai and Bina Gurung"),
        title: "Rivers in winter".into(),
        within: "Journal of Water".into(),
        date: SourceDate::year("2018"),
        volume: "4".into(),
        issue: "2".into(),
        pages: "11-19".into(),
        ..Source::default()
    };
    vec![book, article]
}

fn doc(style: CiteStyle) -> (Doc, BlockId) {
    let mut doc = Doc::default();
    let p = Paragraph::new("Water runs .", ParaFormat::default());
    let id = doc.append(Container::Body, Block::Paragraph(p)).unwrap();
    doc.sources = works();
    doc.cite_style = style;
    (doc, id)
}

const CODE: &str = "CITATION Smi20 \\p 12 \\m Rai18 \\l 1033";

#[test]
fn entries_are_as_the_guides_show_them() {
    // What stands in italics is not checked here.
    let expected = [
        (
            CiteStyle::Apa,
            "Smith, J. A. (2020). Soils of the Terai. Himal Press.",
            "Rai, A., & Gurung, B. (2018). Rivers in winter. Journal of Water, 4(2), 11–19.",
            "(Smith, 2020, p. 12; Rai & Gurung, 2018)",
        ),
        (
            CiteStyle::Mla,
            "Smith, John A. Soils of the Terai. Himal Press, 2020.",
            "Rai, Asha, and Bina Gurung. “Rivers in winter.” Journal of Water, vol. 4, no. 2, 2018, pp. 11–19.",
            "(Smith 12; Rai and Gurung)",
        ),
        (
            CiteStyle::Chicago,
            "Smith, John A. 2020. Soils of the Terai. Kathmandu: Himal Press.",
            "Rai, Asha, and Bina Gurung. 2018. “Rivers in winter.” Journal of Water 4 (2): 11–19.",
            "(Smith 2020, 12; Rai and Gurung 2018)",
        ),
    ];
    for (style, book, article, cited) in expected {
        let (doc, _) = doc(style);
        assert_eq!(doc.source_text(&doc.sources[0]), book);
        assert_eq!(doc.source_text(&doc.sources[1]), article);
        assert_eq!(doc.citation_text(CODE).as_deref(), Some(cited));
    }
    let (doc, _) = doc(CiteStyle::Apa);
    assert_eq!(doc.citation_text("CITATION Nobody"), None);
}

#[test]
fn web_pages_and_nepali_names() {
    let (mut doc, _) = doc(CiteStyle::Apa);
    let page = Source {
        tag: "Src".into(),
        kind: SourceKind::WebPage,
        authors: people("शर्मा, प्रकाश"),
        title: "नदीहरू".into(),
        within: "पानी".into(),
        date: SourceDate {
            year: "2024".into(),
            month: "5".into(),
            day: "4".into(),
        },
        url: "https://example.org/nadi".into(),
        ..Source::default()
    };
    let text = doc.source_text(&page);
    assert_eq!(
        text,
        "शर्मा, प्र. (2024, May 4). नदीहरू. पानी. https://example.org/nadi"
    );
    assert_eq!(doc.new_source_tag(&page), "Src24");
    doc.sources.push(page);
    assert_eq!(doc.citation_text("CITATION Src").unwrap(), "(शर्मा, 2024)");
    let again = Source {
        authors: people("Smith, Jo"),
        date: SourceDate::year("1920"),
        ..Source::default()
    };
    assert_eq!(doc.new_source_tag(&again), "Smi201");
}

#[test]
fn citations_and_the_list_follow_the_sources() {
    let (mut doc, id) = doc(CiteStyle::Apa);
    let text = doc.citation_text(CODE).unwrap();
    let ops = doc.insert_field(Pos::new(id, 11), CODE, &text).unwrap();
    run(&mut doc, ops);
    let (_, ops) = doc
        .insert_bibliography(Some(id), Some("References"))
        .unwrap();
    run(&mut doc, ops);
    let shown = |doc: &Doc| -> Vec<String> {
        let all = doc.body().iter().filter_map(|b| doc.paragraph(*b));
        all.map(|p| p.text.shown(0..p.text.len()))
            .filter(|t| !t.is_empty())
            .collect()
    };
    let lines = shown(&doc);
    assert_eq!(
        lines[0],
        "Water runs (Smith, 2020, p. 12; Rai & Gurung, 2018)."
    );
    assert_eq!(lines[1], "References");
    // From A to Z.
    assert!(lines[2].starts_with("Rai, A.") && lines[3].starts_with("Smith, J."));
    assert_eq!(lines.len(), 4);
    let italic = |doc: &Doc, b: BlockId, word: &str| {
        let t = &doc.paragraph(b).unwrap().text;
        let at = t.text.find(word).unwrap();
        t.format_at(at).unwrap().italic == Some(true)
    };
    let last = doc.body()[3];
    assert!(italic(&doc, last, "Soils") && !italic(&doc, last, "Himal"));
    assert!(doc.cites("smi20") && !doc.cites("Src"));
    assert!(doc.update_sources().is_empty());

    // Another style and one more work of the same year.
    let mut sources = doc.sources.clone();
    sources.push(Source {
        tag: "Smi20b".into(),
        authors: people("Smith, John A."),
        title: "A farm".into(),
        date: SourceDate::year("2020"),
        publisher: "Himal Press".into(),
        ..Source::default()
    });
    let op = DocOp::SetSources {
        sources,
        style: CiteStyle::Chicago,
    };
    run(&mut doc, vec![op]);
    let ops = doc.update_sources();
    run(&mut doc, ops);
    let lines = shown(&doc);
    assert_eq!(
        lines[0],
        "Water runs (Smith 2020b, 12; Rai and Gurung 2018)."
    );
    assert_eq!(lines.len(), 5);
    assert_eq!(lines[3], "Smith, John A. 2020a. A farm. Himal Press.");
    assert!(doc.update_sources().is_empty());
}
