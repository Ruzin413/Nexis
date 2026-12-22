//! Conditional formatting, validation, comments, names, charts and arrays,
//! checked against `excel-rules.xlsx`, which Excel wrote.

use ed_model::history::Document;
use ed_model::sheet::{
    Allowed, Anchor, Bounds, ChartPart, Comment, Corner, DefinedName, DrawingKind, Look, Message,
    Relation, Rule, RuleKind, Severity, SheetDrawing, Spill, Stop, TextTest, Validation,
};
use ed_model::sheet_ops::Axis;
use std::sync::Arc;

use super::*;

fn file() -> Vec<u8> {
    data_file("excel-rules.xlsx")
}

fn num(s: &str) -> Stop {
    Stop::Number(s.into())
}

fn numbers(v: &[f64]) -> Vec<CellValue> {
    v.iter().map(|n| CellValue::Number(*n)).collect()
}

fn note(text: &str) -> Comment {
    Comment {
        author: "Author".into(),
        text: text.into(),
        ..Comment::default()
    }
}

#[test]
fn rules_made_in_excel_read() {
    let (wb, _) = open(&file()).unwrap();
    let rules = &wb.sheets[0].rules;
    let b = || vec![area("B2:B9")];
    let look = |l: Look| l;
    let compare = |op, a: &str, b: Option<&str>| RuleKind::Compare {
        op,
        a: a.into(),
        b: b.map(str::to_owned),
    };
    let first = Rule {
        ranges: b(),
        kind: compare(Relation::Greater, "25", None),
        look: look(Look {
            font_color: Some(0x9C0006),
            fill_color: Some(0xFFC7CE),
            ..Look::default()
        }),
        stop: true,
    };
    assert_eq!(rules[0], first);
    assert_eq!(rules[1].kind, compare(Relation::Between, "10", Some("20")));
    assert_eq!(rules[1].look.bold, Some(true));
    assert!(!rules[1].stop);
    assert_eq!(rules[2].kind, RuleKind::Formula("$C2>50".into()));
    assert_eq!(rules[2].look.fill_color, Some(0xFFFF00));
    let late = RuleKind::Text {
        op: TextTest::Contains,
        text: "late".into(),
    };
    assert_eq!(rules[3].kind, late);
    let top = RuleKind::Top {
        count: 3,
        percent: false,
        bottom: false,
    };
    assert_eq!(rules[4].kind, top);
    let average = RuleKind::Average {
        below: false,
        or_equal: false,
        deviations: 0,
    };
    assert_eq!(rules[5].kind, average);
    assert_eq!(rules[6].kind, RuleKind::Duplicate);
    let scale = RuleKind::Scale(vec![
        (Stop::Min, 0xF8696B),
        (Stop::Percentile("50".into()), 0xFFEB84),
        (Stop::Max, 0x63BE7B),
    ]);
    assert_eq!(rules[7].kind, scale);
    assert!(matches!(
        rules[8].kind,
        RuleKind::Bar {
            color: 0x638EC6,
            show_value: true,
            ..
        }
    ));
    let icons = |set: &str| RuleKind::Icons {
        set: set.into(),
        stops: ["0", "33", "67"].map(|p| Stop::Percent(p.into())).to_vec(),
        reverse: false,
        show_value: true,
    };
    assert_eq!(rules[9].kind, icons("3TrafficLights1"));
    // These two stand in the extension list only.
    assert_eq!(rules[10].kind, RuleKind::Formula("F2=Lists!$A$1".into()));
    assert_eq!(rules[10].look.bold, Some(true));
    assert_eq!(rules[11].kind, icons("3Stars"));
    assert_eq!(rules.len(), 12);
}

