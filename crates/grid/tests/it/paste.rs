//! Paste Special. What Excel 16 does was looked up with
//! `Range.PasteSpecial`.

use ed_grid::clip::copy;
use ed_grid::{Book, PasteMath, PasteSpecial, PasteWhat, Rect};
use ed_model::sheet::{
    Allowed, Border, BorderLine, CellRef, CellValue, Look, Relation, Rule, RuleKind, Validation,
};

fn at(row: u32, col: u32) -> CellRef {
    CellRef { row, col }
}

fn rect(top: u32, left: u32, bottom: u32, right: u32) -> Rect {
    Rect::spanning(at(top, left), at(bottom, right))
}

fn special(what: PasteWhat) -> PasteSpecial {
    PasteSpecial {
        what,
        ..PasteSpecial::default()
    }
}

/// Row by row, what was typed into each cell or its formula.
fn texts(b: &Book, r: Rect) -> Vec<String> {
    let mut out = Vec::new();
    for row in r.top..=r.bottom {
        for col in r.left..=r.right {
            out.push(b.edit_text(0, at(row, col)));
        }
    }
    out
}

fn value(b: &Book, row: u32, col: u32) -> CellValue {
    b.value_at(0, at(row, col)).into_owned()
}

/// A1:B2: 2 and चार, the sum of A1 and 10 in red with two decimals, and
/// nothing.
fn book() -> Book {
    let mut b = Book::new();
    b.enter(0, at(0, 0), "2").unwrap();
    b.enter(0, at(0, 1), "चार").unwrap();
    b.enter(0, at(1, 0), "=A1+10").unwrap();
    b.format_range(0, Rect::cell(at(1, 0)), "test", |s| {
        s.font_color = Some(0xFF0000);
        s.number_format = "0.00".into();
    })
    .unwrap();
    b
}

#[test]
fn each_part_comes_alone() {
    let mut b = book();
    let clip = copy(&b, 0, rect(0, 0, 1, 1), false);
    let to = Rect::cell(at(0, 3));
    let look = |b: &Book| {
        let s = b.cell_style(0, at(1, 3));
        (s.font_color, s.number_format.clone())
    };
    let red = Some(0xFF0000);
    let cases = [
        (PasteWhat::Values, "12", (None, "")),
        (PasteWhat::ValuesAndNumbers, "12", (None, "0.00")),
        (PasteWhat::Formulas, "=D1+10", (None, "")),
        (PasteWhat::FormulasAndNumbers, "=D1+10", (None, "0.00")),
        (PasteWhat::Formats, "", (red, "0.00")),
        (PasteWhat::NoBorders, "=D1+10", (red, "0.00")),
    ];
    for (what, text, (color, format)) in cases {
        let area = b.paste_special(0, &clip, to, special(what)).unwrap();
        assert_eq!(area, rect(0, 3, 1, 4));
        assert_eq!(b.edit_text(0, at(1, 3)), text, "{what:?}");
        assert_eq!(look(&b), (color, format.to_owned()), "{what:?}");
        assert!(b.undo());
        assert!(b.cell(0, at(1, 3)).is_none());
    }
}

#[test]
fn numbers_are_calculated_with_those_there() {
    let mut b = book();
    let clip = copy(&b, 0, rect(0, 0, 1, 1), false);
    let to = rect(0, 3, 1, 4);
    for (row, col, text) in [(0, 3, "8"), (0, 4, "5"), (1, 3, "=3*4"), (1, 4, "x")] {
        b.enter(0, at(row, col), text).unwrap();
    }
    let mut math = |what, math| {
        let how = PasteSpecial {
            math,
            ..special(what)
        };
        b.paste_special(0, &clip, to, how).unwrap();
        let out = (texts(&b, to), value(&b, 1, 3));
        assert!(b.undo());
        out
    };
    // Text on either side leaves the cell alone, as in Excel.
    let (cells, result) = math(PasteWhat::All, PasteMath::Add);
    assert_eq!(cells, ["10", "5", "=(3*4)+(D1+10)", "x"]);
    assert_eq!(result, CellValue::Number(32.0));
    let (cells, result) = math(PasteWhat::Values, PasteMath::Divide);
    assert_eq!(cells, ["4", "5", "=(3*4)/12", "x"]);
    assert_eq!(result, CellValue::Number(1.0));
    let (cells, _) = math(PasteWhat::Values, PasteMath::Subtract);
    assert_eq!(cells[0], "6");
    let (cells, _) = math(PasteWhat::Values, PasteMath::Multiply);
    assert_eq!(cells[0], "16");
}

