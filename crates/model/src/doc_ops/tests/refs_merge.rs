//! Mail merge: the fields of a document for one person and for everybody.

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

fn people(n: usize) -> Recipients {
    let row = |i: usize| {
        let city = ["Kathmandu", "Pokhara", ""][i % 3];
        vec![format!("Name{i}"), "थापा".to_string(), city.to_string()]
    };
    let columns = ["First Name", "Last Name", "City"].map(String::from);
    Recipients::new(columns.into(), (0..n).map(row).collect())
}

/// Fields stand between braces: `Dear {MERGEFIELD First_Name},`.
fn rich(text: &str) -> RichText {
    let mut out = RichText::default();
    let f = CharFormat::default();
    for (i, piece) in text.split(['{', '}']).enumerate() {
        if i % 2 == 0 {
            out.push_str(piece, f.clone());
            continue;
        }
        let code = piece.replace('(', "\u{13}").replace(')', "\u{15}");
        out.push_object(Inline::field_start(&code), f.clone());
        let bold = CharFormat {
            bold: Some(true),
            ..f.clone()
        };
        out.push_str(&unresolved(&code).unwrap_or_default(), bold);
        out.push_object(Inline::field_end(), f.clone());
    }
    out
}

fn letter(lines: &[&str]) -> Doc {
    let mut doc = Doc::default();
    for l in lines {
        let p = Paragraph {
            text: rich(l),
            format: ParaFormat::default(),
        };
        doc.append(Container::Body, Block::Paragraph(p)).unwrap();
    }
    doc
}

fn shown(doc: &Doc, c: Container) -> Vec<String> {
    let all = doc.blocks_within(c).into_iter();
    let text = |b| Some(doc.paragraph(b)?.text.text.replace(OBJECT, ""));
    all.filter_map(text).collect()
}

fn all(n: usize) -> Vec<(usize, usize)> {
    (0..n).map(|i| (i, i + 1)).collect()
}

#[test]
fn the_letter_shows_one_person_after_the_other() {
    let data = people(3);
    let mut doc = letter(&["Dear {MERGEFIELD First_Name},", "{MERGEFIELD City}"]);
    let first = doc.clone();
    let mut m = MailMerge {
        preview: true,
        ..MailMerge::default()
    };
    let chosen = m.chosen(&data);
    for (at, lines) in [
        (0, ["Dear Name0,", "Kathmandu"]),
        (2, ["Dear Name2,", ""]),
        (1, ["Dear Name1,", "Pokhara"]),
    ] {
        m.at = at;
        let ops = doc.show_merge(&m, &data, &chosen);
        run(&mut doc, ops);
        assert_eq!(shown(&doc, Container::Body), lines);
        assert!(doc.show_merge(&m, &data, &chosen).is_empty());
    }
    m.preview = false;
    let ops = doc.show_merge(&m, &data, &chosen);
    run(&mut doc, ops);
    assert_eq!(shown(&doc, Container::Body), shown(&first, Container::Body));
}

#[test]
fn everybody_gets_a_letter_on_a_page_of_its_own() {
    let data = people(3);
    let mut doc = letter(&[
        "Dear {MERGEFIELD First_Name},",
        "{MERGEFIELD City}",
        "{IF (MERGEFIELD City) = \"Pokhara\" \"See you at the lake.\" \"\"}",
        "Bye",
    ]);
    let place = HeaderPlace::new(Section::Last, HeaderKind::Header, HeaderPages::Default);
    let head = fragment(&mut doc, &["Our school"]);
    for op in doc.set_header(place, head) {
        doc.apply(&op).unwrap();
    }
    let out = doc.merged(&MailMerge::default(), &data, &all(3));
    assert_eq!((out.written, out.skipped), (3, 0));
    // The line of a merge field that has nothing is left out, that of an IF
    // stays: Word 16 makes these letters of the same document and people.
    assert_eq!(
        shown(&out.doc, Container::Body),
        [
            "Dear Name0,",
            "Kathmandu",
            "",
            "Bye",
            "Dear Name1,",
            "Pokhara",
            "See you at the lake.",
            "Bye",
            "Dear Name2,",
            "",
            "Bye"
        ]
    );
    let d = &out.doc;
    assert!(d.merge_fields().is_empty());
    // The look is that of the field.
    let first = d.paragraph(d.body()[0]).unwrap();
    assert_eq!(first.text.format_at(6).unwrap().bold, Some(true));
    assert_eq!(first.text.format_at(1).unwrap().bold, None);
    let sections = d.sections();
    assert_eq!(sections.len(), 3);
    for s in sections {
        assert_eq!(d.section_page(s).unwrap().first_number, Some(1));
        let head = d.header_for(s, HeaderKind::Header, HeaderPages::Default);
        let head = Container::Header(head.unwrap());
        assert_eq!(shown(d, head), ["Our school"]);
    }
}