#[test]
fn validations_notes_and_names_made_in_excel_read() {
    let (wb, _) = open(&file()).unwrap();
    let s = &wb.sheets[0];
    let v = &s.validations;
    let level = Validation {
        ranges: vec![area("G2:G9")],
        kind: Allowed::List("\"low,mid,high\"".into()),
        allow_blank: true,
        dropdown: true,
        prompt: Some(Message {
            title: "Level".into(),
            text: "Pick one".into(),
        }),
        checks: true,
        severity: Severity::Warning,
        error: Some(Message {
            title: "Hm".into(),
            text: "Not a level".into(),
        }),
    };
    assert_eq!(v[0], level);
    let whole = Allowed::Whole(Bounds {
        op: Relation::Between,
        a: "1".into(),
        b: Some("$B$2".into()),
    });
    assert_eq!((&v[1].kind, v[1].allow_blank), (&whole, false));
    assert_eq!(v[2].kind, Allowed::Custom("ISNUMBER(I2)".into()));
    assert_eq!(v[2].severity, Severity::Information);
    let date = Allowed::Date(Bounds {
        op: Relation::Greater,
        a: "45292".into(),
        b: None,
    });
    assert_eq!(v[3].kind, date);
    assert_eq!(v[4].kind, Allowed::List("Lists!$A$1:$A$3".into()));
    assert_eq!((v.len(), &v[4].ranges[..]), (5, &[area("F2:F9")][..]));

    let notes = [
        (at("D3"), note("second")),
        (at("B4"), note("Check this\nनोट")),
    ];
    assert_eq!(s.comments, notes.into());

    let name = |name: &str, sheet, formula: &str| DefinedName {
        name: name.into(),
        sheet,
        formula: formula.into(),
        hidden: false,
    };
    let names = [
        name("Local", Some(0), "Data!$A$1"),
        name("_xlnm.Print_Titles", Some(0), "Data!$1:$1"),
        name("Rate", None, "0.13"),
        name("Sales", None, "Data!$B$2:$B$9"),
    ];
    assert_eq!(wb.names, names);
}

#[test]
fn arrays_and_charts_made_in_excel_read() {
    let (wb, _) = open(&file()).unwrap();
    let s = &wb.sheets[1];
    let spill = |name: &str| s.cells[&at(name)].spill.clone().unwrap();
    let sorted = Spill {
        rows: 8,
        cols: 1,
        values: numbers(&[-5.0, 8.0, 12.0, 17.0, 21.0, 30.0, 30.0, 44.0]),
    };
    assert_eq!(*spill("C1"), sorted);
    assert_eq!(spill("E1").values, numbers(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]));
    assert!(!spill("E5").is_wide());
    assert!(s.cells[&at("E6")].spill.is_none());
    for filled in ["C2", "F1", "G2"] {
        assert!(!s.cells.contains_key(&at(filled)), "{filled}");
    }
    let d = &wb.sheets[0].drawings[0];
    let corner = |cell: &str, dx, dy| Corner {
        cell: at(cell),
        dx,
        dy,
    };
    let anchor = Anchor::Cells {
        from: corner("I13", 203200, 76200),
        to: corner("O27", 355600, 55880),
        sized: true,
    };
    assert_eq!((d.name.as_str(), d.anchor), ("Chart 1", anchor));
    let DrawingKind::Chart(c) = &d.kind else {
        panic!("not a chart")
    };
    assert_eq!(c.refs, ["Data!$B$1", "Data!$A$2:$A$9", "Data!$B$2:$B$9"]);
}

#[test]
fn an_unchanged_or_partly_changed_file_keeps_the_rest() {
    let bytes = file();
    let (wb, file) = open(&bytes).unwrap();
    assert!(changed_parts(&bytes, &file.save(&wb).unwrap()).is_empty());
    let mut edited = wb.clone();
    edited.sheets[0].cells.get_mut(&at("B2")).unwrap().value = CellValue::Number(13.0);
    let new = file.save(&edited).unwrap();
    assert_eq!(
        changed_parts(&bytes, &new),
        [
            "/[Content_Types].xml",
            "/xl/_rels/workbook.xml.rels",
            "/xl/calcChain.xml",
            "/xl/workbook.xml",
            "/xl/worksheets/sheet1.xml"
        ]
    );
    let old = part_text(&bytes, "/xl/worksheets/sheet1.xml");
    let new = part_text(&new, "/xl/worksheets/sheet1.xml");
    let tail = |s: &str| s[s.find("</sheetData>").unwrap()..].to_owned();
    assert_eq!(tail(&old), tail(&new));
}

