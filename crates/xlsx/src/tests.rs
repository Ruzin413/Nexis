//! Behaviour tests. The main fixture is built here, part by part, from XML
//! written the way Excel writes it; other files in `tests/data` come from
//! openpyxl and XlsxWriter.

use std::collections::{BTreeMap, HashMap};

use ed_model::sheet::{
    Border, BorderLine, Borders, Cell, CellRange, CellRef, CellValue, Compare, Condition, Criteria,
    DateGroup, Filter, Frozen, HAlign, PartKind, Sheet, Style, StyleId, VAlign, Workbook,
};
use ed_model::sheet_ops::{MAX_ROWS, SheetOp};
use ed_opc::{Package, Relationship, resolve_target};
use proptest::prelude::*;

use crate::refs::{rename_sheets, translate};
use crate::styles::apply_tint;
use crate::{SheetOrigins, open, save_new};

const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/";

mod extras;
mod locks;
mod outline;
mod page_setup;
mod page_setup_theme;
mod pivots;
mod scenarios;
mod split;
mod spots;
mod tables_data;
mod tables_filter;
mod tables_lines;
mod tabs;

fn at(name: &str) -> CellRef {
    crate::refs::parse_cell(name).unwrap()
}

fn rel(id: &str, kind: &str, target: &str) -> Relationship {
    Relationship {
        id: id.into(),
        rel_type: format!("{REL}{kind}"),
        target: target.into(),
        external: false,
    }
}

const WORKBOOK: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><fileVersion appName="xl"/><workbookPr defaultThemeVersion="164011"/><bookViews><workbookView xWindow="0" yWindow="0" windowWidth="28800" windowHeight="12300" activeTab="1"/></bookViews><sheets><sheet name="Data" sheetId="1" r:id="rId1"/><sheet name="नेपाली" sheetId="2" r:id="rId2"/><sheet name="Chart1" sheetId="3" r:id="rId3"/></sheets><definedNames><definedName name="_xlnm.Print_Area" localSheetId="1">'नेपाली'!$A$1:$B$2</definedName><definedName name="Total">Data!$A$1:$A$3</definedName><definedName name="Local" localSheetId="0">Data!$B$1</definedName></definedNames><calcPr calcId="191029"/><extLst><ext uri="{X}"><unknown xmlns="urn:unknown" keep="me"/></ext></extLst></workbook>"#;

const SHEET1: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:x14ac="http://schemas.microsoft.com/office/spreadsheetml/2009/9/ac"><dimension ref="A1:F6"/><sheetViews><sheetView workbookViewId="0"/></sheetViews><sheetFormatPr defaultRowHeight="15" x14ac:dyDescent="0.25"/><cols><col min="1" max="1" width="20.7109375" customWidth="1"/><col min="2" max="3" width="5" style="2" customWidth="1"/></cols><sheetData><row r="1" spans="1:6" ht="30" customHeight="1" x14ac:dyDescent="0.25"><c r="A1" s="1"><v>1.5</v></c><c r="B1" t="s"><v>0</v></c><c r="C1" t="s"><v>1</v></c><c r="D1" t="inlineStr"><is><r><rPr><b/></rPr><t>In</t></r><r><t xml:space="preserve">line </t></r></is></c><c r="E1" t="b"><v>1</v></c><c r="F1" t="e"><v>#DIV/0!</v></c></row><row r="2" spans="1:6"><c r="A2"><f t="shared" ref="A2:A4" si="0">A1*2+$B$1</f><v>3</v></c><c r="B2" t="str"><f>"a"&amp;"b"</f><v>ab</v></c><c r="C2" s="3"/><c r="D2" t="s"><v>2</v></c><c r="E2" s="2"><v>45000</v></c><c r="F2" s="4"><v>0.25</v></c></row><row r="3"><c r="A3"><f t="shared" si="0"/><v>6</v></c><c r="B3" t="s"><v>3</v></c></row><row r="4"><c r="A4"><f t="shared" si="0"/><v>12</v></c></row><row r="6" ht="5" customHeight="1"/></sheetData><mergeCells count="1"><mergeCell ref="E3:F4"/></mergeCells><conditionalFormatting sqref="A1:A4"><cfRule type="cellIs" dxfId="0" priority="1" operator="greaterThan"><formula>2</formula></cfRule></conditionalFormatting><dataValidations count="1"><dataValidation type="whole" sqref="B5"><formula1>1</formula1></dataValidation></dataValidations><pageMargins left="0.7" right="0.7" top="0.75" bottom="0.75" header="0.3" footer="0.3"/><pageSetup orientation="landscape"/><drawing r:id="rId1"/><legacyDrawing r:id="rId2"/><extLst><ext uri="{Y}"><foo:bar xmlns:foo="urn:foo" a="1"/></ext></extLst></worksheet>"#;

const SHEET2: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<x:worksheet xmlns:x="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><x:sheetData><x:row r="1"><x:c r="A1" t="inlineStr"><x:is><x:t>नमस्ते 😀</x:t></x:is></x:c><x:c r="B1" t="s"><x:v>4</x:v></x:c></x:row><x:row r="2"><x:c r="A2" t="d"><x:v>2024-03-01T12:00:00</x:v></x:c></x:row></x:sheetData></x:worksheet>"#;

const STRINGS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" count="5" uniqueCount="5"><si><t>Plain</t></si><si><r><rPr><b/><sz val="11"/></rPr><t>Bold</t></r><r><t xml:space="preserve"> and plain</t></r></si><si><t>東京</t><rPh sb="0" eb="2"><t>トウキョウ</t></rPh><phoneticPr fontId="1"/></si><si><t xml:space="preserve">  line_x000D_
two  </t></si><si><t>क्ष त्र ज्ञ श्र र्म _x005F_x0041_</t></si></sst>"#;

const STYLES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><numFmts count="1"><numFmt numFmtId="164" formatCode="0.000&quot;kg&quot;"/></numFmts><fonts count="3"><font><sz val="11"/><color theme="1"/><name val="Calibri"/><family val="2"/><scheme val="minor"/></font><font><b/><sz val="14"/><color theme="4" tint="0.39997558519241921"/><name val="Calibri"/></font><font><i/><u/><sz val="11"/><color indexed="10"/><name val="Mangal"/></font></fonts><fills count="4"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill><fill><patternFill patternType="solid"><fgColor rgb="FFFFFF00"/><bgColor indexed="64"/></patternFill></fill><fill><patternFill patternType="solid"><fgColor theme="5" tint="-0.249977111117893"/><bgColor indexed="64"/></patternFill></fill></fills><borders count="2"><border><left/><right/><top/><bottom/><diagonal/></border><border><left style="thin"><color auto="1"/></left><right style="thin"/><top style="thin"/><bottom style="thin"/><diagonal/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="5"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/><xf numFmtId="164" fontId="1" fillId="0" borderId="1" xfId="0" applyNumberFormat="1" applyFont="1" applyBorder="1" applyAlignment="1"><alignment horizontal="center" wrapText="1"/></xf><xf numFmtId="14" fontId="0" fillId="2" borderId="0" xfId="0" applyNumberFormat="1" applyFill="1"/><xf numFmtId="0" fontId="2" fillId="3" borderId="0" xfId="0" applyFont="1" applyFill="1"/><xf numFmtId="10" fontId="0" fillId="0" borderId="1" xfId="0" applyNumberFormat="1"/></cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles><dxfs count="1"><dxf><font><color rgb="FF9C0006"/></font></dxf></dxfs></styleSheet>"#;

const THEME: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="Office Theme"><a:themeElements><a:clrScheme name="Office"><a:dk1><a:sysClr val="windowText" lastClr="000000"/></a:dk1><a:lt1><a:sysClr val="window" lastClr="FFFFFF"/></a:lt1><a:dk2><a:srgbClr val="44546A"/></a:dk2><a:lt2><a:srgbClr val="E7E6E6"/></a:lt2><a:accent1><a:srgbClr val="4472C4"/></a:accent1><a:accent2><a:srgbClr val="ED7D31"/></a:accent2><a:accent3><a:srgbClr val="A5A5A5"/></a:accent3><a:accent4><a:srgbClr val="FFC000"/></a:accent4><a:accent5><a:srgbClr val="5B9BD5"/></a:accent5><a:accent6><a:srgbClr val="70AD47"/></a:accent6><a:hlink><a:srgbClr val="0563C1"/></a:hlink><a:folHlink><a:srgbClr val="954F72"/></a:folHlink></a:clrScheme></a:themeElements></a:theme>"#;

const DRAWING: &str = r#"<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing"/>"#;
const CHART: &str = r#"<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:f>Data!$A$1:$A$4</c:f></c:chartSpace>"#;
const CHARTSHEET: &str = r#"<chartsheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetViews><sheetView workbookViewId="0"/></sheetViews></chartsheet>"#;
const COMMENTS: &str = r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><authors><author>A</author></authors><commentList><comment ref="A1" authorId="0"><text><t>note</t></text></comment></commentList></comments>"#;
const CALC_CHAIN: &str = r#"<calcChain xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><c r="A2" i="1"/></calcChain>"#;

const CT_SHEET: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml";