#[test]
fn headers_with_fields_are_for_each_person() {
    let data = people(2);
    let mut doc = letter(&["Text"]);
    let place = HeaderPlace::new(Section::Last, HeaderKind::Footer, HeaderPages::Default);
    let mut head = fragment(&mut doc, &["x"]);
    if let Block::Paragraph(p) = &mut head.blocks[0].1 {
        p.text = rich("For {MERGEFIELD First_Name}");
    }
    for op in doc.set_header(place, head) {
        doc.apply(&op).unwrap();
    }
    let d = doc.merged(&MailMerge::default(), &data, &all(2)).doc;
    let foot = |s| {
        let place = d.header_for(s, HeaderKind::Footer, HeaderPages::Default);
        shown(&d, Container::Header(place.unwrap()))
    };
    let feet: Vec<_> = d.sections().into_iter().map(foot).collect();
    assert_eq!(feet, [["For Name0"], ["For Name1"]]);
}

#[test]
fn a_rule_leaves_people_out_and_a_list_has_all_in_one_text() {
    let data = people(6);
    let skip = "{SKIPIF (MERGEFIELD City) = \"\"}{MERGEREC}: {MERGEFIELD First_Name}";
    let doc = letter(&[skip]);
    let letters = doc.merged(&MailMerge::default(), &data, &all(6));
    assert_eq!((letters.written, letters.skipped), (4, 2));
    assert_eq!(letters.people, 4);
    let lines = ["1: Name0", "2: Name1", "4: Name3", "5: Name4"];
    assert_eq!(shown(&letters.doc, Container::Body), lines);
    let list = MailMerge {
        kind: MergeKind::Directory,
        ..MailMerge::default()
    };
    let list = doc.merged(&list, &data, &all(6));
    assert_eq!(list.doc.sections().len(), 1);
    assert_eq!(shown(&list.doc, Container::Body), lines);
    // With the empty line below that Word needs for a list.
    let list = MailMerge {
        kind: MergeKind::Directory,
        ..MailMerge::default()
    };
    let list = letter(&[skip, ""]).merged(&list, &data, &all(6));
    assert_eq!(shown(&list.doc, Container::Body), lines);
    // Nobody at all: still a document.
    let none = doc.merged(&MailMerge::default(), &data, &[]);
    assert_eq!((none.written, none.doc.body().len()), (0, 1));
}

#[test]
fn empty_lines_and_abandoned_letters_are_those_of_word() {
    // Word 16 was seen to do so with a letter of the same kind.
    let data = people(6);
    let doc = letter(&[
        "{MERGEFIELD First_Name}",
        "{MERGEFIELD City}",
        "{NEXTIF (MERGEFIELD First_Name) = \"nobody\"}",
    ]);
    let out = doc.merged(&MailMerge::default(), &data, &[(2, 1)]).doc;
    // Name2 has no city: its line goes, that of the rule stays.
    assert_eq!(shown(&out, Container::Body), ["Name2", ""]);

    let skip = "{MERGEFIELD First_Name}{NEXT}{SKIPIF (MERGEFIELD City) = \"\"}\
                {MERGEFIELD First_Name}";
    let out = letter(&[skip]).merged(&MailMerge::default(), &data, &all(6));
    // The letter for 1 and 2 is written; the one that begins with 3 too, for
    // 4 has a city; that of 5 and 6 reaches 6, who has none.
    assert_eq!((out.written, out.skipped), (2, 1));
    let text = shown(&out.doc, Container::Body);
    assert_eq!(text, ["Name0Name1", "Name2Name3"]);
}