/// Rows inserted above everything: all of it moves, and reads back.
#[test]
fn everything_moves_with_inserted_rows() {
    let bytes = file();
    let (mut wb, file) = open(&bytes).unwrap();
    let origins = file.sheet_origins();
    wb.apply(&SheetOp::insert(0, Axis::Rows, 1, 2)).unwrap();
    // As the formula crate would.
    wb.names[3].formula = "Data!$B$4:$B$11".into();
    let new = file.save_with_origins(&wb, &origins).unwrap();
    let (again, _) = open(&new).unwrap();
    assert_eq!(again.names, wb.names);
    for (a, b) in again.sheets.iter().zip(&wb.sheets) {
        assert_eq!(a.rules, b.rules);
        assert_eq!(a.validations, b.validations);
        assert_eq!(a.comments, b.comments);
        assert_eq!(a.drawings, b.drawings);
        assert_eq!(a.cells.len(), b.cells.len());
    }
    let sheet = part_text(&new, "/xl/worksheets/sheet1.xml");
    // Unchanged rules keep their words, both halves of the data bar move.
    assert!(sheet.contains("<x14:id>{") && sheet.contains("xm:sqref>C4:C11<"));
    assert!(sheet.contains("xm:sqref>F4:F11<"));
    let vml = part_text(&new, "/xl/drawings/vmlDrawing1.vml");
    assert!(vml.contains("<x:Row>5</x:Row>") && vml.contains("2, 12, 4, 11, 4, 18, 10, 15"));
    let filter = "localSheetId=\"0\" hidden=\"1\">Data!$A$1:$D$11<";
    assert!(part_text(&new, "/xl/workbook.xml").contains(filter));
}

fn every_kind() -> Vec<Rule> {
    let look = Look {
        bold: Some(true),
        italic: Some(false),
        underline: Some(true),
        strike: Some(true),
        font_color: Some(0x112233),
        fill_color: Some(0xFFEEDD),
        number_format: Some("0.0\" kg\"".into()),
        borders: Some(Borders {
            left: Some(Border {
                line: BorderLine::Dashed,
                color: Some(0x445566),
            }),
            ..Borders::default()
        }),
    };
    let top = |percent, bottom| RuleKind::Top {
        count: 7,
        percent,
        bottom,
    };
    let text = |op| RuleKind::Text {
        op,
        text: "a \"b\" <&>".into(),
    };
    let compare = |op, b: Option<&str>| RuleKind::Compare {
        op,
        a: "$A$1+1".into(),
        b: b.map(str::to_owned),
    };
    let kinds = vec![
        compare(Relation::LessOrEqual, None),
        compare(Relation::NotBetween, Some("9")),
        text(TextTest::Contains),
        text(TextTest::NotContains),
        text(TextTest::Begins),
        text(TextTest::Ends),
        RuleKind::Duplicate,
        RuleKind::Unique,
        top(true, false),
        top(false, true),
        RuleKind::Average {
            below: true,
            or_equal: true,
            deviations: 0,
        },
        RuleKind::Average {
            below: false,
            or_equal: false,
            deviations: 2,
        },
        RuleKind::Blank(true),
        RuleKind::Blank(false),
        RuleKind::Error(true),
        RuleKind::Error(false),
        RuleKind::Dates("lastWeek".into()),
        RuleKind::Dates("nextMonth".into()),
        RuleKind::Formula("B2>AVERAGE($B$2:$B$9)".into()),
        RuleKind::Scale(vec![(Stop::Min, 0xFFFFFF), (num("50"), 0xFF0000)]),
        RuleKind::Bar {
            min: Stop::Auto,
            max: Stop::Auto,
            color: 0x638EC6,
            show_value: true,
        },
        RuleKind::Bar {
            min: num("-10"),
            max: Stop::Percentile("90".into()),
            color: 0x63C384,
            show_value: false,
        },
        RuleKind::Icons {
            set: "5Arrows".into(),
            stops: ["0", "20", "40", "60", "80"]
                .map(|p| Stop::Percent(p.into()))
                .to_vec(),
            reverse: true,
            show_value: false,
        },
    ];
    let plain = |k: &RuleKind| {
        matches!(
            k,
            RuleKind::Scale(_) | RuleKind::Bar { .. } | RuleKind::Icons { .. }
        )
    };
    kinds
        .into_iter()
        .enumerate()
        .map(|(i, kind)| Rule {
            ranges: vec![area("B2:B9"), area("D2:D9")],
            look: if plain(&kind) {
                Look::default()
            } else {
                look.clone()
            },
            stop: i == 1,
            kind,
        })
        .collect()
}

