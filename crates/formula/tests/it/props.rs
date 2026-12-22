use crate::common::*;
use ed_formula::{
    CellAddr, ErrorKind, Expr, TableColumns, TableRef, TableRows, column_name, parse,
    to_file_formula,
};
use proptest::prelude::*;

fn check_parsed(text: &str) {
    if let Ok(expr) = parse(text) {
        let printed = expr.to_string();
        let again = parse(&printed).unwrap_or_else(|e| panic!("{text} printed as {printed}: {e}"));
        assert_eq!(again, expr, "{text} printed as {printed}");
        let mut b = Book::with_sheets(&["Sheet1", "My Sheet"]);
        b.set("A1", 1.0).set("B2", "x").set("C3", true);
        let _ = b.eval(text);
    }
}

proptest! {
    #[test]
    fn random_bytes_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..200)) {
        check_parsed(&String::from_utf8_lossy(&bytes));
    }

    #[test]
    fn formula_like_text_never_panics(
        text in "[=A-Za-z0-9$:!'\"#(),.+\\-*/^&<>% _?~\u{928}\u{94d}]{0,60}"
    ) {
        check_parsed(&text);
    }

    #[test]
    fn table_like_text_never_panics(text in "T?[\\[\\]#'@:, AaDlt\u{928}]{0,30}") {
        check_parsed(&text);
        check_parsed(&format!("T[{text}]"));
    }

    #[test]
    fn any_column_name_survives(name in "\\PC{1,12}", row in any::<bool>(), last in any::<bool>()) {
        prop_assume!(name.trim() == name);
        let columns = TableColumns { first: name.clone(), last: last.then(|| name.clone()) };
        let expr = Expr::Table(Box::new(TableRef {
            table: Some("T".to_owned()),
            rows: if row { TableRows::ThisRow } else { TableRows::Data },
            columns: Some(columns),
        }));
        prop_assert_eq!(&parse(&expr.to_string()).unwrap(), &expr);
        let file = to_file_formula(&expr, CellAddr::new(0, 0, 0), &Store::default()).text;
        prop_assert_eq!(&parse(&file).unwrap(), &expr);
    }
}

fn cell_text() -> impl Strategy<Value = String> {
    (0u32..30, 0u32..1_048_576, any::<bool>(), any::<bool>()).prop_map(|(c, r, ca, ra)| {
        format!(
            "{}{}{}{}",
            if ca { "$" } else { "" },
            column_name(c),
            if ra { "$" } else { "" },
            r + 1
        )
    })
}

fn sheet_prefix() -> impl Strategy<Value = String> {
    prop_oneof![
        Just(String::new()),
        Just("Sheet1!".to_string()),
        Just("'My Sheet'!".to_string()),
        Just("'It''s'!".to_string()),
        Just("'नेपाल'!".to_string()),
        Just("'A1'!".to_string()),
    ]
}

fn reference() -> impl Strategy<Value = String> {
    let target = prop_oneof![
        cell_text(),
        (cell_text(), cell_text()).prop_map(|(a, b)| format!("{a}:{b}")),
        (0u32..16_384, 0u32..16_384).prop_map(|(a, b)| format!(
            "{}:${}",
            column_name(a),
            column_name(b)
        )),
        (1u32..=1_048_576, 1u32..=1_048_576).prop_map(|(a, b)| format!("${a}:{b}")),
    ];
    (sheet_prefix(), target).prop_map(|(s, t)| format!("{s}{t}"))
}

fn leaf() -> impl Strategy<Value = String> {
    prop_oneof![
        (0u32..100_000).prop_map(|n| n.to_string()),
        (0.0f64..1e6).prop_map(|x| format!("{x}")),
        (1e-300f64..1e300).prop_map(|x| format!("{x:e}")),
        "[a-z \"नम]{0,6}".prop_map(|s| format!("\"{}\"", s.replace('"', "\"\""))),
        prop_oneof![
            Just("TRUE"),
            Just("false"),
            Just("#N/A"),
            Just("#DIV/0!"),
            Just("#ref!")
        ]
        .prop_map(String::from),
        reference(),
        "[a-z_][a-z0-9_.]{0,5}".prop_filter("not a cell", |s| parse(s)
            .is_ok_and(|e| matches!(e, ed_formula::Expr::Name(_)))),
    ]
}