#[test]
fn labels_go_on_with_the_next_person_and_the_last_ones_stay_empty() {
    let data = people(30);
    for size in &LABELS {
        assert!(size.is_valid(), "{}", size.name);
    }
    let size = LABELS.iter().find(|l| l.name.starts_with("L7160")).unwrap();
    let mut doc = letter(&["old text"]);
    let ops = doc.label_page(size, rich("{ADDRESSBLOCK}"), "w:");
    run(&mut doc, ops);
    let ops = doc.copy_first_label(true);
    run(&mut doc, ops);
    assert_eq!(doc.merge_fields().len(), 21 + 20);
    // Once more changes nothing in what it does.
    let ops = doc.copy_first_label(true);
    run(&mut doc, ops);
    assert_eq!(doc.merge_fields().len(), 21 + 20);
    let labels = MailMerge {
        kind: MergeKind::Labels,
        ..MailMerge::default()
    };
    let out = doc.merged(&labels, &data, &all(30));
    assert_eq!((out.written, out.doc.sections().len()), (2, 2));
    assert_eq!(out.people, 30);
    let text = shown(&out.doc, Container::Body);
    let text: Vec<_> = text.into_iter().filter(|t| !t.is_empty()).collect();
    assert_eq!(text.len(), 30);
    assert_eq!(text[0], "Name0 थापा\nKathmandu");
    assert_eq!(text[29], "Name29 थापा");
}

#[test]
fn an_envelope_stands_before_the_letter_or_in_place_of_it() {
    let mut doc = letter(&["Dear all"]);
    let size = (ENVELOPES[0].width, ENVELOPES[0].height);
    let mut before = doc.clone();
    let to = rich("{ADDRESSBLOCK}");
    let ops = before.envelope(size, "Asha\nPokhara", to.clone(), false, "w:");
    run(&mut before, ops);
    assert_eq!(before.sections().len(), 2);
    let page = before.section_page(before.sections()[0]).unwrap();
    assert_eq!((page.width, page.landscape), (12472, true));
    assert_eq!(
        shown(&before, Container::Body),
        ["Asha\nPokhara", "\u{AB}AddressBlock\u{BB}", "", "Dear all"]
    );
    let ops = doc.envelope(size, "Asha", to, true, "w:");
    run(&mut doc, ops);
    assert_eq!(doc.sections().len(), 1);
    assert_eq!(doc.page.width, 12472);
}

#[test]
fn problems_are_found_in_reading_order() {
    let data = people(6);
    let m = MailMerge::default();
    let chosen = m.chosen(&data);
    let none = letter(&["Hello"]);
    assert_eq!(
        none.merge_problems(&m, &data, &chosen),
        [MergeProblem::NoFields]
    );
    let doc = letter(&["{MERGEFIELD Street} {MERGEFIELD City}", "{ADDRESSBLOCK}"]);
    let found = doc.merge_problems(&m, &data, &chosen);
    assert!(matches!(&found[0], MergeProblem::NoColumn { name, .. } if name == "Street"));
    assert!(matches!(
        &found[1],
        MergeProblem::Empty { column, people: 2, first: 2, .. } if column == "City"
    ));
    assert_eq!(found.len(), 2);
}

#[test]
fn a_thousand_letters_are_made_at_once() {
    let data = people(1000);
    let mut lines = vec!["Dear {MERGEFIELD First_Name},"];
    lines.extend(["Some words that everybody gets."; 20]);
    let doc = letter(&lines);
    let start = std::time::Instant::now();
    let out = doc.merged(&MailMerge::default(), &data, &all(1000));
    let took = start.elapsed();
    assert_eq!(out.written, 1000);
    assert_eq!(out.doc.body().len(), 21_000);
    println!("1000 letters: {took:?}");
    assert!(took.as_secs() < 20);
}