fn chart(name: &str, kind: &str) -> SheetDrawing {
    let xml = format!(
        "<c:chartSpace xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\"><c:chart><c:plotArea><c:layout/><c:{kind}><c:varyColors val=\"1\"/><c:ser><c:idx val=\"0\"/><c:order val=\"0\"/><c:val><c:numRef><c:f>x</c:f></c:numRef></c:val></c:ser></c:{kind}></c:plotArea><c:plotVisOnly val=\"1\"/></c:chart></c:chartSpace>"
    );
    let corner = |cell: &str| Corner {
        cell: at(cell),
        dx: 9525,
        dy: 0,
    };
    SheetDrawing {
        name: name.into(),
        anchor: Anchor::Cells {
            from: corner("F2"),
            to: corner("K12"),
            sized: true,
        },
        kind: DrawingKind::Chart(ChartPart {
            xml: xml.into(),
            refs: vec!["'My Data'!$B$2:$B$9".into()],
        }),
        source: None,
        description: String::new(),
        hidden: false,
    }
}

/// A new workbook with one of everything, for Excel to open too.
pub(super) fn everything() -> Workbook {
    let mut s = Sheet {
        name: "My Data".into(),
        ..Sheet::default()
    };
    for (i, n) in [5.0, 9.0, 9.0, -3.0, 12.0, 0.0, 44.0, 7.0]
        .into_iter()
        .enumerate()
    {
        let cell = |v| Cell {
            value: CellValue::Number(v),
            ..Cell::default()
        };
        s.cells.insert(
            CellRef {
                row: i as u32 + 1,
                col: 1,
            },
            cell(n),
        );
        s.cells.insert(
            CellRef {
                row: i as u32 + 1,
                col: 3,
            },
            cell(n * 2.0),
        );
    }
    s.cells.insert(
        at("P1"),
        Cell {
            formula: Some("B2:B9*2".into()),
            value: CellValue::Number(10.0),
            spill: Some(Arc::new(Spill {
                rows: 8,
                cols: 1,
                values: numbers(&[10.0, 18.0, 18.0, -6.0, 24.0, 0.0, 88.0, 14.0]),
            })),
            ..Cell::default()
        },
    );
    s.rules = every_kind();
    let bounds = |op, a: &str, b: Option<&str>| Bounds {
        op,
        a: a.into(),
        b: b.map(str::to_owned),
    };
    s.validations = [
        Allowed::List("\"हो,होइन\"".into()),
        Allowed::Decimal(bounds(Relation::GreaterOrEqual, "0.5", None)),
        Allowed::TextLength(bounds(Relation::NotBetween, "1", Some("4"))),
        Allowed::Time(bounds(Relation::Less, "0.5", None)),
        Allowed::Any,
    ]
    .into_iter()
    .enumerate()
    .map(|(i, kind)| {
        let col = 12 + i as u32;
        Validation {
            ranges: vec![CellRange {
                top: 14,
                bottom: 20,
                left: col,
                right: col,
            }],
            kind,
            allow_blank: i % 2 == 0,
            dropdown: i != 1,
            prompt: Some(Message {
                title: "शीर्षक".into(),
                text: "Type \"it\"\nhere".into(),
            }),
            checks: true,
            severity: Severity::Stop,
            error: None,
        }
    })
    .collect();
    s.comments = [
        (
            at("B2"),
            Comment {
                author: "Asha".into(),
                text: "One\n<two> नोट".into(),
                ..Comment::default()
            },
        ),
        (
            at("D9"),
            Comment {
                author: "Bikram".into(),
                text: "last ".into(),
                ..Comment::default()
            },
        ),
    ]
    .into();
    s.drawings = vec![
        chart("Pie & more", "pieChart"),
        chart("Second", "doughnutChart"),
    ];
    s.filter = Some(Box::new(Filter {
        range: area("B1:D9"),
        columns: BTreeMap::new(),
    }));
    let name = |name: &str, sheet, formula: &str| DefinedName {
        name: name.into(),
        sheet,
        formula: formula.into(),
        hidden: false,
    };
    Workbook {
        sheets: vec![s],
        styles: vec![Style::default()],
        date1904: false,
        names: vec![
            name("कर", None, "0.13"),
            name("Total", Some(0), "SUM('My Data'!$B$2:$B$9)"),
        ],
        ..Workbook::default()
    }
}

fn assert_same_extras(a: &Workbook, b: &Workbook) {
    assert_eq!(a.names, b.names);
    for (a, b) in a.sheets.iter().zip(&b.sheets) {
        assert_eq!(a.rules, b.rules);
        assert_eq!(a.validations, b.validations);
        assert_eq!(a.comments, b.comments);
        assert_eq!(a.cells, b.cells);
        assert_eq!(a.filter, b.filter);
        assert_eq!(a.drawings.len(), b.drawings.len());
        for (a, b) in a.drawings.iter().zip(&b.drawings) {
            assert_eq!((&a.name, a.anchor), (&b.name, b.anchor));
            if let (DrawingKind::Chart(a), DrawingKind::Chart(b)) = (&a.kind, &b.kind) {
                assert_eq!(a.refs, b.refs);
            }
        }
    }
}

