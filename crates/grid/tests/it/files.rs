//! What the view makes comes back from a file as it was. With `ED_GRID_SAMPLES`
//! naming a folder the file is left there, to be opened in the real Excel.

use ed_grid::{Book, ChartKind, Rect};
use ed_model::sheet::{
    Allowed, Anchor, Bounds, CellRef, Corner, DrawingKind, Look, Message, Relation, Rule, RuleKind,
    Severity, Stop, Validation,
};

fn at(row: u32, col: u32) -> CellRef {
    CellRef { row, col }
}

fn anchor(row: u32, col: u32) -> Anchor {
    let corner = |row, col| Corner {
        cell: at(row, col),
        dx: 9525,
        dy: 19050,
    };
    Anchor::Cells {
        from: corner(row, col),
        to: corner(row + 14, col + 7),
        sized: true,
    }
}

fn everything() -> Book {
    let mut b = Book::new();
    let rows = [
        ["Month", "Sales", "Cost"],
        ["बैशाख", "120", "80"],
        ["जेठ", "150", "95"],
        ["असार", "90", "70"],
        ["साउन", "200", "110"],
    ];
    for (r, row) in rows.iter().enumerate() {
        for (c, text) in row.iter().enumerate() {
            b.enter(0, at(r as u32, c as u32), text).unwrap();
        }
    }
    let table = Rect::spanning(at(0, 0), at(4, 2));
    let sales = Rect::spanning(at(1, 1), at(4, 1));
    let cost = Rect::spanning(at(1, 2), at(4, 2));
    let rule = |r: Rect, kind, fill| Rule {
        ranges: vec![r.into()],
        kind,
        look: Look {
            fill_color: fill,
            ..Look::default()
        },
        stop: false,
    };
    let bar = RuleKind::Bar {
        min: Stop::Auto,
        max: Stop::Auto,
        color: 0x638ec6,
        show_value: true,
    };
    let over = RuleKind::Compare {
        op: Relation::Greater,
        a: "$B$2".into(),
        b: None,
    };
    let rules = vec![rule(sales, bar, None), rule(cost, over, Some(0xffc7ce))];
    b.set_rules(0, rules).unwrap();
    let words = |title: &str, text: &str| {
        Some(Message {
            title: title.into(),
            text: text.into(),
        })
    };
    let list = Validation {
        kind: Allowed::List("\"हो,होइन,Maybe\"".into()),
        allow_blank: true,
        dropdown: true,
        checks: true,
        prompt: words("Answer", "Choose one"),
        ..Validation::default()
    };
    b.set_validation(0, Rect::cell(at(1, 4)), Some(list))
        .unwrap();
    let whole = Validation {
        kind: Allowed::Whole(Bounds {
            op: Relation::Between,
            a: "1".into(),
            b: Some("10".into()),
        }),
        checks: true,
        severity: Severity::Warning,
        error: words("Too much", "From 1 to 10 & no more"),
        ..Validation::default()
    };
    b.set_validation(0, Rect::cell(at(2, 4)), Some(whole))
        .unwrap();
    b.set_note(0, at(4, 1), "Best month\nof the year", "Sita")
        .unwrap();
    b.define_name("Sales", 0, sales).unwrap();
    let kinds = [
        ChartKind::Column,
        ChartKind::Bar,
        ChartKind::Line,
        ChartKind::Pie,
        ChartKind::Scatter,
    ];
    for (i, kind) in kinds.into_iter().enumerate() {
        let place = anchor(7 + 16 * (i as u32 / 2), 8 * (i as u32 % 2));
        b.add_chart(0, table, kind, place).unwrap();
    }
    b
}

#[test]
fn everything_comes_back_from_a_file() {
    let b = everything();
    let bytes = ed_xlsx::save_new(b.workbook()).unwrap();
    if let Ok(dir) = std::env::var("ED_GRID_SAMPLES") {
        std::fs::write(std::path::Path::new(&dir).join("grid.xlsx"), &bytes).unwrap();
    }
    let (wb, _) = ed_xlsx::open(&bytes).unwrap();
    let (old, new) = (b.sheet(0).unwrap(), &wb.sheets[0]);
    assert_eq!(new.rules, old.rules);
    assert_eq!(new.validations, old.validations);
    assert_eq!(new.comments, old.comments);
    assert_eq!(wb.names, b.workbook().names);
    assert_eq!(new.drawings.len(), 5);
    for (new, old) in new.drawings.iter().zip(&old.drawings) {
        assert_eq!((&new.name, new.anchor), (&old.name, old.anchor));
        let (DrawingKind::Chart(new), DrawingKind::Chart(old)) = (&new.kind, &old.kind) else {
            panic!("not a chart");
        };
        assert_eq!(new, old);
    }
}