const OPS: [&str; 12] = [
    "+", "-", "*", "/", "^", "&", "=", "<>", "<", "<=", ">", ">=",
];
const FUNCS: [&str; 8] = [
    "SUM",
    "IF",
    "_xlfn.XLOOKUP",
    "INDEX",
    "LEFT",
    "NOW",
    "MAX",
    "Foo.Bar",
];

fn expression() -> impl Strategy<Value = String> {
    leaf().prop_recursive(5, 48, 4, |inner| {
        prop_oneof![
            inner.clone().prop_map(|e| format!("({e})")),
            inner.clone().prop_map(|e| format!("-{e}")),
            inner.clone().prop_map(|e| format!("+{e}")),
            inner.clone().prop_map(|e| format!("{e}%")),
            (inner.clone(), 0..OPS.len(), inner.clone())
                .prop_map(|(a, op, b)| format!("{a}{}{b}", OPS[op])),
            (
                0..FUNCS.len(),
                prop::collection::vec(prop_oneof![Just(String::new()), inner.clone()], 0..4)
            )
                .prop_map(|(f, args)| format!("{}({})", FUNCS[f], args.join(","))),
            (cell_text(), inner).prop_map(|(c, e)| format!("{c}:INDEX({e},1)")),
        ]
    })
}

proptest! {
    #[test]
    fn parse_print_parse_is_identity(text in expression()) {
        let expr = parse(&text).unwrap_or_else(|e| panic!("{text}: {e}"));
        let printed = expr.to_string();
        prop_assert_eq!(parse(&printed).unwrap(), expr);
        let _ = Book::new().eval(&text);
    }
}

#[derive(Clone, Debug)]
enum Content {
    Number(i32),
    Formula(String),
}

const COLS: u32 = 4;
const ROWS: u32 = 6;

fn grid_ref() -> impl Strategy<Value = String> {
    (0..COLS, 0..ROWS).prop_map(|(c, r)| format!("{}{}", column_name(c), r + 1))
}

fn content() -> impl Strategy<Value = Content> {
    let templates = [
        "{0}+{1}",
        "SUM({0}:{1})",
        "IF({0}>0,{1},{2}*2)",
        "{0}*2-1",
        "COUNTIF({0}:{1},\">0\")",
        "SUM(A:A)+{0}",
        "MAX({0},{1})",
        "IFERROR(1/{0},0)",
        "INDEX({0}:{1},1,1)+1",
        "TODAY()-46000+{0}",
    ];
    prop_oneof![
        (-5i32..5).prop_map(Content::Number),
        (0..templates.len(), grid_ref(), grid_ref(), grid_ref()).prop_map(move |(t, a, b, c)| {
            Content::Formula(
                templates[t]
                    .replace("{0}", &a)
                    .replace("{1}", &b)
                    .replace("{2}", &c),
            )
        }),
    ]
}

fn apply(b: &mut Book, at: &str, c: &Content) {
    match c {
        Content::Number(x) => {
            b.set(at, f64::from(*x));
        }
        Content::Formula(f) => {
            b.formula(at, f);
        }
    }
}