#[test]
fn everything_new_is_written_and_read() {
    let wb = everything();
    let bytes = save_new(&wb).unwrap();
    assert_consistent(&bytes);
    let (again, file) = open(&bytes).unwrap();
    assert_same_extras(&again, &wb);
    assert!(changed_parts(&bytes, &file.save(&again).unwrap()).is_empty());
    let names = part_text(&bytes, "/xl/workbook.xml");
    assert!(names.contains(
        "<definedName name=\"_xlnm._FilterDatabase\" localSheetId=\"0\" hidden=\"1\">'My Data'!$B$1:$D$9<"
    ));

    // Then all of it taken away again: nothing is left behind.
    let mut bare = again.clone();
    bare.names.clear();
    let s = &mut bare.sheets[0];
    (s.rules, s.validations, s.drawings) = Default::default();
    s.comments.clear();
    s.filter = None;
    let bytes = file.save(&bare).unwrap();
    assert_consistent(&bytes);
    let left = parts(&bytes);
    let extra = ["comments", "vml", "drawing", "chart"];
    let left: Vec<_> = left
        .keys()
        .filter(|k| extra.iter().any(|e| k.contains(e)))
        .collect();
    assert!(left.is_empty(), "{left:?}");
    let sheet = part_text(&bytes, "/xl/worksheets/sheet1.xml");
    for tag in ["conditional", "dataValid", "rawing", "extLst", "autoFilter"] {
        assert!(!sheet.contains(tag), "{tag}");
    }
    assert!(!part_text(&bytes, "/xl/workbook.xml").contains("definedName"));
}

#[test]
fn edits_to_the_extras_of_an_excel_file_are_written() {
    let bytes = file();
    let (mut wb, file) = open(&bytes).unwrap();
    let s = &mut wb.sheets[0];
    s.rules.remove(8);
    s.rules.insert(0, every_kind().remove(20));
    s.rules[1].stop = false;
    s.validations.remove(4);
    s.validations[0].kind = Allowed::List("\"a,b\"".into());
    s.comments.insert(at("B4"), note("edited"));
    s.comments.insert(at("A1"), note("new"));
    let moved = s.comments.remove(&at("D3")).unwrap();
    s.comments.insert(at("E30"), moved);
    if let DrawingKind::Chart(c) = &mut s.drawings[0].kind {
        c.refs[2] = "Data!$C$2:$C$9".into();
    }
    s.drawings.push(chart("Added", "pieChart"));
    wb.sheets[1].drawings.clear();
    wb.names.retain(|n| n.name != "Rate");
    let sort = wb.sheets[1].cells.get_mut(&at("E1")).unwrap();
    sort.formula = Some("SEQUENCE(1,2)".into());
    sort.spill = Some(Arc::new(Spill {
        rows: 1,
        cols: 2,
        values: numbers(&[1.0, 2.0]),
    }));
    let new = file.save(&wb).unwrap();
    assert_consistent(&new);
    let (again, file) = open(&new).unwrap();
    assert_same_extras(&again, &wb);
    assert!(changed_parts(&new, &file.save(&again).unwrap()).is_empty());
    if let Ok(dir) = std::env::var("ED_XLSX_SAMPLES") {
        std::fs::write(std::path::Path::new(&dir).join("edited-rules.xlsx"), &new).unwrap();
    }
    let left = parts(&new);
    assert!(
        !left.contains_key("/xl/charts/chart2.xml")
            || !left.contains_key("/xl/drawings/drawing2.xml")
    );
    assert!(left.contains_key("/xl/charts/style1.xml"));
}

pub(super) const NEWER: [&str; 5] = [
    "SORT(A1:A3)",
    "VSTACK(A1:A3,9)",
    "MAP(A1:A3,LAMBDA(x,x*2))",
    "SUM(C1#)",
    "SUM(A1:A3)",
];