#[test]
fn rows_become_columns_with_their_formulas() {
    let mut b = Book::new();
    for (row, col, text) in [
        (0, 0, "1"),
        (0, 1, "2"),
        (0, 2, "=A1+B1"),
        (1, 0, "=SUM(A1:B1)"),
        (1, 1, "=$A$1*B1"),
    ] {
        b.enter(0, at(row, col), text).unwrap();
    }
    let clip = copy(&b, 0, rect(0, 0, 1, 2), false);
    let how = PasteSpecial {
        transpose: true,
        ..PasteSpecial::default()
    };
    let area = b
        .paste_special(0, &clip, Rect::cell(at(4, 0)), how)
        .unwrap();
    assert_eq!(area, rect(4, 0, 6, 1));
    let expected = ["1", "=SUM(A5:A6)", "2", "=$A$5*A6", "=A5+A6", ""];
    assert_eq!(texts(&b, area), expected);
    assert_eq!(value(&b, 6, 0), CellValue::Number(3.0));
}

#[test]
fn fixed_references_turn_only_inside_the_block() {
    let mut b = Book::new();
    for (row, col, text) in [
        (1, 1, "=$H$20+$B$9+$K$3+H20+$H20+H$20+$C$3"),
        (1, 2, "=B2+B9+$B$2:$C$3"),
        (2, 1, "=SUM($B$2:$B$9)+SUM(B2:B9)+SUM($H$1:$J$4)"),
        (2, 2, "=A1+$A$1"),
    ] {
        b.enter(0, at(row, col), text).unwrap();
    }
    let clip = copy(&b, 0, rect(1, 1, 2, 2), false);
    let how = PasteSpecial {
        transpose: true,
        ..PasteSpecial::default()
    };
    let to = Rect::cell(at(11, 12));
    let area = b.paste_special(0, &clip, to, how).unwrap();
    // What Excel made of them.
    let expected = [
        "=$H$20+$B$9+$K$3+AE18+$H20+H$20+$N$13",
        "=SUM($M$12:$T$12)+SUM(M12:T12)+SUM($H$1:$J$4)",
        "=M12+T12+$M$12:$N$13",
        "=L11+$A$1",
    ];
    assert_eq!(texts(&b, area), expected);
}

#[test]
fn blanks_can_leave_what_is_there() {
    let mut b = book();
    b.enter(0, at(1, 4), "stays").unwrap();
    let clip = copy(&b, 0, rect(0, 0, 1, 1), false);
    let to = Rect::cell(at(0, 3));
    let how = PasteSpecial {
        skip_blanks: true,
        ..PasteSpecial::default()
    };
    b.paste_special(0, &clip, to, how).unwrap();
    assert_eq!(b.edit_text(0, at(1, 4)), "stays");
    b.paste_clip(0, &clip, to).unwrap();
    assert_eq!(b.edit_text(0, at(1, 4)), "");
}

#[test]
fn links_follow_the_cells() {
    let mut b = book();
    let clip = copy(&b, 0, rect(0, 0, 1, 0), false);
    b.paste_link(0, &clip, Rect::cell(at(0, 5))).unwrap();
    assert_eq!(texts(&b, rect(0, 5, 1, 5)), ["=A1", "=A2"]);
    b.enter(0, at(0, 0), "5").unwrap();
    assert_eq!(value(&b, 1, 5), CellValue::Number(15.0));
    // One cell alone is meant for good.
    let clip = copy(&b, 0, Rect::cell(at(0, 0)), false);
    b.paste_link(0, &clip, Rect::cell(at(0, 6))).unwrap();
    assert_eq!(b.edit_text(0, at(0, 6)), "=$A$1");
}

#[test]
fn an_array_is_pasted_as_values() {
    let mut b = Book::new();
    b.enter(0, at(0, 0), "=SEQUENCE(3)*2").unwrap();
    let clip = copy(&b, 0, rect(0, 0, 2, 0), false);
    let area = b
        .paste_special(0, &clip, Rect::cell(at(0, 2)), special(PasteWhat::Values))
        .unwrap();
    assert_eq!(texts(&b, area), ["2", "4", "6"]);
}

fn rule(r: Rect, formula: &str) -> Rule {
    Rule {
        ranges: vec![r.into()],
        kind: RuleKind::Formula(formula.into()),
        look: Look {
            fill_color: Some(0xFFFF00),
            ..Look::default()
        },
        stop: false,
    }
}