/// A workbook with a bit of everything, the way Excel writes it.
fn fixture() -> Vec<u8> {
    let mut p = Package::new();
    let parts: &[(&str, &str, &str)] = &[
        (
            "/xl/workbook.xml",
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml",
            WORKBOOK,
        ),
        ("/xl/worksheets/sheet1.xml", CT_SHEET, SHEET1),
        ("/xl/worksheets/sheet2.xml", CT_SHEET, SHEET2),
        (
            "/xl/chartsheets/sheet1.xml",
            "application/vnd.openxmlformats-officedocument.spreadsheetml.chartsheet+xml",
            CHARTSHEET,
        ),
        (
            "/xl/sharedStrings.xml",
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml",
            STRINGS,
        ),
        (
            "/xl/styles.xml",
            "application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml",
            STYLES,
        ),
        (
            "/xl/theme/theme1.xml",
            "application/vnd.openxmlformats-officedocument.theme+xml",
            THEME,
        ),
        (
            "/xl/calcChain.xml",
            "application/vnd.openxmlformats-officedocument.spreadsheetml.calcChain+xml",
            CALC_CHAIN,
        ),
        (
            "/xl/drawings/drawing1.xml",
            "application/vnd.openxmlformats-officedocument.drawing+xml",
            DRAWING,
        ),
        (
            "/xl/drawings/drawing2.xml",
            "application/vnd.openxmlformats-officedocument.drawing+xml",
            DRAWING,
        ),
        (
            "/xl/charts/chart1.xml",
            "application/vnd.openxmlformats-officedocument.drawingml.chart+xml",
            CHART,
        ),
        (
            "/xl/comments1.xml",
            "application/vnd.openxmlformats-officedocument.spreadsheetml.comments+xml",
            COMMENTS,
        ),
        (
            "/xl/drawings/vmlDrawing1.vml",
            "application/vnd.openxmlformats-officedocument.vmlDrawing",
            "<xml/>",
        ),
        ("/xl/media/image1.png", "image/png", "\u{89}PNG fake"),
    ];
    for (name, ct, text) in parts {
        p.set_part(name, ct, text.as_bytes()).unwrap();
    }
    p.add_relationship(None, rel("rId1", "officeDocument", "xl/workbook.xml"))
        .unwrap();
    let wb = Some("/xl/workbook.xml");
    for r in [
        rel("rId1", "worksheet", "worksheets/sheet1.xml"),
        rel("rId2", "worksheet", "worksheets/sheet2.xml"),
        rel("rId3", "chartsheet", "chartsheets/sheet1.xml"),
        rel("rId4", "sharedStrings", "sharedStrings.xml"),
        rel("rId5", "styles", "styles.xml"),
        rel("rId6", "theme", "theme/theme1.xml"),
        rel("rId7", "calcChain", "calcChain.xml"),
    ] {
        p.add_relationship(wb, r).unwrap();
    }
    let s1 = Some("/xl/worksheets/sheet1.xml");
    p.add_relationship(s1, rel("rId1", "drawing", "../drawings/drawing1.xml"))
        .unwrap();
    p.add_relationship(s1, rel("rId2", "vmlDrawing", "../drawings/vmlDrawing1.vml"))
        .unwrap();
    p.add_relationship(s1, rel("rId3", "comments", "../comments1.xml"))
        .unwrap();
    let d1 = Some("/xl/drawings/drawing1.xml");
    p.add_relationship(d1, rel("rId1", "chart", "../charts/chart1.xml"))
        .unwrap();
    p.add_relationship(d1, rel("rId2", "image", "../media/image1.png"))
        .unwrap();
    let cs = Some("/xl/chartsheets/sheet1.xml");
    p.add_relationship(cs, rel("rId1", "drawing", "../drawings/drawing2.xml"))
        .unwrap();
    // The chart sheet's drawing shows the same picture.
    p.add_relationship(
        Some("/xl/drawings/drawing2.xml"),
        rel("rId1", "image", "../media/image1.png"),
    )
    .unwrap();
    p.save().unwrap()
}

fn text(s: &str) -> CellValue {
    CellValue::Text(s.into())
}

fn parts(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let p = Package::open(bytes).unwrap();
    p.part_names()
        .into_iter()
        .map(|n| (n.to_string(), p.part(n).unwrap().to_vec()))
        .collect()
}

/// Names of the parts that differ, were added or were removed.
fn changed_parts(before: &[u8], after: &[u8]) -> Vec<String> {
    let a = parts(before);
    let b = parts(after);
    let mut out: Vec<String> = a
        .keys()
        .chain(b.keys())
        .filter(|k| a.get(*k) != b.get(*k))
        .cloned()
        .collect();
    out.sort();
    out.dedup();
    out
}

fn part_text(bytes: &[u8], name: &str) -> String {
    let p = Package::open(bytes).unwrap();
    String::from_utf8(p.part(name).unwrap().to_vec()).unwrap()
}

/// Same sheets, values, formulas and widths, and every cell looks the same,
/// though style ids may differ: a restyled cell gets a format derived from
/// its own, so it keeps its borders.
fn assert_same_look(a: &Workbook, b: &Workbook) {
    assert_eq!(a.date1904, b.date1904);
    assert_eq!(a.sheets.len(), b.sheets.len());
    for (x, y) in a.sheets.iter().zip(&b.sheets) {
        assert_eq!(x.name, y.name);
        assert_eq!(x.col_widths, y.col_widths);
        for (x, y) in [
            (&x.col_styles, &y.col_styles),
            (&x.row_styles, &y.row_styles),
        ] {
            assert!(x.keys().eq(y.keys()), "{x:?} vs {y:?}");
            for (c, d) in x.values().zip(y.values()) {
                let (s, t) = (&a.styles[c.0 as usize], &b.styles[d.0 as usize]);
                assert!(crate::styles::same_style(s, t), "{s:?} vs {t:?}");
            }
        }
        assert_eq!(x.cells.len(), y.cells.len(), "{}", x.name);
        for ((p, c), (q, d)) in x.cells.iter().zip(&y.cells) {
            assert_eq!((p, &c.value, &c.formula), (q, &d.value, &d.formula));
            let (s, t) = (&a.styles[c.style.0 as usize], &b.styles[d.style.0 as usize]);
            assert!(crate::styles::same_style(s, t), "{p:?}: {s:?} vs {t:?}");
        }
    }
}

/// Every relationship target exists, every part has a content type, and
/// every override names a part.
fn assert_consistent(bytes: &[u8]) {
    let p = Package::open(bytes).unwrap();
    let names: Vec<String> = p.part_names().iter().map(|n| n.to_lowercase()).collect();
    for name in p.part_names() {
        // A name of an extension only has none to go by.
        let typed = name == "/_rels/.rels" || p.content_type(name).is_some();
        assert!(typed, "{name} has no type");
        let source = if name == "/_rels/.rels" {
            None
        } else if name.ends_with(".rels") {
            continue;
        } else {
            Some(name)
        };
        for r in p.relationships(source).unwrap() {
            if r.external {
                continue;
            }
            let t = resolve_target(source, &r.target).unwrap();
            assert!(
                names.contains(&t.to_lowercase()),
                "{name} -> {t} is missing"
            );
        }
    }
    let ct = String::from_utf8(p.part("/[Content_Types].xml").unwrap().to_vec()).unwrap();
    for piece in ct.split("PartName=\"").skip(1) {
        let part = &piece[..piece.find('"').unwrap()];
        assert!(
            names.contains(&part.to_lowercase()),
            "override for missing {part}"
        );
    }
}

#[test]
fn reads_values_formulas_and_strings() {
    let (wb, _) = open(&fixture()).unwrap();
    let names: Vec<&str> = wb.sheets.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Data", "नेपाली", "Chart1"]);
    assert!(!wb.date1904);
    let s = &wb.sheets[0];
    let v = |n: &str| s.cells[&at(n)].value.clone();
    let f = |n: &str| s.cells[&at(n)].formula.clone();
    assert_eq!(v("A1"), CellValue::Number(1.5));
    assert_eq!(v("B1"), text("Plain"));
    assert_eq!(v("C1"), text("Bold and plain"));
    assert_eq!(v("D1"), text("Inline "));
    assert_eq!(v("E1"), CellValue::Bool(true));
    assert_eq!(v("F1"), CellValue::Error("#DIV/0!".into()));
    assert_eq!(f("A2").as_deref(), Some("A1*2+$B$1"));
    assert_eq!(v("A2"), CellValue::Number(3.0));
    assert_eq!(f("A3").as_deref(), Some("A2*2+$B$1"));
    assert_eq!(f("A4").as_deref(), Some("A3*2+$B$1"));
    assert_eq!(v("A4"), CellValue::Number(12.0));
    assert_eq!(f("B2").as_deref(), Some("\"a\"&\"b\""));
    assert_eq!(v("B2"), text("ab"));
    assert_eq!(v("C2"), CellValue::Empty);
    assert_eq!(s.cells[&at("C2")].style, StyleId(3));
    // Phonetic guide text is not part of the string.
    assert_eq!(v("D2"), text("東京"));
    assert_eq!(v("B3"), text("  line\r\ntwo  "));
    assert_eq!(s.cells.len(), 15);
    assert_eq!(s.col_widths.get(&0), Some(&20.7109375));
    assert_eq!(s.col_widths.get(&1), Some(&5.0));
    assert_eq!(s.col_widths.get(&2), Some(&5.0));
    assert_eq!(s.col_widths.len(), 3);

    let s2 = &wb.sheets[1];
    assert_eq!(s2.cells[&at("A1")].value, text("नमस्ते 😀"));
    assert_eq!(s2.cells[&at("B1")].value, text("क्ष त्र ज्ञ श्र र्म _x0041_"));
    // 2024-03-01 12:00 is serial 45352.5 in the 1900 system.
    assert_eq!(s2.cells[&at("A2")].value, CellValue::Number(45352.5));
    assert!(wb.sheets[2].cells.is_empty());
}