/// All formulas but the last two fill other cells.
pub(super) fn newer_functions(formulas: &[&str; 5]) -> Workbook {
    let mut wb = Workbook {
        sheets: vec![Sheet {
            name: "Data".into(),
            ..Sheet::default()
        }],
        styles: vec![Style::default()],
        ..Workbook::default()
    };
    let sheet = &mut wb.sheets[0];
    for (row, n) in [3.0, 1.0, 2.0].into_iter().enumerate() {
        let cell = Cell {
            value: CellValue::Number(n),
            ..Cell::default()
        };
        sheet.cells.insert(
            CellRef {
                row: row as u32,
                col: 0,
            },
            cell,
        );
    }
    for (i, shown) in formulas.iter().enumerate() {
        let cell = Cell {
            value: CellValue::Number(0.0),
            formula: Some((*shown).into()),
            spill: (i < 3).then(|| {
                Arc::new(Spill {
                    rows: 1,
                    cols: 1,
                    values: Vec::new(),
                })
            }),
            ..Cell::default()
        };
        sheet.cells.insert(
            CellRef {
                row: 0,
                col: 2 + 2 * i as u32,
            },
            cell,
        );
    }
    sheet.rules = vec![Rule {
        ranges: vec![area("A1:A3")],
        kind: RuleKind::Formula("XOR(A1>1,A1>2)".into()),
        look: Look {
            fill_color: Some(0xFFFF00),
            ..Look::default()
        },
        stop: false,
    }];
    wb.names = vec![DefinedName {
        name: "Twice".into(),
        sheet: None,
        formula: "LAMBDA(x,x*2)".into(),
        hidden: false,
    }];
    wb
}

/// The file texts are the ones Excel writes (see
/// `crates/formula/tests/excel/file_text.tsv`).
#[test]
fn newer_functions_have_their_prefix_only_in_the_file() {
    let in_file = [
        "_xlfn._xlws.SORT(A1:A3)",
        "_xlfn.VSTACK(A1:A3,9)",
        "_xlfn.MAP(A1:A3,_xlfn.LAMBDA(_xlpm.x,_xlpm.x*2))",
        "SUM(_xlfn.ANCHORARRAY(C1))",
        "SUM(A1:A3)",
    ];
    let wb = newer_functions(&NEWER);
    let bytes = save_new(&wb).unwrap();
    let text = part_text(&bytes, "/xl/worksheets/sheet1.xml");
    for file in in_file {
        assert!(text.contains(&format!(">{file}</f>")), "{file} in {text}");
    }
    assert!(
        text.contains(">_xlfn.XOR(A1&gt;1,A1&gt;2)</formula>"),
        "{text}"
    );
    let text = part_text(&bytes, "/xl/workbook.xml");
    assert!(text.contains(">_xlfn.LAMBDA(_xlpm.x,_xlpm.x*2)<"), "{text}");

    let (again, _) = open(&bytes).unwrap();
    for (i, shown) in NEWER.iter().enumerate() {
        let cell = &again.sheets[0].cells[&CellRef {
            row: 0,
            col: 2 + 2 * i as u32,
        }];
        assert_eq!(cell.formula.as_deref(), Some(*shown));
    }
    assert_eq!(again.sheets[0].rules, wb.sheets[0].rules);
    assert_eq!(again.names, wb.names);
}

#[test]
fn functions_nobody_knows_yet_keep_their_prefix() {
    let shown = |t: &str| crate::formulas::shown(t.to_owned());
    assert_eq!(shown("_xlfn.IMAGINE(A1)"), "_xlfn.IMAGINE(A1)");
    assert_eq!(
        shown("_xlfn.CONCAT(A1,\"_xlfn.\")"),
        "CONCAT(A1,\"_xlfn.\")"
    );
    assert_eq!(shown("_xlfn.SINGLE(A1:A3)*A1:A3"), "@A1:A3*A1:A3");
    assert_eq!(shown("_xlfn.(broken"), "_xlfn.(broken");
}

#[test]
fn a_workbook_calculated_by_hand_stays_one() {
    let mut wb = newer_functions(&NEWER);
    wb.manual_calc = true;
    let bytes = save_new(&wb).unwrap();
    assert!(part_text(&bytes, "/xl/workbook.xml").contains("calcMode=\"manual\""));
    let (mut again, file) = open(&bytes).unwrap();
    assert!(again.manual_calc);
    // Unchanged, nothing is written; automatic again, the word goes.
    let same = part_text(&file.save(&again).unwrap(), "/xl/workbook.xml");
    assert_eq!(same, part_text(&bytes, "/xl/workbook.xml"));
    again.manual_calc = false;
    let text = part_text(&file.save(&again).unwrap(), "/xl/workbook.xml");
    assert!(!text.contains("calcMode"), "{text}");
    assert!(text.contains("<calcPr"));
}
