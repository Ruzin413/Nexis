//! Another theme for a workbook, as Excel would write it.

use ed_model::doc::THEMES;
use ed_model::history::Document;
use ed_model::sheet::{NamedStyle, ThemeColor, ThemeFace};

use super::*;

fn part(bytes: &[u8], name: &str) -> String {
    let package = Package::open(bytes).unwrap();
    String::from_utf8(package.part(name).unwrap().to_vec()).unwrap()
}

/// `wb` in the theme Facet: accent 1 is 90C226 and accent 2 54A021 there, and
/// all fonts are Trebuchet MS.
fn in_facet(wb: &mut Workbook) {
    let facet = THEMES.iter().find(|t| t.name == "Facet").unwrap();
    let new = wb.designed(wb.design().with_all(facet));
    wb.apply(&SheetOp::SetDesign(Box::new(new))).unwrap();
}

#[test]
fn cells_keep_following_the_theme_in_the_file() {
    let source = fixture();
    let (mut wb, file) = open(&source).unwrap();
    assert_eq!(wb.styles[0].themed.face, Some(ThemeFace::Minor));
    let accent = |place, tint| Some(ThemeColor { place, tint });
    assert_eq!(wb.styles[1].themed.font, accent(4, 0.39997558519241921));
    assert_eq!(wb.styles[3].themed.fill, accent(5, -0.249977111117893));
    in_facet(&mut wb);
    let bytes = file.save(&wb).unwrap();
    // Only the names of the fonts of the theme are other ones.
    let text = part(&bytes, "/xl/styles.xml");
    assert_eq!(
        text,
        STYLES.replace(
            "<name val=\"Calibri\"/><family val=\"2\"/><scheme",
            "<name val=\"Trebuchet MS\"/><family val=\"2\"/><scheme"
        )
    );
    let theme = part(&bytes, "/xl/theme/theme1.xml");
    assert!(theme.contains("<a:accent1><a:srgbClr val=\"90C226\"/></a:accent1>"));
    let (back, again) = open(&bytes).unwrap();
    assert_eq!(back.styles, wb.styles);
    assert_eq!(back.theme, wb.theme);
    assert_eq!(back.design, wb.design);
    // Without a change the second save is the same file.
    let second = again.save(&back).unwrap();
    assert_eq!(part(&second, "/xl/styles.xml"), text);
    assert_eq!(part(&second, "/xl/theme/theme1.xml"), theme);
}

#[test]
fn a_theme_taken_back_leaves_the_file_as_it_was() {
    let source = fixture();
    let (mut wb, file) = open(&source).unwrap();
    let new = wb.designed(wb.design().with_all(&THEMES[4]));
    let undo = wb.apply(&SheetOp::SetDesign(Box::new(new))).unwrap();
    wb.apply(&undo).unwrap();
    let bytes = file.save(&wb).unwrap();
    for name in ["/xl/styles.xml", "/xl/theme/theme1.xml"] {
        assert_eq!(part(&bytes, name), part(&source, name));
    }
}

#[test]
fn a_new_workbook_can_have_a_theme() {
    let mut accented = Style::default();
    let all = NamedStyle::built_in(&Default::default());
    let accent = all.iter().find(|s| &*s.name == "20% - Accent2").unwrap();
    accent.put_on(&mut accented);
    let mut sheet = Sheet {
        name: "पाना".into(),
        ..Sheet::default()
    };
    let cell = Cell {
        value: CellValue::Text("रु".into()),
        style: StyleId(1),
        ..Cell::default()
    };
    sheet.cells.insert(at("A1"), cell);
    let mut wb = Workbook {
        sheets: vec![sheet],
        styles: vec![Style::default(), accented],
        ..Workbook::default()
    };
    in_facet(&mut wb);
    let bytes = save_new(&wb).unwrap();
    let text = part(&bytes, "/xl/styles.xml");
    assert!(
        text.contains("<name val=\"Trebuchet MS\"/><family val=\"2\"/><scheme val=\"minor\"/>")
    );
    // The color is written as Excel writes it, not as the red, green and
    // blue of the day.
    assert!(
        text.contains("<fgColor theme=\"5\" tint=\"0.7999816888943144\"/>"),
        "{text}"
    );
    let (back, _) = open(&bytes).unwrap();
    assert_eq!(back.design, wb.design);
    let style = &back.styles[back.sheets[0].cells[&at("A1")].style.0 as usize];
    assert_eq!(style.fill_color, wb.styles[1].fill_color);
    assert_eq!(style.font_name.as_deref(), Some("Trebuchet MS"));
}