#[test]
fn reads_styles_with_theme_and_indexed_colours() {
    let (wb, _) = open(&fixture()).unwrap();
    assert_eq!(wb.styles.len(), 5);
    assert_eq!(wb.styles[0].number_format, "General");
    assert_eq!(wb.styles[0].font_color, Some(0x000000));
    assert_eq!(
        wb.styles[1],
        Style {
            number_format: "0.000\"kg\"".into(),
            bold: true,
            italic: false,
            // Accent 1, lighter 40%, as Excel shows it.
            font_color: Some(0x8EA9DB),
            fill_color: None,
            ..wb.styles[1].clone()
        }
    );
    assert_eq!(wb.styles[2].number_format, "mm-dd-yy");
    assert_eq!(wb.styles[2].fill_color, Some(0xFFFF00));
    assert!(wb.styles[3].italic);
    assert_eq!(wb.styles[3].font_color, Some(0xFF0000));
    // Accent 2, darker 25%.
    assert_eq!(wb.styles[3].fill_color, Some(0xC65911));
    assert_eq!(wb.styles[4].number_format, "0.00%");
}

/// Expected values were read from Excel 365 through COM: a cell's
/// `Interior.ThemeColor` and `TintAndShade` set, `Interior.Color` read back.
#[test]
fn tint_matches_excel() {
    let cases = [
        (0x4472C4, 0.8, 0xD9E1F2),
        (0x4472C4, 0.6, 0xB4C6E7),
        (0x4472C4, 0.4, 0x8EA9DB),
        (0x4472C4, -0.25, 0x305496),
        (0x4472C4, -0.5, 0x203764),
        (0xED7D31, 0.8, 0xFCE4D6),
        (0xED7D31, 0.6, 0xF8CBAD),
        (0xED7D31, 0.4, 0xF4B084),
        (0xED7D31, -0.25, 0xC65911),
        (0xED7D31, -0.5, 0x833C0C),
    ];
    for (base, tint, want) in cases {
        assert_eq!(apply_tint(base, tint), want, "{base:06X} {tint}");
    }
    assert_eq!(apply_tint(0x123456, 0.0), 0x123456);
}

#[test]
fn shared_formulas_move_like_excel() {
    assert_eq!(translate("A1*2+$B$1", 1, 0), "A2*2+$B$1");
    assert_eq!(translate("SUM(A1:B2)", 2, 1), "SUM(B3:C4)");
    assert_eq!(translate("$A1+A$1+$A$1", 3, 3), "$A4+D$1+$A$1");
    assert_eq!(
        translate("Sheet2!A1+'My Sheet'!B2", 1, 1),
        "Sheet2!B2+'My Sheet'!C3"
    );
    assert_eq!(translate("SUM(A:A)+SUM(1:2)", 1, 1), "SUM(B:B)+SUM(2:3)");
    assert_eq!(translate("LOG10(A1)&\"A1\"", 1, 0), "LOG10(A2)&\"A1\"");
    assert_eq!(translate("A1-1.5E+3", 0, 1), "B1-1.5E+3");
    assert_eq!(translate("Table1[Col A]+A1", 1, 0), "Table1[Col A]+A2");
    assert_eq!(translate("A1", -1, 0), "#REF!");
    assert_eq!(translate("#REF!+TRUE", 1, 1), "#REF!+TRUE");
}

#[test]
fn sheet_renames_reach_defined_names() {
    let mut names = HashMap::new();
    names.insert("data".to_string(), Some("My Data".to_string()));
    names.insert("old".to_string(), None);
    assert_eq!(
        rename_sheets("Data!$A$1+'data'!B2+Other!C3", &names),
        "'My Data'!$A$1+'My Data'!B2+Other!C3"
    );
    assert_eq!(rename_sheets("SUM(Old!A1)", &names), "SUM(#REF!A1)");
    assert_eq!(
        rename_sheets("\"Data!A1\"&[1]Data!A1", &names),
        "\"Data!A1\"&[1]Data!A1"
    );
    // Swapping two names happens at once.
    let mut swap = HashMap::new();
    swap.insert("a".to_string(), Some("B".to_string()));
    swap.insert("b".to_string(), Some("A".to_string()));
    assert_eq!(rename_sheets("A!X1+B!X1", &swap), "B!X1+A!X1");
}

#[test]
fn saving_without_changes_keeps_every_part() {
    let original = fixture();
    let (wb, file) = open(&original).unwrap();
    let saved = file.save(&wb).unwrap();
    assert!(changed_parts(&original, &saved).is_empty());
    assert_eq!(
        Package::open(&saved).unwrap().part_names(),
        Package::open(&original).unwrap().part_names()
    );
}

