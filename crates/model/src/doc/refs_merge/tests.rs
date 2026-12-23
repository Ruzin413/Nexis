use super::*;

fn list() -> Recipients {
    let columns = [
        "Title",
        "First Name",
        "Last Name",
        "Street",
        "City",
        "Amount",
        "शहर",
    ];
    let rows = [
        [
            "Mr.",
            "Ram",
            "Rai",
            "Main Road 1",
            "Kathmandu",
            "1234.5",
            "काठमाडौँ",
        ],
        [
            "Ms.",
            "Sita",
            "Thapa",
            "Lake Side 4",
            "Pokhara",
            "20",
            "पोखरा",
        ],
        ["", "हरि", "शर्मा", "", "Kathmandu", "3", "काठमाडौँ"],
        ["", "Asha", "O'Neil", "Hill 3", "", "", ""],
    ];
    let own = |r: &[&str]| r.iter().map(|c| c.to_string()).collect::<Vec<_>>();
    Recipients::new(own(&columns), rows.iter().map(|r| own(r)).collect())
}

fn shown(code: &str, row: usize) -> Option<String> {
    let (merge, data) = (MailMerge::default(), list());
    let row = MergeRow {
        merge: &merge,
        data: &data,
        row: Some(row),
        record: row + 1,
        sequence: 1,
    };
    match row.step(code)? {
        MergeStep::Text(t) => Some(t),
        other => Some(format!("{other:?}")),
    }
}

#[test]
fn a_field_shows_the_value_as_word_does() {
    for (code, row, is) in [
        ("MERGEFIELD First_Name", 0, "Ram"),
        ("mergefield \"First Name\" \\* MERGEFORMAT", 1, "Sita"),
        (" MERGEFIELD  शहर ", 1, "पोखरा"),
        ("MERGEFIELD Last_Name \\* Upper", 0, "RAI"),
        ("MERGEFIELD Title \\b \"(\" \\f \") \"", 0, "(Mr.) "),
        ("MERGEFIELD Title \\b \"(\" \\f \") \"", 2, ""),
        ("MERGEFIELD Amount \\# \"#,##0.00\"", 0, "1,234.50"),
        ("MERGEFIELD Nothing", 0, "\u{AB}Nothing\u{BB}"),
        ("MERGEREC", 2, "3"),
        ("NEXT", 0, "Next"),
    ] {
        assert_eq!(shown(code, row).as_deref(), Some(is), "{code}");
    }
    assert_eq!(shown("PAGE", 0), None);
    assert_eq!(shown("IF {", 0), None);
}

#[test]
fn a_rule_chooses_between_two_texts() {
    let city = format!("{FIELD_IN} MERGEFIELD City {FIELD_SHOWS}\u{AB}City\u{BB}{FIELD_OUT}");
    let name = format!("{FIELD_IN} MERGEFIELD First_Name {FIELD_OUT}");
    let both = format!("IF {city} = \"Kathmandu\" \"near {name}\" \"far\"");
    assert_eq!(shown(&both, 0).as_deref(), Some("near Ram"));
    assert_eq!(shown(&both, 1).as_deref(), Some("far"));
    let tight = format!("IF {city}=\"Kath*\" \"a \\\"b\\\"\"");
    assert_eq!(shown(&tight, 2).as_deref(), Some("a \"b\""));
    assert_eq!(shown(&tight, 1).as_deref(), Some(""));
    let more = format!("SKIPIF {FIELD_IN}MERGEFIELD Amount{FIELD_OUT} > 100");
    assert_eq!(shown(&more, 0).as_deref(), Some("Skip"));
    assert_eq!(shown(&more, 1).as_deref(), Some(""));
    // One inside another, as Word allows.
    let inner = format!("{FIELD_IN} IF {name} = \"Ram\" \"1\" \"2\" {FIELD_OUT}");
    let nested = format!("IF {inner} = 1 \"yes\" \"no\"");
    assert_eq!(shown(&nested, 0).as_deref(), Some("yes"));
    assert_eq!(shown(&nested, 1).as_deref(), Some("no"));
}

