//! Structured references to tables. `excel/tables.txt` holds what real Excel
//! made of them.

use crate::common::{Book, NOW, err, n};
use ed_formula::{
    Area, CellAddr, ErrorKind, EvalContext, Expr, TableError, TableInfo, Value, bind_tables,
    delete_table, delete_table_columns, evaluate_array, hide_own_table, parse, rename_table,
    rename_table_column, shift_table_columns, table_to_cells, to_file_formula,
    without_file_prefixes,
};

const COLUMNS: [&str; 6] = ["Item", "Qty", "Unit Price", "A[b]#'@c", "रकम", "Calc"];

fn table(
    name: &str,
    (first_row, last_row): (u32, u32),
    totals: bool,
    columns: &[&str],
) -> TableInfo {
    TableInfo {
        name: name.to_string(),
        area: Area {
            sheet: 0,
            first_row,
            first_col: 1,
            last_row,
            last_col: columns.len() as u32,
        },
        header: true,
        totals,
        columns: columns.iter().map(|c| c.to_string()).collect(),
    }
}

/// B3:G8 with four rows of data and a row of totals.
fn book() -> Book {
    let mut b = Book::new();
    for (i, name) in COLUMNS.iter().enumerate() {
        let value = Value::Text((*name).to_string());
        b.store
            .cells
            .insert(CellAddr::new(0, 2, 1 + i as u32), value);
    }
    for r in 1..=4u32 {
        let row = 2 + r;
        let item = Value::Text(format!("i{r}"));
        b.store.cells.insert(CellAddr::new(0, row, 1), item);
        for c in 0..4 {
            let v = f64::from(r * 10u32.pow(c));
            b.store.cells.insert(CellAddr::new(0, row, 2 + c), n(v));
        }
    }
    b.set("B8", crate::common::t("Total"))
        .set("C8", 10.0)
        .set("D8", 25.0);
    b.store.tables = vec![table("Sales", (2, 7), true, &COLUMNS)];
    b
}

fn bound(b: &Book, text: &str, cell: CellAddr) -> Result<Expr, TableError> {
    let mut expr = parse(text).unwrap_or_else(|e| panic!("{text}: {e}"));
    bind_tables(&mut expr, cell, &b.store)?;
    Ok(expr)
}

/// Excel keeps `#Data`, which says nothing, and the user's spaces.
fn plain(text: &str) -> String {
    text.replace("[ [#Data], [Qty] ]", "[Qty]")
        .replace("[[#Data],[Qty]]", "[Qty]")
        .replace("Sales[#Data]", "Sales[]")
}

#[test]
fn like_excel() {
    let mut cases = 0;
    for line in include_str!("../excel/tables.txt").lines() {
        if line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = line.split('\t').collect();
        let [at, typed, shown, value, file] = parts[..] else {
            panic!("{line}")
        };
        cases += 1;
        let b = book();
        let cell = b.addr(at);
        let expr = parse(typed).ok().map(|mut e| {
            let bound = bind_tables(&mut e, cell, &b.store);
            bound.map(|()| e)
        });
        let Some(Ok(expr)) = expr else {
            assert_eq!(shown, "REJECTED", "{line}");
            continue;
        };
        if matches!(at, "J18" | "K11") {
            // Clear without the marks that Excel asks for.
            continue;
        }
        assert_ne!(shown, "REJECTED", "{line}");

        let mut own = expr.clone();
        if b.store.tables[0].area.contains(cell) {
            hide_own_table(&mut own, "Sales");
        }
        assert_eq!(
            own.to_string(),
            plain(shown).replace("Sales[]", "Sales")[1..],
            "{line}"
        );

        let saved = to_file_formula(&expr, cell, &b.store);
        // `@` is not in the file where the formula takes one value anyway.
        assert_eq!(saved.text, plain(file), "{line}");
        let mut back = parse(file).unwrap();
        without_file_prefixes(&mut back);
        if !typed.contains("=@") {
            assert_eq!(back, expr, "{line}");
        }

        let ctx = EvalContext {
            cell,
            now: NOW,
            date1904: false,
        };
        let got = evaluate_array(&expr, &b.store, &ctx);
        // The sum over Calc in the probe had seen the formulas next to it.
        if at != "K15" {
            let got = match got.get(0, 0).unwrap() {
                Value::Number(x) => format!("n:{x}"),
                Value::Text(s) => format!("s:{s}"),
                Value::Error(k) => k.to_string(),
                other => format!("{other:?}"),
            };
            assert_eq!(got, value, "{line}");
        }
    }
    assert!(cases > 50);
}