#[test]
fn a_paste_brings_merges_rules_and_validation() {
    let mut b = book();
    b.merge(0, rect(2, 0, 2, 1), ed_grid::Merge::One).unwrap();
    b.add_rule(0, rule(rect(0, 0, 3, 1), "A1>3")).unwrap();
    let list = Validation {
        kind: Allowed::Whole(ed_model::sheet::Bounds {
            op: Relation::Greater,
            a: "A1".into(),
            b: None,
        }),
        checks: true,
        ..Validation::default()
    };
    b.set_validation(0, rect(1, 1, 1, 1), Some(list)).unwrap();
    let clip = copy(&b, 0, rect(0, 0, 2, 1), false);
    // Twice, side by side.
    b.paste_clip(0, &clip, rect(0, 3, 2, 6)).unwrap();
    let s = b.sheet(0).unwrap();
    let merges = [rect(2, 0, 2, 1), rect(2, 3, 2, 4), rect(2, 5, 2, 6)];
    assert_eq!(s.merges, merges.map(Into::into));
    // Still one rule, for two ranges, and not one more with every paste.
    assert_eq!(s.rules.len(), 1);
    assert_eq!(
        s.rules[0].ranges,
        [rect(0, 0, 3, 1).into(), rect(0, 3, 2, 6).into()]
    );
    assert_eq!(s.rules[0].kind, RuleKind::Formula("A1>3".into()));
    // The cell above on the left was pasted too: it holds 2.
    assert!(b.refused_by(0, at(1, 6), "1").is_some());
    assert!(b.refused_by(0, at(1, 6), "3").is_none());
    b.enter(0, at(0, 5), "7").unwrap();
    assert!(b.refused_by(0, at(1, 6), "7").is_some());
    assert!(b.refused_by(0, at(1, 6), "8").is_none());
    assert!(b.undo() && b.undo());
    assert_eq!(b.sheet(0).unwrap().merges.len(), 1);

    // Cut cells take all of it along.
    let clip = copy(&b, 0, rect(0, 0, 2, 1), true);
    b.paste_clip(0, &clip, Rect::cell(at(5, 3))).unwrap();
    let s = b.sheet(0).unwrap();
    assert_eq!(s.merges, [rect(7, 3, 7, 4).into()]);
    assert_eq!(s.validations[0].ranges, [rect(6, 4, 6, 4).into()]);
    assert_eq!(s.rules.len(), 1);
    assert_eq!(
        s.rules[0].ranges,
        [rect(3, 0, 3, 1).into(), rect(5, 3, 7, 4).into()]
    );
    assert!(b.undo());
    assert_eq!(b.sheet(0).unwrap().merges, [rect(2, 0, 2, 1).into()]);
}

#[test]
fn merged_cells_are_never_cut_through() {
    let mut b = book();
    b.merge(0, rect(5, 0, 6, 1), ed_grid::Merge::One).unwrap();
    let clip = copy(&b, 0, rect(0, 0, 1, 1), false);
    let before = b.sheet(0).unwrap().clone();
    assert!(b.paste_clip(0, &clip, Rect::cell(at(4, 0))).is_err());
    assert_eq!(*b.sheet(0).unwrap(), before);
    // One cell goes into the merged ones.
    let clip = copy(&b, 0, Rect::cell(at(0, 0)), false);
    b.paste_clip(0, &clip, rect(5, 0, 6, 1)).unwrap();
    let s = b.sheet(0).unwrap();
    assert_eq!(s.merges.len(), 1);
    assert_eq!(b.edit_text(0, at(5, 0)), "2");
    assert!(b.cell(0, at(6, 1)).is_none());
}

#[test]
fn widths_come_alone_or_with_whole_columns() {
    let mut b = book();
    b.set_col_width(0, 0, Some(20.0)).unwrap();
    let clip = copy(&b, 0, rect(0, 0, 1, 1), false);
    b.paste_special(0, &clip, Rect::cell(at(0, 3)), special(PasteWhat::Widths))
        .unwrap();
    let widths = |b: &Book| b.sheet(0).unwrap().col_widths.clone();
    assert_eq!(widths(&b), [(0, 20.0), (3, 20.0)].into());
    assert_eq!(texts(&b, rect(0, 3, 1, 4)).concat(), "");
    b.paste_clip(0, &clip, Rect::cell(at(0, 6))).unwrap();
    assert_eq!(widths(&b).len(), 2);
}

#[test]
fn borders_can_stay_behind() {
    let mut b = book();
    let line = Border {
        line: BorderLine::Thin,
        color: None,
    };
    b.set_borders(0, rect(0, 0, 0, 0), ed_grid::BorderEdges::All, Some(line))
        .unwrap();
    let clip = copy(&b, 0, Rect::cell(at(0, 0)), false);
    let to = Rect::cell(at(0, 3));
    b.paste_special(0, &clip, to, special(PasteWhat::NoBorders))
        .unwrap();
    assert_eq!(b.cell_style(0, at(0, 3)).borders.left, None);
    b.paste_clip(0, &clip, to).unwrap();
    assert_eq!(b.cell_style(0, at(0, 3)).borders.left, Some(line));
}
