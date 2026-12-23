//! Underlines, small letters and lines across cells.

use ed_model::history::Document;
use ed_model::sheet::{Diagonal, Script, UnderlineKind};

use super::*;

#[test]
fn lines_and_scripts_are_written_and_read_back() {
    let mut wb = Workbook::default();
    wb.apply(&SheetOp::add_sheet(0, "Sheet1")).unwrap();
    let base = Style {
        number_format: "General".into(),
        font_name: Some("Calibri".into()),
        font_size: Some(11.0),
        ..Style::default()
    };
    let hair = Border {
        line: BorderLine::Hair,
        color: Some(0xFF0000),
    };
    let across = |up, down| Borders {
        diagonal: Some(Diagonal {
            border: hair,
            up,
            down,
        }),
        ..Borders::default()
    };
    let under = |underline_kind| Style {
        underline: true,
        underline_kind,
        ..base.clone()
    };
    let looks = [
        base.clone(),
        under(UnderlineKind::Single),
        under(UnderlineKind::Double),
        under(UnderlineKind::Accounting),
        under(UnderlineKind::DoubleAccounting),
        Style {
            script: Script::Super,
            borders: across(true, false),
            ..base.clone()
        },
        Style {
            script: Script::Sub,
            borders: across(true, true),
            ..base.clone()
        },
    ];
    wb.styles = looks.to_vec();
    for i in 0..looks.len() as u32 {
        let cell = Cell {
            value: CellValue::Number(1.0),
            style: StyleId(i),
            ..Cell::default()
        };
        let at = CellRef { row: i, col: 0 };
        wb.sheets[0].cells.insert(at, cell);
    }
    let bytes = save_new(&wb).unwrap();
    let styles = part_text(&bytes, "/xl/styles.xml");
    for wanted in [
        "<u val=\"double\"/>",
        "<u val=\"doubleAccounting\"/>",
        "<vertAlign val=\"superscript\"/>",
        "<border diagonalUp=\"1\"><left/><right/><top/><bottom/><diagonal style=\"hair\"><color rgb=\"FFFF0000\"/></diagonal></border>",
        "<border diagonalUp=\"1\" diagonalDown=\"1\">",
    ] {
        assert!(styles.contains(wanted), "{wanted} in {styles}");
    }
    let (mut back, file) = open(&bytes).unwrap();
    let of = |wb: &Workbook, row: u32| {
        let cell = &wb.sheets[0].cells[&CellRef { row, col: 0 }];
        Style {
            cell_style: None,
            ..wb.styles[cell.style.0 as usize].clone()
        }
    };
    for (i, look) in looks.iter().enumerate() {
        assert_eq!(of(&back, i as u32), *look, "row {i}");
    }
    assert_eq!(parts(&file.save(&back).unwrap()), parts(&bytes));

    // Taken away again.
    let last = CellRef { row: 6, col: 0 };
    let id = back.sheets[0].cells[&last].style.0 as usize;
    let plain = Style {
        script: Script::Normal,
        borders: Borders::default(),
        ..back.styles[id].clone()
    };
    back.styles.push(plain);
    let new = StyleId(back.styles.len() as u32 - 1);
    back.sheets[0].cells.get_mut(&last).unwrap().style = new;
    let (again, _) = open(&file.save(&back).unwrap()).unwrap();
    assert_eq!(of(&again, 6), looks[0]);
}