#[test]
fn a_value_edit_touches_only_its_sheet_and_the_calculation_parts() {
    let original = fixture();
    let (mut wb, file) = open(&original).unwrap();
    let cell = wb.sheets[0].cells.get_mut(&at("A1")).unwrap();
    cell.value = CellValue::Number(2.0);
    let saved = file.save(&wb).unwrap();
    assert_eq!(
        changed_parts(&original, &saved),
        [
            "/[Content_Types].xml",
            "/xl/_rels/workbook.xml.rels",
            "/xl/calcChain.xml",
            "/xl/workbook.xml",
            "/xl/worksheets/sheet1.xml",
        ]
    );
    assert_consistent(&saved);
    let sheet = part_text(&saved, "/xl/worksheets/sheet1.xml");
    // Same style index, so borders and alignment stay.
    assert!(sheet.contains(r#"<c r="A1" s="1"><v>2</v></c>"#), "{sheet}");
    // The rest of the row and the other rows are untouched.
    assert!(sheet.contains(r#"<c r="D1" t="inlineStr"><is><r><rPr><b/></rPr><t>In</t></r>"#));
    assert!(
        sheet.contains(r#"<row r="2" spans="1:6"><c r="A2"><f t="shared" ref="A2:A4" si="0">"#)
    );
    assert!(sheet.contains(r#"<row r="1" ht="30" customHeight="1" x14ac:dyDescent="0.25">"#));
    assert!(sheet.contains(r#"<row r="6" ht="5" customHeight="1"/>"#));
    assert!(sheet.contains("<mergeCells count=\"1\"><mergeCell ref=\"E3:F4\"/>"));
    assert!(sheet.contains("<foo:bar xmlns:foo=\"urn:foo\" a=\"1\"/>"));
    let workbook = part_text(&saved, "/xl/workbook.xml");
    assert!(workbook.contains(r#"<calcPr calcId="191029" fullCalcOnLoad="1"/>"#));
    assert!(workbook.contains("<unknown xmlns=\"urn:unknown\" keep=\"me\"/>"));
    assert!(
        Package::open(&saved)
            .unwrap()
            .part("/xl/calcChain.xml")
            .is_none()
    );
    let (again, _) = open(&saved).unwrap();
    assert_eq!(again, wb);
}

#[test]
fn a_style_edit_keeps_borders_and_alignment() {
    let original = fixture();
    let (mut wb, file) = open(&original).unwrap();
    let mut italic = wb.styles[1].clone();
    italic.italic = true;
    italic.fill_color = Some(0x00FF00);
    wb.styles.push(italic.clone());
    wb.sheets[0].cells.get_mut(&at("A1")).unwrap().style = StyleId(5);
    // The rich string keeps its runs when only its style changes.
    wb.sheets[0].cells.get_mut(&at("C1")).unwrap().style = StyleId(5);
    let saved = file.save(&wb).unwrap();
    assert_eq!(
        changed_parts(&original, &saved),
        ["/xl/styles.xml", "/xl/worksheets/sheet1.xml"]
    );
    let styles = part_text(&saved, "/xl/styles.xml");
    assert!(
        styles.contains(r#"<xf numFmtId="164" fontId="3" fillId="4" borderId="1" xfId="0" applyNumberFormat="1" applyFont="1" applyBorder="1" applyAlignment="1" applyFill="1"><alignment horizontal="center" wrapText="1"/></xf><xf numFmtId="164" fontId="4" fillId="4" borderId="2" xfId="0" applyNumberFormat="1" applyFont="1" applyFill="1" applyBorder="1" applyAlignment="1"><alignment horizontal="center" wrapText="1"/></xf></cellXfs>"#),
        "{styles}"
    );
    // The new font keeps the size and name of the one it came from.
    assert!(styles.contains(r#"<font><b/><i/><sz val="14"/><color theme="4" tint="0.39997558519241921"/><name val="Calibri"/></font>"#), "{styles}");
    // C1 had another format, so it gets one of its own derived from that.
    assert!(styles.contains("<cellXfs count=\"7\">"));
    let sheet = part_text(&saved, "/xl/worksheets/sheet1.xml");
    assert!(
        sheet.contains(r#"<c r="A1" s="5"><v>1.5</v></c>"#),
        "{sheet}"
    );
    assert!(
        sheet.contains(r#"<c r="C1" s="6" t="s"><v>1</v></c>"#),
        "{sheet}"
    );
    let (again, _) = open(&saved).unwrap();
    assert_same_look(&again, &wb);
}

#[test]
fn changing_a_shared_formula_master_spells_out_the_others() {
    let (mut wb, file) = open(&fixture()).unwrap();
    wb.sheets[0].cells.get_mut(&at("A2")).unwrap().formula = Some("A1*3".into());
    let saved = file.save(&wb).unwrap();
    let sheet = part_text(&saved, "/xl/worksheets/sheet1.xml");
    assert!(
        sheet.contains(r#"<c r="A2"><f>A1*3</f><v>3</v></c>"#),
        "{sheet}"
    );
    assert!(
        sheet.contains(r#"<c r="A3"><f>A2*2+$B$1</f><v>6</v></c>"#),
        "{sheet}"
    );
    assert!(
        sheet.contains(r#"<c r="A4"><f>A3*2+$B$1</f><v>12</v></c>"#),
        "{sheet}"
    );
    assert!(!sheet.contains("si=\"0\""));
    let (again, _) = open(&saved).unwrap();
    assert_eq!(again, wb);

    // A changed cached value alone keeps the shared formula.
    let (mut wb, file) = open(&fixture()).unwrap();
    wb.sheets[0].cells.get_mut(&at("A2")).unwrap().value = CellValue::Number(4.0);
    let sheet = part_text(&file.save(&wb).unwrap(), "/xl/worksheets/sheet1.xml");
    assert!(
        sheet.contains(r#"<c r="A2"><f t="shared" ref="A2:A4" si="0">A1*2+$B$1</f><v>4</v></c>"#)
    );
    assert!(sheet.contains(r#"<c r="A3"><f t="shared" si="0"/><v>6</v></c>"#));
}

#[test]
fn new_text_goes_to_the_shared_strings_and_survives() {
    let samples = [
        "  leading and trailing  ",
        "line\r\nbreak\ttab",
        "control \u{1}\u{1F} chars",
        "looks like _x0041_ an escape",
        "नेपाली क्ष त्र ज्ञ श्र र्म",
        "emoji 😀👍🏽",
        "<&>\"'",
        "Plain",
    ];
    let original = fixture();
    let (mut wb, file) = open(&original).unwrap();
    for (i, s) in samples.iter().enumerate() {
        wb.sheets[1].cells.insert(
            CellRef {
                row: 10 + i as u32,
                col: 0,
            },
            Cell {
                value: text(s),
                ..Cell::default()
            },
        );
    }
    let saved = file.save(&wb).unwrap();
    let sst = part_text(&saved, "/xl/sharedStrings.xml");
    assert!(sst.contains("uniqueCount=\"12\""), "{sst}");
    assert!(sst.contains("<si><t xml:space=\"preserve\">  leading and trailing  </t></si>"));
    assert!(sst.contains("line_x000D_\nbreak\ttab"));
    assert!(sst.contains("control _x0001__x001F_ chars"));
    assert!(sst.contains("looks like _x005F_x0041_ an escape"));
    assert!(sst.contains("&lt;&amp;&gt;\"'"));
    let sheet = part_text(&saved, "/xl/worksheets/sheet2.xml");
    // Existing plain text reuses its entry.
    assert!(
        sheet.contains(r#"<x:c r="A18" t="s"><x:v>0</x:v></x:c>"#),
        "{sheet}"
    );
    let (again, _) = open(&saved).unwrap();
    assert_eq!(again, wb);
}

#[test]
fn sheets_added_removed_renamed_and_moved_stay_consistent() {
    let original = fixture();
    let (mut wb, file) = open(&original).unwrap();
    let mut origins = file.sheet_origins();
    // Remove "Data" with its drawing, chart and comments.
    let ops = [
        SheetOp::RemoveSheet {
            index: 0,
            formulas: ed_model::sheet_ops::Formulas::Set(Vec::new()),
        },
        SheetOp::MoveSheet { from: 1, to: 0 },
        SheetOp::AddSheet {
            index: 2,
            sheet: Box::default(),
            formulas: Vec::new(),
        },
    ];
    for op in &ops[..2] {
        ed_model::history::Document::apply(&mut wb, op).unwrap();
        origins.track(op);
    }
    let mut added = Sheet {
        name: "New ✓".into(),
        ..Sheet::default()
    };
    added.cells.insert(
        at("B2"),
        Cell {
            value: CellValue::Number(7.0),
            formula: Some("3+4".into()),
            style: StyleId(1),
            ..Cell::default()
        },
    );
    added.col_widths.insert(1, 30.0);
    wb.sheets.insert(2, added);
    origins.track(&ops[2]);
    wb.sheets[1].name = "Renamed".into();
    assert_eq!(origins, SheetOrigins(vec![Some(2), Some(1), None]));

    let saved = file.save_with_origins(&wb, &origins).unwrap();
    assert_consistent(&saved);
    let p = Package::open(&saved).unwrap();
    for gone in [
        "/xl/worksheets/sheet1.xml",
        "/xl/drawings/drawing1.xml",
        "/xl/charts/chart1.xml",
        "/xl/comments1.xml",
        "/xl/calcChain.xml",
    ] {
        assert!(p.part(gone).is_none(), "{gone} should be gone");
    }
    // The picture is still used by the chart sheet.
    assert!(p.part("/xl/media/image1.png").is_some());
    assert!(p.part("/xl/drawings/drawing2.xml").is_some());
    let workbook = part_text(&saved, "/xl/workbook.xml");
    assert!(
        workbook.contains(r#"<sheets><sheet name="Chart1" sheetId="3" r:id="rId3"/><sheet name="Renamed" sheetId="2" r:id="rId2"/><sheet name="New ✓" sheetId="4" r:id="rId8"/></sheets>"#),
        "{workbook}"
    );
    assert!(workbook.contains(r#"<definedName name="_xlnm.Print_Area" localSheetId="1">Renamed!$A$1:$B$2</definedName>"#), "{workbook}");
    assert!(workbook.contains(r#"<definedName name="Total">#REF!$A$1:$A$3</definedName>"#));
    assert!(!workbook.contains("name=\"Local\""));
    assert!(workbook.contains("activeTab=\"1\""));
    // The chart went with its sheet; a renamed sheet's charts follow it.
    let (again, _) = open(&saved).unwrap();
    let total = again.names.iter().find(|n| n.name == "Total");
    assert_eq!(total.unwrap().formula, "#REF!$A$1:$A$3");
    wb.names = again.names.clone();
    assert_eq!(again, wb);
}

#[test]
fn renaming_a_sheet_updates_names_and_charts_only() {
    let original = fixture();
    let (mut wb, file) = open(&original).unwrap();
    wb.sheets[0].name = "My Data".into();
    let saved = file.save(&wb).unwrap();
    assert_eq!(
        changed_parts(&original, &saved),
        [
            "/[Content_Types].xml",
            "/xl/_rels/workbook.xml.rels",
            "/xl/calcChain.xml",
            "/xl/charts/chart1.xml",
            "/xl/workbook.xml",
        ]
    );
    let chart = part_text(&saved, "/xl/charts/chart1.xml");
    assert!(chart.contains("<c:f>'My Data'!$A$1:$A$4</c:f>"), "{chart}");
    let workbook = part_text(&saved, "/xl/workbook.xml");
    assert!(workbook.contains(r#"<definedName name="Total">'My Data'!$A$1:$A$3</definedName>"#));
    assert!(
        workbook
            .contains(r#"<definedName name="Local" localSheetId="0">'My Data'!$B$1</definedName>"#)
    );
    assert_consistent(&saved);
}

#[test]
fn a_new_workbook_opens_with_what_was_written() {
    let mut wb = Workbook {
        sheets: vec![
            Sheet {
                name: "First".into(),
                ..Sheet::default()
            },
            Sheet {
                name: "दोस्रो".into(),
                ..Sheet::default()
            },
        ],
        styles: vec![
            Style::default(),
            Style {
                number_format: "0.00%".into(),
                bold: true,
                italic: true,
                font_color: Some(0x112233),
                fill_color: Some(0xFFEE00),
                ..Style::default()
            },
            Style {
                number_format: "#,##0.0 \"km\"".into(),
                ..Style::default()
            },
        ],
        date1904: true,
        ..Workbook::default()
    };
    let s = &mut wb.sheets[0];
    s.cells.insert(
        at("A1"),
        Cell {
            value: text("नमस्ते"),
            ..Cell::default()
        },
    );
    s.cells.insert(
        at("B1"),
        Cell {
            value: CellValue::Number(0.125),
            style: StyleId(1),
            ..Cell::default()
        },
    );
    s.cells.insert(
        at("C1"),
        Cell {
            value: CellValue::Number(1234.5),
            style: StyleId(2),
            ..Cell::default()
        },
    );
    s.cells.insert(
        at("A2"),
        Cell {
            value: CellValue::Number(1234.625),
            formula: Some("B1+C1*1".into()),
            ..Cell::default()
        },
    );
    s.cells.insert(
        at("B2"),
        Cell {
            value: CellValue::Bool(false),
            ..Cell::default()
        },
    );
    s.cells.insert(
        at("C2"),
        Cell {
            value: CellValue::Error("#N/A".into()),
            formula: Some("NA()".into()),
            ..Cell::default()
        },
    );
    s.cells.insert(
        at("XFD1048576"),
        Cell {
            value: CellValue::Number(1e-300),
            ..Cell::default()
        },
    );
    s.col_widths.insert(0, 12.5);
    s.col_widths.insert(1, 12.5);
    s.col_widths.insert(5, 3.0);
    let bytes = save_new(&wb).unwrap();
    assert_consistent(&bytes);
    let (mut again, _) = open(&bytes).unwrap();
    // Style 0 reads back with its format spelled out.
    assert_eq!(again.styles[0].number_format, "General");
    again.styles[0].number_format.clear();
    // The default font reads back by name, and as the text font of the
    // theme: a new workbook of Excel says `<scheme val="minor"/>` too.
    for style in &mut again.styles {
        assert_eq!(style.font_name.take().as_deref(), Some("Calibri"));
        let face = style.themed.face.take();
        assert_eq!(face, Some(ed_model::sheet::ThemeFace::Minor));
        assert_eq!(style.font_size.take(), Some(11.0));
    }
    // Every file names the style that cells begin with.
    let named: Vec<_> = again.cell_styles.drain(..).collect();
    let named: Vec<_> = named.iter().map(|s| (&*s.name, s.built_in)).collect();
    assert_eq!(named, [("Normal", Some(0))]);
    // Every file has a theme: the usual one, when the workbook has none.
    assert_eq!(again.design.take(), Some(wb.design()));
    assert_eq!(again, wb);
    let sheet = part_text(&bytes, "/xl/worksheets/sheet1.xml");
    assert!(sheet.contains(r#"<cols><col min="1" max="2" width="12.5" customWidth="1"/><col min="6" max="6" width="3" customWidth="1"/></cols><sheetData>"#), "{sheet}");
    assert!(sheet.contains(r#"<dimension ref="A1:XFD1048576"/>"#));
}

/// A copy of the fixture with one part's text changed.
fn with_part(name: &str, change: impl Fn(&str) -> String) -> Vec<u8> {
    let bytes = fixture();
    let mut p = Package::open(&bytes).unwrap();
    let ct = p.content_type(name).unwrap().to_string();
    let text = change(&part_text(&bytes, name));
    p.set_part(name, &ct, text.as_bytes()).unwrap();
    p.save().unwrap()
}

#[test]
fn restyling_keeps_what_the_model_does_not_know() {
    let original = with_part("/xl/styles.xml", |s| {
        let s = s.replace(
            r#"<alignment horizontal="center" wrapText="1"/>"#,
            r#"<alignment horizontal="centerContinuous" vertical="top" wrapText="1" textRotation="45"/><protection locked="0"/>"#,
        );
        s.replace(
            r#"<border><left style="thin">"#,
            r#"<border diagonalUp="1"><left style="thin">"#,
        )
        .replace(
            r#"<bottom style="thin"/><diagonal/>"#,
            r#"<bottom style="thin"/><diagonal style="hair"/>"#,
        )
    });
    let (mut wb, file) = open(&original).unwrap();
    assert_eq!(parts(&file.save(&wb).unwrap()), parts(&original));
    let old = wb.styles[1].clone();
    assert_eq!((old.h_align, old.v_align), (HAlign::Center, VAlign::Top));
    assert!(old.wrap && old.bold && !old.underline);
    assert_eq!(old.font_name.as_deref(), Some("Calibri"));
    assert_eq!(old.font_size, Some(14.0));
    assert_eq!(old.borders.right, Some(Border::default()));

    let new = Style {
        font_name: Some("Kalimati & Co".into()),
        font_size: Some(10.5),
        underline: true,
        strike: true,
        v_align: VAlign::Center,
        wrap: false,
        borders: Borders {
            top: Some(Border {
                line: BorderLine::Double,
                color: Some(0x123456),
            }),
            bottom: None,
            ..old.borders
        },
        ..old
    };
    wb.styles.push(new.clone());
    wb.sheets[0].cells.get_mut(&at("A1")).unwrap().style = StyleId(5);
    let saved = file.save(&wb).unwrap();
    let styles = part_text(&saved, "/xl/styles.xml");
    for expected in [
        r#"<font><b/><strike/><u/><sz val="10.5"/><color theme="4" tint="0.39997558519241921"/><name val="Kalimati &amp; Co"/></font>"#,
        r#"<alignment horizontal="centerContinuous" vertical="center" textRotation="45"/><protection locked="0"/>"#,
        r#"<border diagonalUp="1"><left style="thin"><color auto="1"/></left><right style="thin"/><top style="double"><color rgb="FF123456"/></top><bottom/><diagonal style="hair"/></border>"#,
    ] {
        assert!(styles.contains(expected), "{expected}\n{styles}");
    }
    let (again, _) = open(&saved).unwrap();
    assert_same_look(&again, &wb);
    assert_consistent(&saved);
}

#[test]
fn row_and_column_formats_are_written_and_read() {
    let original = with_part("/xl/worksheets/sheet2.xml", |_| {
        concat!(
            r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
            r#"<cols><col min="2" max="3" width="20" style="1" customWidth="1"/></cols><sheetData>"#,
            r#"<row r="1" ht="15"><c r="A1"><v>1</v></c></row>"#,
            r#"<row r="2" ht="40" customHeight="1"><c r="A2"><v>2</v></c></row>"#,
            r#"<row r="3" s="2" customFormat="1" ht="15"/><row r="4" s="2"/></sheetData></worksheet>"#
        )
        .to_string()
    });
    let (mut wb, file) = open(&original).unwrap();
    assert_eq!(parts(&file.save(&wb).unwrap()), parts(&original));
    let i = wb.sheets.iter().position(|s| !s.row_styles.is_empty());
    let s = &mut wb.sheets[i.unwrap()];
    assert_eq!(s.col_styles, [(1, StyleId(1)), (2, StyleId(1))].into());
    assert_eq!(s.row_styles, [(2, StyleId(2))].into());

    s.col_styles.insert(2, StyleId(3));
    s.col_styles.insert(9, StyleId(3));
    s.row_styles.remove(&2);
    s.row_styles.insert(6, StyleId(3));
    for cell in ["A1", "A2"] {
        s.cells.get_mut(&at(cell)).unwrap().style = StyleId(3);
    }
    let saved = file.save(&wb).unwrap();
    let xml = part_text(&saved, "/xl/worksheets/sheet2.xml");
    // The cells get a new format, 5, derived from their own.
    // Excel fits A1's row again; the height the user set stays.
    for expected in [
        r#"<row r="1"><c r="A1" s="5">"#,
        r#"<row r="2" ht="40" customHeight="1"><c r="A2" s="5">"#,
        r#"<row r="3"/><row r="4" s="2"/><row r="7" s="3" customFormat="1"/>"#,
        r#"<col min="2" max="2" width="20" style="1" customWidth="1"/>"#,
        r#"<col min="10" max="10" width="9.140625" style="3"/>"#,
    ] {
        assert!(xml.contains(expected), "{expected}\n{xml}");
    }
    let (again, _) = open(&saved).unwrap();
    assert_same_look(&again, &wb);
}

#[test]
fn no_sheets_and_bad_origins_are_errors() {
    assert!(matches!(
        save_new(&Workbook::default()),
        Err(crate::Error::NoSheets)
    ));
    let (wb, file) = open(&fixture()).unwrap();
    let bad = SheetOrigins(vec![Some(0), Some(0), None]);
    assert!(matches!(
        file.save_with_origins(&wb, &bad),
        Err(crate::Error::BadOrigins(_))
    ));
}

#[test]
fn a_file_that_breaks_the_limits_is_refused() {
    let bytes = fixture();
    let mut p = Package::open(&bytes).unwrap();
    let wb = WORKBOOK.replace("name=\"Data\"", "name=\"नेपाली\"");
    p.set_part(
        "/xl/workbook.xml",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml",
        wb.as_bytes(),
    )
    .unwrap();
    assert!(matches!(
        open(&p.save().unwrap()),
        Err(crate::Error::Limits(_))
    ));
}

#[test]
fn width_edits_keep_column_styles() {
    let original = fixture();
    let (mut wb, file) = open(&original).unwrap();
    wb.sheets[0].col_widths.insert(2, 9.0);
    wb.sheets[0].col_widths.remove(&0);
    let saved = file.save(&wb).unwrap();
    assert_eq!(
        changed_parts(&original, &saved),
        ["/xl/worksheets/sheet1.xml"]
    );
    let sheet = part_text(&saved, "/xl/worksheets/sheet1.xml");
    assert!(
        sheet.contains(r#"<cols><col min="2" max="2" width="5" style="2" customWidth="1"/><col min="3" max="3" width="9" style="2" customWidth="1"/></cols>"#),
        "{sheet}"
    );
    let (again, _) = open(&saved).unwrap();
    assert_eq!(again, wb);
}

#[test]
fn files_from_other_producers_read() {
    for name in ["openpyxl.xlsx", "xlsxwriter.xlsx"] {
        let path = format!("{}/tests/data/{name}", env!("CARGO_MANIFEST_DIR"));
        let Ok(bytes) = std::fs::read(&path) else {
            panic!("missing {path}");
        };
        let (wb, file) = open(&bytes).unwrap();
        let s = &wb.sheets[0];
        assert_eq!(s.name, "Sheet A");
        assert_eq!(s.cells[&at("A1")].value, text("नमस्ते"));
        assert_eq!(s.cells[&at("B1")].value, CellValue::Number(3.25));
        assert_eq!(s.cells[&at("C1")].value, text("emoji 😀"));
        assert_eq!(s.cells[&at("A2")].formula.as_deref(), Some("B1*2"));
        assert_eq!(s.cells[&at("B2")].value, CellValue::Bool(true));
        assert_eq!(s.cells[&at("C2")].value, text("  spaced  "));
        let bold = &wb.styles[s.cells[&at("A3")].style.0 as usize];
        assert!(bold.bold);
        assert_eq!(bold.font_color, Some(0xFF0000));
        assert_eq!(bold.fill_color, Some(0xFFFF00));
        assert_eq!(bold.number_format, "0.000");
        // XlsxWriter adds Excel's padding to the width it was given.
        assert!(
            s.col_widths
                .get(&0)
                .is_some_and(|w| (25.0..26.0).contains(w))
        );
        assert_eq!(wb.sheets[1].name, "दोस्रो");
        // Unchanged, the file is saved part for part.
        assert!(changed_parts(&bytes, &file.save(&wb).unwrap()).is_empty());
    }
}

fn data_file(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/data/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// `excel.xlsx` was saved by Excel 365; expected values are what Excel
/// showed for the same cells.
#[test]
fn a_file_saved_by_excel_reads() {
    let bytes = data_file("excel.xlsx");
    let (wb, file) = open(&bytes).unwrap();
    let names: Vec<&str> = wb.sheets.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Data", "नेपाली", "Spare"]);
    let s = &wb.sheets[0];
    let cell = |n: &str| &s.cells[&at(n)];
    assert_eq!(cell("A1").value, text("Item"));
    assert_eq!(cell("C2").formula.as_deref(), Some("B2*2"));
    // Filled down by Excel as a shared formula.
    assert_eq!(cell("C5").formula.as_deref(), Some("B5*2"));
    assert_eq!(cell("C5").value, CellValue::Number(15.0));
    assert_eq!(cell("B7").formula.as_deref(), Some("SUM(B2:B6)"));
    assert_eq!(cell("A8").value, text("line one\r\nline two"));
    assert_eq!(cell("A9").value, text("नमस्ते 😀"));
    assert_eq!(cell("A10").value, text("Bold start"));
    let header = &wb.styles[cell("A1").style.0 as usize];
    assert!(header.bold);
    // Accent 1 with TintAndShade 0.6, as Excel reported Interior.Color.
    assert_eq!(header.fill_color, Some(0xB4C6E7));
    assert_eq!(wb.styles[cell("B2").style.0 as usize].number_format, "0.00");
    let red = &wb.styles[cell("A9").style.0 as usize];
    assert!(red.italic);
    assert_eq!(red.font_color, Some(0xFF0000));
    assert!(s.col_widths[&0] > 22.0 && s.col_widths[&0] < 23.0);
    assert_eq!(
        wb.sheets[1].cells[&at("B1")].formula.as_deref(),
        Some("Data!B7*2")
    );
    assert!(changed_parts(&bytes, &file.save(&wb).unwrap()).is_empty());
}

/// Many cells, written and read back; prints the reading time.
#[test]
fn reads_100_000_cells() {
    let mut sheet = Sheet {
        name: "Big".into(),
        ..Sheet::default()
    };
    for r in 0..10_000u32 {
        for c in 0..10u32 {
            let value = if c % 3 == 0 {
                text(&format!("row {r} col {c}"))
            } else {
                CellValue::Number(f64::from(r * 10 + c) / 4.0)
            };
            let formula = (c == 9).then(|| format!("A{}+1", r + 1));
            sheet.cells.insert(
                CellRef { row: r, col: c },
                Cell {
                    value,
                    formula,
                    ..Cell::default()
                },
            );
        }
    }
    let wb = Workbook {
        sheets: vec![sheet],
        styles: vec![Style::default()],
        date1904: false,
        ..Workbook::default()
    };
    let bytes = save_new(&wb).unwrap();
    let start = std::time::Instant::now();
    let (read, file) = open(&bytes).unwrap();
    let elapsed = start.elapsed();
    println!("read 100,000 cells in {elapsed:?}");
    assert_eq!(read.sheets[0].cells.len(), 100_000);
    let start = std::time::Instant::now();
    let mut edited = read.clone();
    edited.sheets[0].cells.get_mut(&at("B5000")).unwrap().value = CellValue::Number(1.0);
    file.save(&edited).unwrap();
    println!(
        "saved one edit among 100,000 cells in {:?}",
        start.elapsed()
    );
}

/// Writes sample files for the openpyxl comparison in
/// `tests/check_with_openpyxl.py` when `ED_XLSX_SAMPLES` names a folder.
/// Every cell property once, for looking at in Excel.
fn styled() -> Workbook {
    let line = |line, color| Some(Border { line, color });
    let base = Style::default();
    let cells = [
        (
            "B2",
            "Arial 20",
            Style {
                font_name: Some("Arial".into()),
                font_size: Some(20.0),
                ..base.clone()
            },
        ),
        (
            "B3",
            "Underlined and struck",
            Style {
                underline: true,
                strike: true,
                font_color: Some(0xC00000),
                fill_color: Some(0xFFFF00),
                ..base.clone()
            },
        ),
        (
            "B4",
            "Wrapped text that needs several lines in this narrow column",
            Style {
                wrap: true,
                h_align: HAlign::Center,
                v_align: VAlign::Center,
                ..base.clone()
            },
        ),
        (
            "B5",
            "नमस्ते, यो लामो पाठ धेरै लाइनमा बस्छ र दायाँ मिल्छ",
            Style {
                wrap: true,
                h_align: HAlign::Right,
                v_align: VAlign::Top,
                font_size: Some(14.0),
                ..base.clone()
            },
        ),
        (
            "B7",
            "Borders",
            Style {
                borders: Borders {
                    left: line(BorderLine::Double, None),
                    right: line(BorderLine::Dashed, Some(0x0070C0)),
                    top: line(BorderLine::Thick, Some(0xFF0000)),
                    bottom: line(BorderLine::Thin, None),
                    ..Borders::default()
                },
                h_align: HAlign::Right,
                indent: 2,
                ..base.clone()
            },
        ),
        (
            "D4",
            "Top",
            Style {
                v_align: VAlign::Top,
                font_name: Some("No Such Font".into()),
                ..base.clone()
            },
        ),
    ];
    let mut wb = Workbook {
        sheets: vec![Sheet {
            name: "Styles".into(),
            ..Sheet::default()
        }],
        styles: vec![base.clone()],
        date1904: false,
        ..Workbook::default()
    };
    for (name, value, style) in cells {
        let id = StyleId(wb.styles.len() as u32);
        wb.styles.push(style);
        let cell = Cell {
            value: text(value),
            style: id,
            ..Cell::default()
        };
        wb.sheets[0].cells.insert(at(name), cell);
    }
    let id = StyleId(wb.styles.len() as u32);
    wb.styles.push(Style {
        bold: true,
        fill_color: Some(0xDDEBF7),
        ..base
    });
    let s = &mut wb.sheets[0];
    s.col_widths.insert(1, 20.0);
    s.col_styles.insert(5, id);
    s.row_styles.insert(9, id);
    wb
}

#[test]
fn write_samples_for_external_check() {
    let Ok(dir) = std::env::var("ED_XLSX_SAMPLES") else {
        return;
    };
    let dir = std::path::Path::new(&dir);
    std::fs::write(dir.join("styled.xlsx"), save_new(&styled()).unwrap()).unwrap();
    std::fs::write(dir.join("shaped.xlsx"), save_new(&shaped()).unwrap()).unwrap();
    let all = extras::everything();
    std::fs::write(dir.join("everything.xlsx"), save_new(&all).unwrap()).unwrap();
    let newer = extras::newer_functions(&extras::NEWER);
    std::fs::write(dir.join("prefixes.xlsx"), save_new(&newer).unwrap()).unwrap();
    let (mut wb, file) = open(&fixture()).unwrap();
    std::fs::write(dir.join("fixture.xlsx"), fixture()).unwrap();
    wb.sheets[0].cells.get_mut(&at("A1")).unwrap().value = CellValue::Number(99.0);
    wb.sheets[0].cells.insert(
        at("H8"),
        Cell {
            value: text("new नेपाली 😀\r\n_x0041_"),
            ..Cell::default()
        },
    );
    let mut bold = wb.styles[2].clone();
    bold.bold = true;
    wb.styles.push(bold);
    wb.sheets[0].cells.get_mut(&at("E2")).unwrap().style = StyleId(5);
    wb.sheets[1].name = "Renamed".into();
    std::fs::write(dir.join("edited.xlsx"), file.save(&wb).unwrap()).unwrap();
    for name in ["openpyxl.xlsx", "xlsxwriter.xlsx"] {
        let path = format!("{}/tests/data/{name}", env!("CARGO_MANIFEST_DIR"));
        let bytes = std::fs::read(path).unwrap();
        let (mut wb, file) = open(&bytes).unwrap();
        wb.sheets[0].cells.get_mut(&at("B1")).unwrap().value = CellValue::Number(4.5);
        wb.sheets.push(Sheet {
            name: "Added".into(),
            ..Sheet::default()
        });
        std::fs::write(dir.join(format!("edited-{name}")), file.save(&wb).unwrap()).unwrap();
    }
    let bytes = data_file("excel.xlsx");
    let (mut wb, file) = open(&bytes).unwrap();
    let data = &mut wb.sheets[0];
    data.cells.get_mut(&at("B2")).unwrap().value = CellValue::Number(100.0);
    data.cells.get_mut(&at("C3")).unwrap().formula = Some("B3*3".into());
    data.cells.insert(
        at("A12"),
        Cell {
            value: text("new\r\nनेपाली 😀 _x0041_"),
            ..Cell::default()
        },
    );
    let mut bold = wb.styles[wb.sheets[0].cells[&at("B3")].style.0 as usize].clone();
    bold.bold = true;
    bold.font_color = Some(0x00B050);
    wb.styles.push(bold);
    let id = StyleId(wb.styles.len() as u32 - 1);
    wb.sheets[0].cells.get_mut(&at("B3")).unwrap().style = id;
    wb.sheets[0].col_widths.insert(3, 15.0);
    std::fs::write(dir.join("edited-excel.xlsx"), file.save(&wb).unwrap()).unwrap();

    let (mut wb, file) = open(&bytes).unwrap();
    let mut origins = file.sheet_origins();
    let op = SheetOp::RemoveSheet {
        index: 2,
        formulas: ed_model::sheet_ops::Formulas::Set(Vec::new()),
    };
    origins.track(&op);
    wb.sheets.remove(2);
    let op = SheetOp::MoveSheet { from: 1, to: 0 };
    origins.track(&op);
    let moved = wb.sheets.remove(1);
    wb.sheets.insert(0, moved);
    let mut added = Sheet {
        name: "Added".into(),
        ..Sheet::default()
    };
    added.cells.insert(
        at("A1"),
        Cell {
            value: CellValue::Number(60.0),
            formula: Some("Data!B7*2".into()),
            ..Cell::default()
        },
    );
    let op = SheetOp::AddSheet {
        index: 2,
        sheet: Box::new(added.clone()),
        formulas: Vec::new(),
    };
    origins.track(&op);
    wb.sheets.push(added);
    wb.sheets[0].name = "नयाँ नाम".into();
    wb.sheets[1].name = "डेटा 1".into();
    std::fs::write(
        dir.join("structure-excel.xlsx"),
        file.save_with_origins(&wb, &origins).unwrap(),
    )
    .unwrap();

    let mut new = Workbook {
        sheets: vec![Sheet {
            name: "Fresh".into(),
            ..Sheet::default()
        }],
        styles: vec![
            Style::default(),
            Style {
                number_format: "0.0%".into(),
                bold: true,
                font_color: Some(0x0000FF),
                fill_color: Some(0xFFFF00),
                ..Style::default()
            },
        ],
        date1904: false,
        ..Workbook::default()
    };
    let s = &mut new.sheets[0];
    s.cells.insert(
        at("A1"),
        Cell {
            value: text("नमस्ते 😀"),
            ..Cell::default()
        },
    );
    s.cells.insert(
        at("B1"),
        Cell {
            value: CellValue::Number(0.5),
            style: StyleId(1),
            ..Cell::default()
        },
    );
    s.cells.insert(
        at("C1"),
        Cell {
            value: CellValue::Number(1.5),
            formula: Some("B1*3".into()),
            ..Cell::default()
        },
    );
    s.col_widths.insert(0, 30.0);
    std::fs::write(dir.join("new.xlsx"), save_new(&new).unwrap()).unwrap();
    pivots::samples(dir);
}

fn area(name: &str) -> CellRange {
    let (a, b) = name.split_once(':').unwrap();
    let (a, b) = (at(a), at(b));
    CellRange {
        top: a.row,
        left: a.col,
        bottom: b.row,
        right: b.col,
    }
}

/// A sheet with everything that stands around its cells.
fn shaped() -> Workbook {
    let mut wb = styled();
    let s = &mut wb.sheets[0];
    s.merges = vec![area("A1:C1"), area("E3:E6")];
    s.row_heights.set(1, 2, Some(30.0));
    s.row_heights.set(40, 40, Some(12.75));
    s.hidden_rows.set(4, 6, Some(()));
    s.hidden_cols.set(3, 3, Some(()));
    s.hidden_cols.set(7, 9, Some(()));
    s.frozen = Frozen { rows: 1, cols: 2 };
    let values = Criteria::Values {
        shown: vec!["क & \"ख\"".into(), "7".into()],
        blanks: true,
        dates: Vec::new(),
    };
    let condition = |op, value: &str| Condition {
        op,
        value: value.into(),
    };
    let custom = Criteria::Custom {
        first: condition(Compare::GreaterOrEqual, "3"),
        second: Some(condition(Compare::NotEqual, "*x*")),
        both: true,
    };
    let group = |month, day| DateGroup {
        year: 2026,
        month,
        day,
    };
    let dates = Criteria::Values {
        shown: Vec::new(),
        blanks: false,
        dates: vec![
            group(None, None),
            group(Some(2), None),
            group(Some(12), Some(22)),
        ],
    };
    let top = Criteria::Top {
        count: 12.5,
        percent: true,
        bottom: true,
    };
    s.filter = Some(Box::new(Filter {
        range: area("A2:D20"),
        columns: [(0, values), (1, dates), (2, custom), (3, top)].into(),
    }));
    wb
}

fn sheet_xml(bytes: &[u8]) -> String {
    part_text(bytes, "/xl/worksheets/sheet1.xml")
}

#[test]
fn what_stands_around_cells_is_written_and_read() {
    let wb = shaped();
    let bytes = save_new(&wb).unwrap();
    let (back, file) = open(&bytes).unwrap();
    for kind in PartKind::ALL {
        assert_eq!(back.sheets[0].part(kind), wb.sheets[0].part(kind));
    }
    // The schema fixes this order; Excel refuses another one.
    let xml = sheet_xml(&bytes);
    let places: Vec<usize> = [
        "<dimension",
        "<sheetViews",
        "<sheetFormatPr",
        "<cols",
        "<sheetData",
        "<autoFilter",
        "<mergeCells count=\"2\"",
        "<pageMargins",
    ]
    .iter()
    .map(|t| xml.find(t).unwrap_or_else(|| panic!("{t} in {xml}")))
    .collect();
    assert!(places.is_sorted(), "{places:?}");
    assert!(xml.contains("<pane xSplit=\"2\" ySplit=\"1\" topLeftCell=\"C2\""));
    // Nothing changed: nothing is written.
    assert_eq!(parts(&file.save(&back).unwrap()), parts(&bytes));

    // All of it taken away again.
    let mut plain = back.clone();
    let s = &mut plain.sheets[0];
    s.merges.clear();
    s.row_heights = Default::default();
    s.hidden_rows = Default::default();
    s.hidden_cols = Default::default();
    s.frozen = Default::default();
    s.filter = None;
    let bytes = file.save(&plain).unwrap();
    let xml = sheet_xml(&bytes);
    for gone in ["mergeCell", "autoFilter", "<pane", "hidden", "customHeight"] {
        assert!(!xml.contains(gone), "{gone} in {xml}");
    }
    assert_eq!(open(&bytes).unwrap().0.sheets, plain.sheets);
}

#[test]
fn rows_hidden_to_the_end_of_the_sheet_stay_small() {
    let mut wb = styled();
    let s = &mut wb.sheets[0];
    s.hidden_rows.set(30, MAX_ROWS - 1, Some(()));
    s.hidden_rows.set(3, 3, Some(()));
    s.row_heights.set(0, MAX_ROWS - 1, Some(20.0));
    s.row_heights.set(5, 6, None);
    let bytes = save_new(&wb).unwrap();
    let xml = sheet_xml(&bytes);
    assert!(xml.len() < 10_000);
    assert!(xml.contains("zeroHeight=\"1\""));
    let (back, file) = open(&bytes).unwrap();
    assert_eq!(back.sheets[0].hidden_rows, wb.sheets[0].hidden_rows);
    assert_eq!(back.sheets[0].row_heights, wb.sheets[0].row_heights);
    // And shown again.
    wb.sheets[0].hidden_rows = Default::default();
    wb.sheets[0].row_heights = Default::default();
    let bytes = file.save(&wb).unwrap();
    assert!(!sheet_xml(&bytes).contains("zeroHeight"));
    let (back, _) = open(&bytes).unwrap();
    assert!(back.sheets[0].hidden_rows.is_empty() && back.sheets[0].row_heights.is_empty());
}

#[test]
fn filters_this_program_does_not_know_keep_their_text() {
    let color = "<colorFilter dxfId=\"0\"/>";
    let hours = "<filters><dateGroupItem year=\"2026\" month=\"2\" day=\"3\" hour=\"4\" dateTimeGrouping=\"hour\"/></filters>";
    let sheet = concat!(
        "<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">",
        "<sheetViews><sheetView tabSelected=\"1\" topLeftCell=\"A3\" workbookViewId=\"0\">",
        "<pane ySplit=\"2\" topLeftCell=\"A9\" state=\"frozen\"/><selection pane=\"bottomLeft\"/>",
        "</sheetView></sheetViews><cols><col min=\"2\" max=\"2\" width=\"0\" hidden=\"1\" customWidth=\"1\"/></cols>",
        "<sheetData><row r=\"1\"><c r=\"A1\"><v>1</v></c></row></sheetData>",
        "<autoFilter ref=\"A1:C9\"><filterColumn colId=\"0\">TOP</filterColumn>",
        "<filterColumn colId=\"1\">DATES</filterColumn></autoFilter>",
        "<mergeCells count=\"3\"><mergeCell ref=\"A2:B3\"/><mergeCell ref=\"B3:C4\"/>",
        "<mergeCell ref=\"nonsense\"/></mergeCells></worksheet>"
    );
    let sheet = sheet.replace("TOP", color).replace("DATES", hours);
    let bytes = with_part("/xl/worksheets/sheet1.xml", |_| sheet.clone());
    let (mut wb, file) = open(&bytes).unwrap();
    let s = &mut wb.sheets[0];
    // The two rows scrolled off above the frozen ones count as frozen.
    assert_eq!(s.frozen, Frozen { rows: 4, cols: 0 });
    assert_eq!(s.merges, [area("A2:B3")]);
    assert!(s.hidden_cols.contains(1) && s.col_widths.is_empty());
    let filter = s.filter.as_mut().unwrap();
    assert_eq!(filter.columns[&0], Criteria::Other(color.into()));
    assert_eq!(filter.columns[&1], Criteria::Other(hours.into()));
    filter.columns.insert(
        2,
        Criteria::Values {
            shown: vec!["a".into()],
            blanks: false,
            dates: Vec::new(),
        },
    );
    let xml = sheet_xml(&file.save(&wb).unwrap());
    for kept in [color, hours, "<filter val=\"a\"/>", "A2:B3", "tabSelected"] {
        assert!(xml.contains(kept), "{kept} in {xml}");
    }
}

#[test]
fn filters_by_rank_and_time_are_read_as_excel_writes_them() {
    let sheet = concat!(
        "<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">",
        "<sheetData><row r=\"1\"><c r=\"A1\"><v>1</v></c></row></sheetData>",
        "<autoFilter ref=\"A1:C9\">",
        "<filterColumn colId=\"0\"><top10 val=\"3\" filterVal=\"9\"/></filterColumn>",
        "<filterColumn colId=\"1\"><dynamicFilter type=\"lastMonth\" val=\"1\" maxVal=\"2\"/>",
        "</filterColumn></autoFilter></worksheet>"
    );
    let bytes = with_part("/xl/worksheets/sheet1.xml", |_| sheet.to_owned());
    let (wb, _) = open(&bytes).unwrap();
    let columns = &wb.sheets[0].filter.as_ref().unwrap().columns;
    let top = Criteria::Top {
        count: 3.0,
        percent: false,
        bottom: false,
    };
    assert_eq!(columns[&0], top);
    assert_eq!(columns[&1], Criteria::Dynamic("lastMonth".into()));
}

/// Overwrites bytes of a part with `junk`; `None` if the package layer
/// itself refuses the result.
fn corrupt_part(name: &str, offset: usize, junk: &[u8]) -> Option<Vec<u8>> {
    let bytes = fixture();
    let mut p = Package::open(&bytes).unwrap();
    let mut data = p.part(name).unwrap().to_vec();
    let start = offset % data.len();
    for (i, b) in junk.iter().enumerate() {
        if let Some(d) = data.get_mut(start + i) {
            *d = *b;
        }
    }
    let ct = p.content_type(name).unwrap().to_string();
    p.set_part(name, &ct, data).ok()?;
    p.save().ok()
}

const PARTS: &[&str] = &[
    "/xl/workbook.xml",
    "/xl/worksheets/sheet1.xml",
    "/xl/worksheets/sheet2.xml",
    "/xl/sharedStrings.xml",
    "/xl/styles.xml",
    "/xl/theme/theme1.xml",
    "/xl/_rels/workbook.xml.rels",
    "/_rels/.rels",
    "/[Content_Types].xml",
];

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    #[test]
    fn corrupted_parts_never_panic(
        which in 0..PARTS.len(),
        offset in any::<usize>(),
        junk in proptest::collection::vec(any::<u8>(), 1..12),
    ) {
        let Some(bytes) = corrupt_part(PARTS[which], offset, &junk) else {
            return Ok(());
        };
        if let Ok((mut wb, file)) = open(&bytes) {
            let _ = file.save(&wb);
            if let Some(s) = wb.sheets.first_mut() {
                s.cells.insert(at("A1"), Cell { value: text("x"), ..Cell::default() });
            }
            let _ = file.save(&wb);
        }
    }

    #[test]
    fn corrupted_sheet_parts_never_panic(
        offset in any::<usize>(),
        junk in "[0-9A-Z:<>/\" =-]{1,8}",
    ) {
        thread_local!(static SHAPED: Vec<u8> = save_new(&shaped()).unwrap());
        let bytes = SHAPED.with(|b| b.clone());
        let mut p = Package::open(&bytes).unwrap();
        let name = "/xl/worksheets/sheet1.xml";
        let mut data = p.part(name).unwrap().to_vec();
        let start = offset % data.len();
        let end = (start + junk.len()).min(data.len());
        data.splice(start..end, junk.bytes());
        let ct = p.content_type(name).unwrap().to_string();
        p.set_part(name, &ct, data).unwrap();
        if let Ok((mut wb, file)) = open(&p.save().unwrap()) {
            let _ = file.save(&wb);
            wb.sheets[0].frozen = Frozen { rows: 3, cols: 0 };
            wb.sheets[0].hidden_rows.set(2, 2, Some(()));
            wb.sheets[0].merges.clear();
            let _ = file.save(&wb);
        }
    }

    #[test]
    fn corrupted_zips_never_panic(offset in any::<usize>(), value in any::<u8>(), cut in any::<usize>()) {
        let mut bytes = fixture();
        let i = offset % bytes.len();
        bytes[i] = value;
        let _ = open(&bytes);
        bytes.truncate(cut % (bytes.len() + 1));
        let _ = open(&bytes);
    }

    #[test]
    fn edits_change_only_the_parts_they_should(
        edits in proptest::collection::vec((0..2usize, 0..12u32, 0..8u32, any::<i32>(), any::<bool>()), 1..8),
        style_only in any::<bool>(),
    ) {
        let original = fixture();
        let (mut wb, file) = open(&original).unwrap();
        let mut sheets_touched = [false; 2];
        for (sheet, row, col, n, is_text) in &edits {
            let at = CellRef { row: *row, col: *col };
            let cells = &mut wb.sheets[*sheet].cells;
            if style_only {
                if let Some(c) = cells.get_mut(&at) {
                    let s = (c.style.0 + 1) % 5;
                    if s != c.style.0 {
                        c.style = StyleId(s);
                        sheets_touched[*sheet] = true;
                    }
                }
                continue;
            }
            let value = if *is_text { text(&format!("t{n}")) } else { CellValue::Number(f64::from(*n)) };
            let old = cells.get(&at).cloned();
            let cell = cells.entry(at).or_default();
            cell.value = value;
            cell.formula = None;
            if old.as_ref() != Some(cell) {
                sheets_touched[*sheet] = true;
            }
        }
        let saved = file.save(&wb).unwrap();
        let changed = changed_parts(&original, &saved);
        let mut allowed = vec![
            "/xl/styles.xml".to_string(),
            "/xl/sharedStrings.xml".to_string(),
        ];
        if !style_only {
            allowed.extend([
                "/[Content_Types].xml".to_string(),
                "/xl/_rels/workbook.xml.rels".to_string(),
                "/xl/calcChain.xml".to_string(),
                "/xl/workbook.xml".to_string(),
            ]);
        }
        for (i, touched) in sheets_touched.iter().enumerate() {
            let name = format!("/xl/worksheets/sheet{}.xml", i + 1);
            prop_assert_eq!(*touched, changed.contains(&name), "{} touched={}", name, touched);
            allowed.push(name);
        }
        for c in &changed {
            prop_assert!(allowed.contains(c), "{} changed unexpectedly", c);
        }
        let (again, _) = open(&saved).unwrap();
        assert_same_look(&again, &wb);
    }
}