#[test]
fn a_rule_is_read_as_it_was_written() {
    let tests = [
        MergeTest::Is,
        MergeTest::IsNot,
        MergeTest::Less,
        MergeTest::AtLeast,
        MergeTest::Contains,
        MergeTest::Lacks,
        MergeTest::Empty,
        MergeTest::Filled,
    ];
    for test in tests {
        let rule = MergeRule {
            kind: RuleKind::If,
            column: "City".into(),
            test,
            value: if test.takes_value() {
                "पोख \"x\"".into()
            } else {
                String::new()
            },
            yes: "हो \\ yes".into(),
            no: String::new(),
        };
        assert_eq!(MergeRule::read(&rule.code()).as_ref(), Some(&rule));
    }
    assert_eq!(MergeRule::read("IF 1 = 1 \"a\""), None);
    let code = merge_field_code("First Name");
    assert_eq!(code, "MERGEFIELD First_Name");
    assert_eq!(
        merge_field_code("Price (Rs.)"),
        "MERGEFIELD \"Price_(Rs.)\""
    );
}

#[test]
fn an_address_has_only_the_lines_that_are_known() {
    let block = "ADDRESSBLOCK";
    assert_eq!(
        shown(block, 0).unwrap(),
        "Mr. Ram Rai\nMain Road 1\nKathmandu"
    );
    assert_eq!(shown(block, 2).unwrap(), "हरि शर्मा\nKathmandu");
    let dear = "GREETINGLINE \\f \"<<_BEFORE_ Dear >><<_TITLE0_>><< _LAST0_>><<_AFTER_ ,>>\" \
                \\l 1033 \\e \"Dear Sir or Madam,\"";
    assert_eq!(shown(dear, 0).unwrap(), "Dear Mr. Rai,");
    let first = "GREETINGLINE \\f \"<<_BEFORE_ नमस्ते >><<_NICK0_>><<_AFTER_ !>>\" \\e \"नमस्ते!\"";
    assert_eq!(shown(first, 0).unwrap(), "नमस्ते Ram!");
}

#[test]
fn a_greeting_without_all_of_the_name_is_that_of_word() {
    let columns = ["Title", "First Name", "Last Name", "Suffix"].map(String::from);
    let people = [
        ["", "", "", ""],
        ["Mr", "", "", ""],
        ["", "Asha", "", ""],
        ["Mr", "Asha", "", ""],
        ["", "", "Rai", ""],
        ["Mr", "", "Rai", ""],
        ["", "Asha", "Rai", ""],
        ["Mr", "Asha", "Rai", ""],
        ["Mr", "Asha", "Rai", "Jr."],
    ];
    // What Word 16 wrote for these people with the patterns of its dialog.
    let general = "Dear Sir or Madam,";
    let known = [
        ("Mr. Rai", "Dear Asha Rai,", ["Dear Mr Rai,"; 2]),
        ("Ram", "Dear Asha,", ["Dear Asha,"; 2]),
        (
            "Ram Rai",
            "Dear Asha Rai,",
            ["Dear Asha Rai,", "Dear Asha Rai Jr.,"],
        ),
        (
            "Mr. Ram Rai",
            "Dear Asha Rai,",
            ["Dear Mr Asha Rai,", "Dear Mr Asha Rai Jr.,"],
        ),
        ("No name", general, [general; 2]),
    ];
    let data = Recipients::new(
        columns.to_vec(),
        people.map(|p| p.map(String::from).to_vec()).to_vec(),
    );
    let merge = MailMerge::default();
    for (shape, (example, no_title, all)) in GREETINGS.iter().zip(known) {
        assert_eq!(shape.example, example);
        let code = format!(
            "GREETINGLINE \\f \"<<_BEFORE_ Dear >>{}<<_AFTER_ ,>>\" \\l 1033 \\e \"{general}\"",
            shape.pattern
        );
        let said = |row: usize| {
            let row = MergeRow {
                merge: &merge,
                data: &data,
                row: Some(row),
                record: row + 1,
                sequence: 1,
            };
            match row.step(&code) {
                Some(MergeStep::Text(t)) => t,
                other => panic!("{other:?}"),
            }
        };
        let named = !shape.pattern.is_empty();
        let or = |text: &'static str| if named { text } else { general };
        let expected = [
            general,
            general,
            or("Dear Asha,"),
            or("Dear Asha,"),
            general,
            or("Dear Mr Rai,"),
            no_title,
            all[0],
            all[1],
        ];
        for (i, text) in expected.into_iter().enumerate() {
            assert_eq!(said(i), text, "{example}, {:?}", people[i]);
        }
    }
}

