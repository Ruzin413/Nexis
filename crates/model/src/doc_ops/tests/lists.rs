//! Lists. The expected labels are the ones Word shows (`ListString`).

use super::*;

fn run(doc: &mut Doc, ops: &[DocOp]) {
    let before = doc.clone();
    let mut after = doc.clone();
    let inverses: Vec<DocOp> = ops.iter().map(|op| after.apply(op).unwrap()).collect();
    *doc = after.clone();
    for i in inverses.iter().rev() {
        after.apply(i).unwrap();
    }
    assert_eq!(after, before);
}

/// Paragraphs in one new list, at these levels.
fn list(preset: ListPreset, levels: &[u8]) -> (Doc, Vec<BlockId>) {
    let mut doc = Doc::default();
    let (num, ops) = doc.add_list(preset.levels());
    run(&mut doc, &ops);
    let ids = levels
        .iter()
        .map(|l| {
            let format = ParaFormat {
                list: Some(num),
                list_level: Some(*l),
                ..ParaFormat::default()
            };
            let p = Block::Paragraph(Paragraph::new("x", format));
            doc.append(Container::Body, p).unwrap()
        })
        .collect();
    (doc, ids)
}

fn labels(doc: &Doc) -> Vec<String> {
    let all = doc.list_labels();
    let ids = doc.body().iter();
    ids.map(|b| all.get(b).cloned().unwrap_or_default())
        .collect()
}

#[test]
fn numbers_are_written_as_word_writes_them() {
    let word = |name: &str, all: &[(u32, &str)]| {
        for (n, label) in all {
            let f = NumFormat::Other(name.into());
            assert_eq!(format_number(*n, &f), *label, "{name} {n}");
        }
    };
    word(
        "hindiVowels",
        &[
            (1, "क"),
            (3, "ग"),
            (21, "ऩ"),
            (28, "र"),
            (37, "ह"),
            (38, "कक"),
            (100, "ममम"),
            (110, "ससस"),
            (1000, "ढढढ"),
            (1234, "द"),
        ],
    );
    word(
        "hindiConsonants",
        &[
            (1, "अ"),
            (14, "ऒ"),
            (16, "औ"),
            (17, "अं"),
            (18, "अः"),
            (19, "अअ"),
            (35, "अंअं"),
            (100, "ऎऎऎऎऎऎ"),
            (1000, "औऔऔऔऔ"),
        ],
    );
    word(
        "hindiCounting",
        &[
            (1, "एक"),
            (38, "अड़तीस"),
            (99, "निन्यानवे"),
            (100, "एक सौ"),
            (110, "एक सौ दस"),
            (999, "नौ सौ निन्यानवे"),
            (1234, "एक हजार दो सौ चौंतीस"),
        ],
    );
    word(
        "cardinalText",
        &[
            (1, "One"),
            (15, "Fifteen"),
            (20, "Twenty"),
            (99, "Ninety-nine"),
            (110, "One hundred ten"),
            (1234, "One thousand two hundred thirty-four"),
            (100_000, "One hundred thousand"),
        ],
    );
    word(
        "ordinalText",
        &[
            (1, "First"),
            (12, "Twelfth"),
            (20, "Twentieth"),
            (33, "Thirty-third"),
            (40, "Fortieth"),
            (101, "One hundred first"),
            (1000, "One thousandth"),
        ],
    );
    word("numberInDash", &[(7, "- 7 -")]);
    word("hex", &[(1234, "4D2")]);
    word("decimalEnclosedCircle", &[(1, "①"), (20, "⑳"), (21, "21")]);
    word("chicago", &[(3, "‡"), (12, "§§§"), (13, "****")]);
    for (n, label) in [
        (27, "AA"),
        (100, "VVVV"),
        (1000, "LLLLLLLLL"),
        (100_000, "DDDDDDD"),
    ] {
        assert_eq!(format_number(n, &NumFormat::UpperLetter), label);
    }
    assert_eq!(format_number(1234, &NumFormat::Devanagari), "१२३४");
}

#[test]
fn presets_have_the_labels_they_promise() {
    let of = |preset| labels(&list(preset, &[0, 1, 1, 2, 0, 1]).0);
    assert_eq!(of(ListPreset::Bullets), ["•", "◦", "◦", "▪", "•", "◦"]);
    assert_eq!(
        of(ListPreset::Numbers),
        ["1.", "a)", "b)", "i.", "2.", "a)"]
    );
    assert_eq!(
        of(ListPreset::Devanagari),
        ["१.", "क)", "ख)", "i.", "२.", "क)"]
    );
    assert_eq!(
        of(ListPreset::Multilevel),
        ["1.", "1.1.", "1.2.", "1.2.1.", "2.", "2.1."]
    );
    assert_eq!(
        of(ListPreset::DevanagariMultilevel),
        ["१.", "१.१.", "१.२.", "१.२.१.", "२.", "२.१."]
    );
    assert_eq!(
        of(ListPreset::Outline),
        ["I.", "A.", "B.", "1.", "II.", "A."]
    );
}