fn snapshot(b: &Book) -> Vec<ed_formula::Value> {
    let mut out = Vec::new();
    for r in 0..ROWS {
        for c in 0..COLS {
            out.push(ed_formula::CellSource::value(
                &b.store,
                CellAddr::new(0, r, c),
            ));
        }
    }
    out
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn incremental_equals_full(
        initial in prop::collection::vec(content(), (COLS * ROWS) as usize),
        edits in prop::collection::vec((grid_ref(), content()), 1..6),
    ) {
        let names: Vec<String> = (0..ROWS)
            .flat_map(|r| (0..COLS).map(move |c| format!("{}{}", column_name(c), r + 1)))
            .collect();

        let mut incremental = Book::new();
        for (at, c) in names.iter().zip(&initial) {
            apply(&mut incremental, at, c);
        }
        incremental.recalc_all();
        for (at, c) in &edits {
            apply(&mut incremental, at, c);
        }
        let changed: Vec<&str> = edits.iter().map(|(at, _)| at.as_str()).collect();
        incremental.recalc(&changed);

        let mut full = Book::new();
        let mut final_state: Vec<Content> = initial.clone();
        for (at, c) in &edits {
            let i = names.iter().position(|n| n == at).unwrap();
            final_state[i] = c.clone();
        }
        for (at, c) in names.iter().zip(&final_state) {
            apply(&mut full, at, c);
        }
        full.recalc_all();

        prop_assert_eq!(snapshot(&incremental), snapshot(&full));
    }
}

const NAMES: &str = include_str!("functions.txt");

fn argument() -> impl Strategy<Value = String> {
    prop_oneof![
        (-40i32..400).prop_map(|n| n.to_string()),
        prop::sample::select(vec![
            "",
            "0",
            "0.1",
            "-0.5",
            "1E+300",
            "-1E+300",
            "1E-300",
            "2958465",
            "2958466",
            "32767",
            "TRUE",
            "A1:A9",
            "B1:C9",
            "A:B",
            "2:3",
            "C3",
            "Z9",
            "1/0",
            "\"\"",
            "\"yd\"",
            "\"md\"",
            "\"नमस्ते😀\"",
            "\"*\"",
            "\">1\"",
            "\"2/29/2024\"",
            "(A1:A9=1)*B1:B9",
            "LEN(A1:B9)",
            "REPT(\"ab\",16383)",
        ])
        .prop_map(str::to_string),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(12000))]

    #[test]
    fn functions_never_panic(
        name in prop::sample::select(NAMES.split_whitespace().collect::<Vec<_>>()),
        args in prop::collection::vec(argument(), 1..7),
        date1904 in any::<bool>(),
        inside in any::<bool>(),
    ) {
        let mut b = Book::new();
        b.store.date1904 = date1904;
        b.column("A1", &[n(1.0), n(-7.5), t("क्षि"), n(1e300), t("3"), true.into(), t("")]);
        b.column("B1", &[n(45000.0), n(0.25), n(-1e300), err(ErrorKind::NA), n(2.0)]);
        b.column("C1", &[n(-100.0), n(30.0), n(40.0), n(50.0), n(0.0)]);
        prop_assert!(ed_formula::is_supported(name), "{}", name);
        let call = format!("{name}({})", args.join(","));
        let v = b.eval(&if inside { format!("=SUMPRODUCT({call})") } else { format!("={call}") });
        if let ed_formula::Value::Number(x) = v {
            prop_assert!(x.is_finite());
        }
        if let ed_formula::Value::Text(s) = v {
            prop_assert!(s.encode_utf16().count() <= 32_767);
        }
    }

    #[test]
    fn number_formats_never_panic(
        format in prop_oneof![
            "[0#?.,%/ 1-9E+;@_*-]{0,20}",
            "[ymdhse:/. ,0AMP\\[\\]]{0,20}",
            "(\\[[<>=]{1,2}-?[0-9]{1,3}\\])?[0#?/.,]{0,9};(\\[<0\\])?[0#अ\\\\]{0,9};?.{0,9}",
            ".{0,40}",
        ],
        x in prop_oneof![any::<f64>(), -5000.0..60000.0f64, Just(2958465.99999999), Just(0.0)],
        date1904 in any::<bool>(),
    ) {
        let mut b = Book::new();
        b.store.date1904 = date1904;
        b.set("A1", x).set("A2", format);
        b.eval("=TEXT(A1,A2)");
    }
}