fn filter(column: &str, test: MergeTest, value: &str, or: bool) -> MergeFilter {
    MergeFilter {
        column: column.into(),
        test,
        value: value.into(),
        number: false,
        or,
    }
}

#[test]
fn people_are_filtered_sorted_and_left_out() {
    let data = list();
    let mut m = MailMerge {
        filters: vec![
            filter("City", MergeTest::Is, "kathmandu", false),
            filter("Title", MergeTest::Filled, "", false),
            filter("Last Name", MergeTest::Contains, "neil", true),
        ],
        ..MailMerge::default()
    };
    // (City and Title) or Last Name
    assert_eq!(m.chosen(&data), [0, 3]);
    m.filters.clear();
    m.sort = vec![("Amount".into(), true)];
    assert_eq!(m.chosen(&data), [0, 1, 2, 3]);
    m.sort = vec![("City".into(), false), ("Amount".into(), false)];
    assert_eq!(m.chosen(&data), [3, 2, 0, 1]);
    m.left_out.insert(data.tag(0));
    assert_eq!(m.chosen(&data), [3, 2, 1]);
    assert_eq!(m.listed(&data).len(), 4);
}

#[test]
fn a_query_says_the_same_as_the_filter() {
    let mut m = MailMerge {
        filters: vec![
            filter("City", MergeTest::Is, "O'Hara", false),
            filter("शहर", MergeTest::Contains, "पोख", false),
            filter("Title", MergeTest::Empty, "", true),
        ],
        sort: vec![("Last Name".into(), false), ("Amount".into(), true)],
        ..MailMerge::default()
    };
    let query = m.query("`People$`");
    assert_eq!(
        query,
        "SELECT * FROM `People$` WHERE `City` = 'O''Hara' AND `शहर` LIKE '%पोख%' \
         OR `Title` IS NULL ORDER BY `Last Name` ASC, `Amount` DESC"
    );
    let was = (m.filters.clone(), m.sort.clone());
    m.read_query(&query);
    assert_eq!((m.filters.clone(), m.sort.clone()), was);
    // With brackets, a number, and a path that has a word of the language.
    m.read_query("SELECT * FROM C:\\my order\\a.csv  WHERE ((`Amount` > 5) AND (`City` <> ''))");
    assert_eq!(m.filters.len(), 2);
    assert!(m.filters[0].number && m.filters[1].test == MergeTest::Filled);
    let odd = "SELECT First FROM `a` UNION SELECT 1";
    m.read_query(odd);
    assert_eq!(m.other_query.as_deref(), Some(odd));
    m.read_query("SELECT * FROM `P$` WHERE (`A` = '1' OR `B` = '2') AND `C` = '3'");
    assert!(m.other_query.is_some());
}

#[test]
fn columns_have_names_of_their_own() {
    let own = |r: &[&str]| r.iter().map(|c| c.to_string()).collect::<Vec<_>>();
    let r = Recipients::new(own(&["Name", "", "name", " "]), vec![own(&["a"])]);
    assert_eq!(r.columns(), ["Name", "Column 2", "name 2", "Column 4"]);
    assert_eq!(r.row(0), ["a", "", "", ""]);
}

proptest::proptest! {
    #[test]
    fn no_code_or_query_is_too_strange(code in "[A-Z\"\\\\ {}\u{13}\u{14}\u{15}<>=*_`'()क्]{0,60}") {
        for start in ["IF ", "MERGEFIELD ", "ADDRESSBLOCK \\f ", "SKIPIF ", ""] {
            let code = format!("{start}{code}");
            let _ = shown(&code, 1);
            let _ = unresolved(&code);
            let _ = MergeRule::read(&code);
            let _ = columns_named(&code);
        }
        let mut m = MailMerge::default();
        m.read_query(&format!("SELECT * FROM a WHERE {code}"));
    }
}