#[test]
fn a_list_restarts_and_goes_on() {
    let (mut doc, ids) = list(ListPreset::Numbers, &[0, 0, 1, 0, 1, 0]);
    let whole = doc.clone();
    assert_eq!(labels(&doc), ["1.", "2.", "a)", "3.", "a)", "4."]);
    let ops = doc.restart_list(ids[3], 1).unwrap();
    run(&mut doc, &ops);
    assert_eq!(labels(&doc), ["1.", "2.", "a)", "1.", "a)", "2."]);
    // Another value at the same place needs no other instance.
    let ops = doc.restart_list(ids[3], 7).unwrap();
    assert_eq!(ops.len(), 1);
    run(&mut doc, &ops);
    assert_eq!(labels(&doc), ["1.", "2.", "a)", "7.", "a)", "8."]);
    assert!(doc.continue_list(ids[5]).unwrap().is_empty());
    let ops = doc.continue_list(ids[3]).unwrap();
    run(&mut doc, &ops);
    assert_eq!(labels(&doc), labels(&whole));
    assert!(doc.continue_list(ids[0]).unwrap().is_empty());

    // Within a level: the number above goes on.
    let ops = doc.restart_list(ids[4], 5).unwrap();
    run(&mut doc, &ops);
    assert_eq!(labels(&doc), ["1.", "2.", "a)", "3.", "e)", "4."]);

    let plain = doc.append(Container::Body, para("no list")).unwrap();
    assert_eq!(doc.restart_list(plain, 1), Err(DocError::NoList(plain)));
    // Bullets do not go on from numbers.
    let (num, ops) = doc.add_list(ListPreset::Bullets.levels());
    run(&mut doc, &ops);
    let format = ParaFormat {
        list: Some(num),
        ..ParaFormat::default()
    };
    let bullet = Block::Paragraph(Paragraph::new("x", format));
    let bullet = doc.append(Container::Body, bullet).unwrap();
    assert!(doc.continue_list(bullet).unwrap().is_empty());
}

#[test]
fn a_level_gets_a_format_of_its_own() {
    let (mut doc, ids) = list(ListPreset::Numbers, &[0, 0]);
    let (num, _) = doc.list_of(ids[0]).unwrap();
    let new = Level {
        start: 3,
        text: "(%1)".into(),
        format: NumFormat::Other("hindiVowels".into()),
        ..doc.list_level(num, 0).unwrap().clone()
    };
    let ops = doc.set_list_level(num, 0, new.clone()).unwrap();
    run(&mut doc, &ops);
    assert_eq!(labels(&doc), ["(ग)", "(घ)"]);
    // The instance's own level comes first.
    let mut own = doc.numbering.nums[&num].clone();
    let latin = Level {
        text: "%1:".into(),
        ..Level::new(NumFormat::UpperRoman, "")
    };
    own.levels.insert(0, latin);
    run(
        &mut doc,
        &[DocOp::SetNum {
            id: num,
            def: Some(own),
        }],
    );
    assert_eq!(labels(&doc), ["I:", "II:"]);
    let ops = doc.set_list_level(num, 0, new).unwrap();
    run(&mut doc, &ops);
    assert_eq!(labels(&doc), ["(ग)", "(घ)"]);
    assert!(
        doc.set_list_level(99, 0, Level::new(NumFormat::None, ""))
            .is_err()
    );
}

#[test]
fn a_definition_can_point_to_a_list_style() {
    let (mut doc, ids) = list(ListPreset::Outline, &[0, 1]);
    let (num, _) = doc.list_of(ids[0]).unwrap();
    let mut style = Style::new("Mine", "Mine", StyleKind::Numbering);
    style.para.list = Some(num);
    doc.styles.insert("Mine".into(), style);
    let link = AbstractNum {
        style_link: Some("Mine".into()),
        ..AbstractNum::default()
    };
    doc.numbering.abstracts.insert(50, link);
    let instance = Num {
        abstract_id: 50,
        ..Num::default()
    };
    doc.numbering.nums.insert(60, instance);
    let props = vec![ParaProp::List(Some(60))];
    let block = ids[1];
    run(&mut doc, &[DocOp::FormatParagraph { block, props }]);
    assert_eq!(labels(&doc), ["I.", "A."]);
}

#[test]
fn headings_are_numbered_through_their_styles() {
    let mut doc = Doc::default();
    let own = doc.builtin_style("heading 1").unwrap();
    doc.styles.insert(own.id.clone(), own);
    let ops = doc.number_headings(ListPreset::Headings.levels());
    run(&mut doc, &ops);
    for (level, text) in [(1, "One"), (2, "Two"), (2, "दुई"), (3, "Three"), (1, "Four")] {
        let style = doc.style_named(&format!("heading {level}")).unwrap();
        let format = ParaFormat {
            style: Some(style.id.clone()),
            ..ParaFormat::default()
        };
        let p = Block::Paragraph(Paragraph::new(text, format));
        doc.append(Container::Body, p).unwrap();
    }
    assert_eq!(labels(&doc), ["1", "1.1", "1.2", "1.2.1", "2"]);
    // One heading in a list starts again; its style stays as it is.
    let third = doc.body()[2];
    let ops = doc.restart_list(third, 9).unwrap();
    run(&mut doc, &ops);
    assert_eq!(labels(&doc), ["1", "1.1", "1.9", "1.9.1", "2"]);
}