#[test]
fn rows_that_are_not_there() {
    let mut b = book();
    b.store.tables[0].totals = false;
    b.store.tables[0].area.last_row = 6;
    assert_eq!(b.eval("Sales[#Totals]"), err(ErrorKind::Ref));
    assert_eq!(b.eval("SUM(Sales[Qty])"), n(10.0));
    b.store.tables[0].header = false;
    b.store.tables[0].area.first_row = 3;
    assert_eq!(b.eval("Sales[[#Headers],[Qty]]"), err(ErrorKind::Ref));
    assert_eq!(b.eval("SUM(Sales[[#All],[Qty]])"), n(10.0));
}

/// Which names need brackets of their own after `@`, measured in Excel.
#[test]
fn brackets_after_the_sign() {
    for name in ["A", "k|l", "1", "2x", "B2", "रकम"] {
        let text = parse(&format!("T[[#This Row],[{name}]]")).unwrap();
        assert_eq!(text.to_string(), format!("T[@{name}]"));
    }
    for name in [
        "a_b", "c.d", "e\\f", "g?h", "i!j", "m~n", "o`p", "q;r", "s%t", "u-v", "w/x", "y\"z", "$q",
        "p{q",
    ] {
        let text = parse(&format!("T[[#This Row],[{name}]]")).unwrap();
        assert_eq!(text.to_string(), format!("T[@[{name}]]"));
    }
}

const FORMULAS: [&str; 6] = [
    "SUM(Sales[Qty])",
    "SUM(Sales[[Qty]:[Note]])",
    "Sales[@Price]",
    "SUM(Sales)",
    "Sales[[#Headers],[Price]]",
    "SUM(Sales[[#All],[Item]:[Qty]])",
];

/// What Excel makes of `FORMULAS` when the table changes.
fn after(change: impl Fn(&mut Expr), want: [&str; 6]) {
    for (text, want) in FORMULAS.iter().zip(want) {
        let mut expr = parse(text).unwrap();
        change(&mut expr);
        assert_eq!(expr.to_string(), want, "{text}");
    }
}

#[test]
fn follows_changes_of_the_table_like_excel() {
    after(
        |e| rename_table_column(e, "sales", "qty", "Amount"),
        [
            "SUM(Sales[Amount])",
            "SUM(Sales[[Amount]:[Note]])",
            "Sales[@Price]",
            "SUM(Sales)",
            "Sales[[#Headers],[Price]]",
            "SUM(Sales[[#All],[Item]:[Amount]])",
        ],
    );
    after(
        |e| rename_table(e, "SALES", "Verkauf"),
        [
            "SUM(Verkauf[Qty])",
            "SUM(Verkauf[[Qty]:[Note]])",
            "Verkauf[@Price]",
            "SUM(Verkauf)",
            "Verkauf[[#Headers],[Price]]",
            "SUM(Verkauf[[#All],[Item]:[Qty]])",
        ],
    );
    after(
        |e| delete_table_columns(e, "Sales", &["Qty".to_string()]),
        [
            "SUM(#REF!)",
            "SUM(#REF!)",
            "Sales[@Price]",
            "SUM(Sales)",
            "Sales[[#Headers],[Price]]",
            "SUM(#REF!)",
        ],
    );
    after(
        |e| delete_table(e, "Sales"),
        [
            "SUM(#REF!)",
            "SUM(#REF!)",
            "#REF!",
            "SUM(#REF!)",
            "#REF!",
            "SUM(#REF!)",
        ],
    );
    let info = table("Sales", (2, 6), false, &["Item", "Qty", "Price", "Note"]);
    after(
        |e| table_to_cells(e, &info, "Sheet1", CellAddr::new(0, 5, 11)),
        [
            "SUM(Sheet1!$C$4:$C$7)",
            "SUM(Sheet1!$C$4:$E$7)",
            "Sheet1!$D6",
            "SUM(Sheet1!$B$4:$E$7)",
            "Sheet1!$D$3",
            "SUM(Sheet1!$B$3:$C$7)",
        ],
    );
    let mut b = Book::new();
    b.store.tables = vec![info];
    for (by, want) in [
        (1, "SUM(Sales[Price])"),
        (2, "SUM(Sales[Note])"),
        (-1, "SUM(Sales[Item])"),
    ] {
        let mut expr = parse(FORMULAS[0]).unwrap();
        shift_table_columns(&mut expr, by, CellAddr::new(0, 3, 11), &b.store);
        assert_eq!(expr.to_string(), want);
    }
}

#[test]
fn recalculates_what_a_change_of_the_table_touches() {
    let mut b = Book::new();
    for r in 0..100u32 {
        b.store
            .cells
            .insert(CellAddr::new(0, r + 1, 1), n(f64::from(r)));
    }
    let old = table("T", (0, 50), false, &["Qty", "Twice"]);
    b.store.tables = vec![old.clone()];
    b.typed("E1", "=SUM(T[Qty])")
        .typed("E2", "=ROWS(T)")
        .typed("E3", "=SUM(B:B)");
    for r in 2..=101 {
        b.typed(&format!("C{r}"), "=T[@Qty]*2");
    }
    b.recalc_all();
    assert_eq!(b.get("E1"), n(1225.0));
    assert_eq!(b.get("C51"), n(98.0));
    assert_eq!(b.get("C52"), err(ErrorKind::Value));

    // A value inside reaches the formulas over the table and its own row.
    assert_eq!(b.set("B11", 1009.0).recalc(&["B11"]).evaluated.len(), 4);

    let new = table("T", (0, 52), false, &["Qty", "Twice"]);
    b.store.tables = vec![new.clone()];
    let mut cells = b.graph.table_changed(Some(&old), Some(&new), &b.store);
    cells.sort();
    assert_eq!(cells, ["E1", "E2", "C52", "C53"].map(|a| b.addr(a)));
    let options = b.options();
    b.graph.recalculate(&mut b.store, &cells, &options);
    assert_eq!(b.get("E1"), n(1225.0 + 1000.0 + 50.0 + 51.0));
    assert_eq!(b.get("E2"), n(52.0));
    assert_eq!(b.get("C53"), n(102.0));
    assert_eq!(b.get("C54"), err(ErrorKind::Value));
    // The new rows count from now on.
    b.set("B53", 1051.0).recalc(&["B53"]);
    assert_eq!(b.get("E1"), n(3326.0));

    // A table that comes and goes.
    b.store.tables.clear();
    let cells = b.graph.table_changed(Some(&new), None, &b.store);
    b.graph.recalculate(&mut b.store, &cells, &options);
    assert_eq!(b.get("E1"), err(ErrorKind::Ref));
    b.store.tables = vec![new.clone()];
    let cells = b.graph.table_changed(None, Some(&new), &b.store);
    b.graph.recalculate(&mut b.store, &cells, &options);
    assert_eq!(b.get("E1"), n(3326.0));
}

#[test]
fn says_what_is_wrong() {
    let b = book();
    let at = |a: &str, text: &str| bound(&b, text, b.addr(a)).unwrap_err().to_string();
    assert_eq!(at("J1", "Nope[Qty]"), "there is no table named Nope");
    assert_eq!(
        at("J1", "Sales[Nope]"),
        "the table Sales has no column Nope"
    );
    assert_eq!(
        at("J1", "[@Qty]"),
        "only a cell inside a table can leave out the table's name"
    );
}
