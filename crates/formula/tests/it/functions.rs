//! Function results. Most cases are the examples in Microsoft's function
//! reference pages; the rest are long-known Excel behaviour.

// 3.14159 is Microsoft's ROUNDUP and ROUNDDOWN example, not an approximation of pi.
#![allow(clippy::approx_constant)]

use crate::common::*;
use ed_formula::{ErrorKind, Value};

fn nums(xs: &[f64]) -> Vec<Value> {
    xs.iter().map(|x| n(*x)).collect()
}

fn texts(xs: &[&str]) -> Vec<Value> {
    xs.iter().map(|x| t(x)).collect()
}

#[test]
fn aggregates() {
    let mut b = Book::new();
    b.column("A2", &nums(&[10.0, 7.0, 9.0, 27.0, 2.0]));
    assert_eq!(b.eval("=AVERAGE(A2:A6)"), n(11.0));
    assert_eq!(b.eval("=AVERAGE(A2:A6, 5)"), n(10.0));
    assert_eq!(b.eval("=MAX(A2:A6)"), n(27.0));
    assert_eq!(b.eval("=MAX(A2:A6, 30)"), n(30.0));
    assert_eq!(b.eval("=MIN(A2:A6)"), n(2.0));
    assert_eq!(b.eval("=MIN(A2:A6, 0)"), n(0.0));
    assert_eq!(b.eval("=MAX(Z1:Z5)"), n(0.0));
    assert_eq!(b.eval("=AVERAGE(Z1:Z5)"), err(ErrorKind::Div0));

    let mut b = Book::new();
    b.column("A2", &nums(&[5.0, 15.0, 30.0]));
    assert_eq!(b.eval("=PRODUCT(A2:A4)"), n(2250.0));
    assert_eq!(b.eval("=PRODUCT(A2:A4, 2)"), n(4500.0));

    let mut b = Book::new();
    b.column("A2", &nums(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]));
    assert_eq!(b.eval("=MEDIAN(A2:A6)"), n(3.0));
    assert_eq!(b.eval("=MEDIAN(A2:A7)"), n(3.5));

    let mut b = Book::new();
    b.set("A1", 1.0).set("A2", ErrorKind::NA);
    assert_eq!(b.eval("=SUM(A1:A2)"), err(ErrorKind::NA));
}

#[test]
fn counting() {
    // COUNT example: "Sales", 12/8/2008, blank, 19, 22.24, TRUE, #DIV/0!
    let mut b = Book::new();
    b.column(
        "A2",
        &[
            t("Sales"),
            n(39790.0),
            Value::Blank,
            n(19.0),
            n(22.24),
            Value::Bool(true),
            err(ErrorKind::Div0),
        ],
    );
    assert_eq!(b.eval("=COUNT(A2:A8)"), n(3.0));
    assert_eq!(b.eval("=COUNT(A5:A8)"), n(2.0));
    assert_eq!(b.eval("=COUNT(A2:A8,2)"), n(4.0));
    assert_eq!(b.eval("=COUNTA(A2:A8)"), n(6.0));
    assert_eq!(b.eval("=COUNT(\"1\", TRUE, \"x\")"), n(2.0));
    b.set("B1", "");
    assert_eq!(b.eval("=COUNTBLANK(A2:B8)"), n(8.0));
    assert_eq!(b.eval("=COUNTBLANK(C:C)"), n(1_048_576.0));
}

#[test]
fn spread_and_ranking() {
    let mut b = Book::new();
    b.column(
        "A2",
        &nums(&[
            1345.0, 1301.0, 1368.0, 1322.0, 1310.0, 1370.0, 1318.0, 1350.0, 1303.0, 1299.0,
        ]),
    );
    assert_close(b.eval("=STDEV.S(A2:A11)"), 27.46391572, 1e-8);
    assert_close(b.eval("=VAR.S(A2:A11)"), 754.2666667, 1e-7);
    assert_eq!(b.eval("=STDEV.S(1)"), err(ErrorKind::Div0));

    let mut b = Book::new();
    b.column("A2", &nums(&[3.0, 5.0, 3.0, 5.0, 4.0]));
    b.column("B2", &nums(&[4.0, 2.0, 4.0, 6.0, 7.0]));
    assert_eq!(b.eval("=LARGE(A2:B6,3)"), n(5.0));
    assert_eq!(b.eval("=LARGE(A2:B6,7)"), n(4.0));

    let mut b = Book::new();
    b.column("A2", &nums(&[3.0, 4.0, 5.0, 2.0, 3.0, 4.0, 6.0, 4.0, 7.0]));
    b.column(
        "B2",
        &nums(&[1.0, 4.0, 8.0, 3.0, 7.0, 12.0, 54.0, 8.0, 23.0]),
    );
    assert_eq!(b.eval("=SMALL(A2:A10,4)"), n(4.0));
    assert_eq!(b.eval("=SMALL(B2:B10,2)"), n(3.0));
    assert_eq!(b.eval("=SMALL(B2:B10,10)"), err(ErrorKind::Num));

    let mut b = Book::new();
    b.column("A2", &nums(&[7.0, 3.5, 3.5, 1.0, 2.0]));
    assert_eq!(b.eval("=RANK.EQ(A2,A2:A6,1)"), n(5.0));
    assert_eq!(b.eval("=RANK.EQ(A6,A2:A6)"), n(4.0));
    assert_eq!(b.eval("=RANK.EQ(A3,A2:A6,1)"), n(3.0));
    assert_eq!(b.eval("=_xlfn.RANK.EQ(9,A2:A6)"), err(ErrorKind::NA));
}

#[test]
fn rounding() {
    for (f, want) in [
        ("=ROUND(2.15, 1)", 2.2),
        ("=ROUND(2.149, 1)", 2.1),
        ("=ROUND(-1.475, 2)", -1.48),
        ("=ROUND(21.5, -1)", 20.0),
        ("=ROUND(626.3,-3)", 1000.0),
        ("=ROUND(1.98,-1)", 0.0),
        ("=ROUND(-50.55,-2)", -100.0),
        ("=ROUNDUP(3.2,0)", 4.0),
        ("=ROUNDUP(76.9,0)", 77.0),
        ("=ROUNDUP(3.14159, 3)", 3.142),
        ("=ROUNDUP(-3.14159, 1)", -3.2),
        ("=ROUNDUP(31415.92654, -2)", 31500.0),
        ("=ROUNDDOWN(3.2, 0)", 3.0),
        ("=ROUNDDOWN(76.9,0)", 76.0),
        ("=ROUNDDOWN(3.14159, 3)", 3.141),
        ("=ROUNDDOWN(-3.14159, 1)", -3.1),
        ("=ROUNDDOWN(31415.92654, -2)", 31400.0),
        ("=INT(8.9)", 8.0),
        ("=INT(-8.9)", -9.0),
        ("=MOD(3, 2)", 1.0),
        ("=MOD(-3, 2)", 1.0),
        ("=MOD(3, -2)", -1.0),
        ("=MOD(-3, -2)", -1.0),
        ("=ABS(-2)", 2.0),
        ("=SQRT(16)", 4.0),
        ("=SQRT(ABS(-16))", 4.0),
        ("=POWER(5,2)", 25.0),
        ("=SIGN(10)", 1.0),
        ("=SIGN(4-4)", 0.0),
        ("=SIGN(-0.00001)", -1.0),
    ] {
        assert_eq!(ev(f), n(want), "{f}");
    }
    assert_eq!(ev("=SQRT(-16)"), err(ErrorKind::Num));
    assert_eq!(ev("=MOD(3, 0)"), err(ErrorKind::Div0));
    assert_close(ev("=POWER(98.6,3.2)"), 2401077.222, 1e-3);
    assert_close(ev("=POWER(4,5/4)"), 5.656854249, 1e-9);
}

#[test]
fn logical() {
    assert_eq!(ev("=AND(TRUE, TRUE)"), Value::Bool(true));
    assert_eq!(ev("=AND(TRUE, FALSE)"), Value::Bool(false));
    assert_eq!(ev("=AND(2+2=4, 2+3=5)"), Value::Bool(true));
    assert_eq!(ev("=OR(1+1=1,2+2=5)"), Value::Bool(false));
    assert_eq!(ev("=OR(TRUE,FALSE,TRUE)"), Value::Bool(true));
    assert_eq!(ev("=NOT(FALSE)"), Value::Bool(true));
    assert_eq!(ev("=NOT(1+1=2)"), Value::Bool(false));
    assert_eq!(
        ev("=AND(Z1:Z3)"),
        err(ErrorKind::Value),
        "no logical values"
    );
    assert_eq!(ev("=IF(TRUE,,1)"), n(0.0));
    assert_eq!(ev("=IF(FALSE,1)"), Value::Bool(false));
    assert_eq!(ev("=IF(\"x\",1,2)"), err(ErrorKind::Value));
    // Only the chosen branch runs, so the error in the other is not seen.
    assert_eq!(ev("=IF(TRUE,1,1/0)"), n(1.0));
    assert_eq!(ev("=IF(FALSE,1/0,2)"), n(2.0));

    let mut b = Book::new();
    b.set("A2", 93.0);
    assert_eq!(
        b.eval("=IFS(A2>89,\"A\",A2>79,\"B\",A2>69,\"C\",A2>59,\"D\",TRUE,\"F\")"),
        t("A")
    );
    assert_eq!(ev("=IFS(1>2,1)"), err(ErrorKind::NA));

    let mut b = Book::new();
    b.column("A2", &nums(&[210.0, 55.0]));
    b.column("B2", &nums(&[35.0, 0.0]));
    assert_eq!(b.eval("=IFERROR(A2/B2, \"Error in calculation\")"), n(6.0));
    assert_eq!(
        b.eval("=IFERROR(A3/B3, \"Error in calculation\")"),
        t("Error in calculation")
    );
    assert_eq!(ev("=IFNA(#N/A,\"Not found\")"), t("Not found"));
    assert_eq!(ev("=IFNA(1/0,\"Not found\")"), err(ErrorKind::Div0));

    let s = "1,\"Sunday\",2,\"Monday\",3,\"Tuesday\"";
    assert_eq!(ev(&format!("=SWITCH(2,{s},\"No match\")")), t("Monday"));
    assert_eq!(ev(&format!("=SWITCH(99,{s},\"No match\")")), t("No match"));
    assert_eq!(ev(&format!("=SWITCH(99,{s})")), err(ErrorKind::NA));
}

#[test]
fn conditional_aggregates() {
    let mut b = Book::new();
    b.column("A2", &nums(&[100000.0, 200000.0, 300000.0, 400000.0]));
    b.column("B2", &nums(&[7000.0, 14000.0, 21000.0, 28000.0]));
    assert_eq!(b.eval("=SUMIF(A2:A5,\">160000\",B2:B5)"), n(63000.0));
    assert_eq!(b.eval("=SUMIF(A2:A5,\">160000\")"), n(900000.0));
    assert_eq!(b.eval("=SUMIF(A2:A5,300000,B2:B5)"), n(21000.0));
    assert_eq!(b.eval("=AVERAGEIF(B2:B5,\"<23000\")"), n(14000.0));
    assert_eq!(b.eval("=AVERAGEIF(A2:A5,\"<250000\")"), n(150000.0));
    assert_eq!(b.eval("=AVERAGEIF(A2:A5,\"<95000\")"), err(ErrorKind::Div0));
    assert_eq!(b.eval("=AVERAGEIF(A2:A5,\">250000\",B2:B5)"), n(24500.0));
    // A sum range of another size is resized from its top-left cell.
    assert_eq!(b.eval("=SUMIF(A2:A5,\">160000\",B2)"), n(63000.0));

    let mut b = Book::new();
    b.column("A2", &texts(&["apples", "oranges", "peaches", "apples"]));
    b.column("B2", &nums(&[32.0, 54.0, 75.0, 86.0]));
    assert_eq!(b.eval("=COUNTIF(A2:A5,\"apples\")"), n(2.0));
    assert_eq!(b.eval("=COUNTIF(A2:A5,A4)"), n(1.0));
    assert_eq!(b.eval("=COUNTIF(B2:B5,\">55\")"), n(2.0));
    assert_eq!(b.eval("=COUNTIF(B2:B5,\"<>\"&B4)"), n(3.0));
    assert_eq!(b.eval("=COUNTIF(A2:A5,\"*es\")"), n(4.0));
    assert_eq!(b.eval("=COUNTIF(A2:A5,\"?????es\")"), n(2.0));
    assert_eq!(b.eval("=COUNTIF(A2:A5,\"*\")"), n(4.0));
    assert_eq!(b.eval("=COUNTIF(A2:A5,\"<>\"&\"*es\")"), n(0.0));
    assert_eq!(b.eval("=COUNTIF(A2:A10,\"\")"), n(5.0));
    assert_eq!(b.eval("=COUNTIF(A:A,\"<>\")"), n(4.0));

    let mut b = Book::new();
    b.column("A2", &nums(&[5.0, 4.0, 15.0, 3.0, 22.0, 12.0, 10.0, 33.0]));
    b.column(
        "B2",
        &texts(&[
            "Apples",
            "Apples",
            "Artichokes",
            "Artichokes",
            "Bananas",
            "Bananas",
            "Carrots",
            "Carrots",
        ]),
    );
    b.column(
        "C2",
        &texts(&[
            "Tom", "Sarah", "Tom", "Sarah", "Tom", "Sarah", "Tom", "Sarah",
        ]),
    );
    assert_eq!(
        b.eval("=SUMIFS(A2:A9, B2:B9, \"=A*\", C2:C9, \"Tom\")"),
        n(20.0)
    );
    assert_eq!(
        b.eval("=SUMIFS(A2:A9, B2:B9, \"<>Bananas\", C2:C9, \"Tom\")"),
        n(30.0)
    );
    assert_eq!(b.eval("=COUNTIFS(B2:B9,\"a*\",C2:C9,\"sarah\")"), n(2.0));
    assert_eq!(
        b.eval("=SUMIFS(A2:A9, B2:B8, \"Apples\")"),
        err(ErrorKind::Value)
    );
}

#[test]
fn lookups() {
    // VLOOKUP example: density, viscosity, temperature.
    let mut b = Book::new();
    b.column(
        "A2",
        &nums(&[0.457, 0.525, 0.606, 0.675, 0.746, 0.835, 0.946, 1.09, 1.29]),
    );
    b.column(
        "B2",
        &nums(&[3.55, 3.25, 2.93, 2.75, 2.57, 2.38, 2.17, 1.95, 1.71]),
    );
    b.column(
        "C2",
        &nums(&[500.0, 400.0, 300.0, 250.0, 200.0, 150.0, 100.0, 50.0, 0.0]),
    );
    assert_eq!(b.eval("=VLOOKUP(1,A2:C10,2)"), n(2.17));
    assert_eq!(b.eval("=VLOOKUP(1,A2:C10,3,TRUE)"), n(100.0));
    assert_eq!(b.eval("=VLOOKUP(0.7,A2:C10,3,FALSE)"), err(ErrorKind::NA));
    assert_eq!(b.eval("=VLOOKUP(0.1,A2:C10,2,TRUE)"), err(ErrorKind::NA));
    assert_eq!(b.eval("=VLOOKUP(2,A2:C10,2,TRUE)"), n(1.71));
    assert_eq!(
        b.eval("=VLOOKUP(0.746,A:C,3,)"),
        n(200.0),
        "an empty 4th argument is FALSE"
    );
    assert_eq!(b.eval("=VLOOKUP(1,A2:C10,4)"), err(ErrorKind::Ref));
    assert_eq!(b.eval("=VLOOKUP(1,A2:C10,0)"), err(ErrorKind::Value));

    // HLOOKUP example: axles, bearings, bolts.
    let mut b = Book::new();
    b.set("A1", "Axles")
        .set("B1", "Bearings")
        .set("C1", "Bolts");
    b.set("A2", 4.0).set("B2", 4.0).set("C2", 9.0);
    b.set("A3", 5.0).set("B3", 7.0).set("C3", 10.0);
    b.set("A4", 6.0).set("B4", 8.0).set("C4", 11.0);
    assert_eq!(b.eval("=HLOOKUP(\"Axles\",A1:C4,2,TRUE)"), n(4.0));
    assert_eq!(b.eval("=HLOOKUP(\"Bearings\",A1:C4,3,FALSE)"), n(7.0));
    assert_eq!(b.eval("=HLOOKUP(\"B\",A1:C4,3,TRUE)"), n(5.0));
    assert_eq!(b.eval("=HLOOKUP(\"Bolts\",A1:C4,4)"), n(11.0));

    // MATCH example.
    let mut b = Book::new();
    b.column("B2", &nums(&[25.0, 38.0, 40.0, 41.0]));
    assert_eq!(b.eval("=MATCH(39,B2:B5,1)"), n(2.0));
    assert_eq!(b.eval("=MATCH(41,B2:B5,0)"), n(4.0));
    assert_eq!(b.eval("=MATCH(40,B2:B5,-1)"), err(ErrorKind::NA));

    // INDEX example.
    let mut b = Book::new();
    b.set("A2", "Apples").set("B2", "Lemons");
    b.set("A3", "Bananas").set("B3", "Pears");
    assert_eq!(b.eval("=INDEX(A2:B3,2,2)"), t("Pears"));
    assert_eq!(b.eval("=INDEX(A2:B3,2,1)"), t("Bananas"));
    assert_eq!(b.eval("=INDEX(A2:B3,3,1)"), err(ErrorKind::Ref));
    assert_eq!(
        b.eval("=INDEX(A2:B2,2)"),
        t("Lemons"),
        "one row: the number picks a column"
    );
    assert_eq!(b.eval("=COUNTA(INDEX(A2:B3,0,2))"), n(2.0));
    assert_eq!(b.eval("=MATCH(\"ban*\",A2:A3,0)"), n(2.0));
    assert_eq!(b.eval("=VLOOKUP(\"BANANAS\",A2:B3,2,FALSE)"), t("Pears"));
}

#[test]
fn xlookup() {
    let mut b = Book::new();
    b.column("A2", &texts(&["China", "India", "Nepal", "Brazil"]));
    b.column("B2", &texts(&["+86", "+91", "+977", "+55"]));
    b.column("C2", &nums(&[0.0, 9701.0, 39476.0, 84201.0]));
    b.column("D2", &nums(&[0.10, 0.22, 0.24, 0.32]));
    assert_eq!(b.eval("=XLOOKUP(\"Nepal\",A2:A5,B2:B5)"), t("+977"));
    assert_eq!(b.eval("=_xlfn.XLOOKUP(\"nepal\",A2:A5,B2:B5)"), t("+977"));
    assert_eq!(b.eval("=XLOOKUP(\"Peru\",A2:A5,B2:B5)"), err(ErrorKind::NA));
    assert_eq!(b.eval("=XLOOKUP(\"Peru\",A2:A5,B2:B5,\"none\")"), t("none"));
    assert_eq!(
        b.eval("=XLOOKUP(46523,C2:C5,D2:D5,0,-1)"),
        n(0.24),
        "next smaller"
    );
    assert_eq!(
        b.eval("=XLOOKUP(46523,C2:C5,D2:D5,0,1)"),
        n(0.32),
        "next larger"
    );
    assert_eq!(
        b.eval("=XLOOKUP(\"N*\",A2:A5,B2:B5,,2)"),
        t("+977"),
        "wildcards"
    );
    assert_eq!(b.eval("=XLOOKUP(\"N*\",A2:A5,B2:B5)"), err(ErrorKind::NA));
    // Returns the matching row of a two-column result range.
    assert_close(
        b.eval("=SUM(XLOOKUP(\"India\",A2:A5,C2:D5))"),
        9701.22,
        1e-9,
    );
    b.set("A6", "India").set("B6", "dup");
    assert_eq!(
        b.eval("=XLOOKUP(\"India\",A2:A6,B2:B6,,0,-1)"),
        t("dup"),
        "last to first"
    );
}

#[test]
fn text_functions() {
    for (f, want) in [
        ("=LEFT(\"Sale Price\",4)", "Sale"),
        ("=LEFT(\"Sweden\")", "S"),
        ("=RIGHT(\"Sale Price\",5)", "Price"),
        ("=RIGHT(\"Stock Number\")", "r"),
        ("=MID(\"Fluid Flow\",1,5)", "Fluid"),
        ("=MID(\"Fluid Flow\",7,20)", "Flow"),
        ("=MID(\"Fluid Flow\",20,5)", ""),
        (
            "=TRIM(\" First Quarter Earnings \")",
            "First Quarter Earnings",
        ),
        ("=TRIM(\"  a   b  \")", "a b"),
        ("=UPPER(\"total\")", "TOTAL"),
        ("=LOWER(\"E. E. Cummings\")", "e. e. cummings"),
        ("=PROPER(\"this is a TITLE\")", "This Is A Title"),
        ("=PROPER(\"2-way street\")", "2-Way Street"),
        ("=PROPER(\"76BudGet\")", "76Budget"),
        ("=CONCAT(\"The\",\" \",\"sun\")", "The sun"),
        (
            "=TEXTJOIN(\" \",TRUE, \"The\", \"sun\", \"will\", \"come\", \"up\", \"tomorrow.\")",
            "The sun will come up tomorrow.",
        ),
        ("=TEXTJOIN(\",\",FALSE,\"a\",\"\",\"b\")", "a,,b"),
        ("=TEXTJOIN(\",\",TRUE,\"a\",\"\",\"b\")", "a,b"),
        (
            "=SUBSTITUTE(\"Sales Data\", \"Sales\", \"Cost\")",
            "Cost Data",
        ),
        (
            "=SUBSTITUTE(\"Quarter 1, 2008\", \"1\", \"2\", 1)",
            "Quarter 2, 2008",
        ),
        (
            "=SUBSTITUTE(\"Quarter 1, 2011\", \"1\", \"2\", 3)",
            "Quarter 1, 2012",
        ),
        ("=LEFT(12345,2)", "12"),
    ] {
        assert_eq!(ev(f), t(want), "{f}");
    }
    for (f, want) in [
        ("=LEN(\"Phoenix, AZ\")", 11.0),
        ("=LEN(\"\")", 0.0),
        ("=LEN(\"     One   \")", 11.0),
        ("=FIND(\"M\",\"Miriam McGovern\")", 1.0),
        ("=FIND(\"m\",\"Miriam McGovern\")", 6.0),
        ("=FIND(\"M\",\"Miriam McGovern\",3)", 8.0),
        ("=SEARCH(\"e\",\"Statements\",6)", 7.0),
        ("=SEARCH(\"margin\",\"Profit Margin\")", 8.0),
        ("=SEARCH(\"m?r\",\"Profit Margin\")", 8.0),
        ("=SEARCH(\"~*\",\"a*b\")", 2.0),
        ("=VALUE(\"$1,000\")", 1000.0),
        ("=FIND(\"\",\"abc\")", 1.0),
    ] {
        assert_eq!(ev(f), n(want), "{f}");
    }
    assert_close(ev("=VALUE(\"16:48:00\")-VALUE(\"12:00:00\")"), 0.2, 1e-12);
    assert_eq!(ev("=FIND(\"z\",\"abc\")"), err(ErrorKind::Value));
    assert_eq!(ev("=MID(\"abc\",0,1)"), err(ErrorKind::Value));
    assert_eq!(ev("=LEFT(\"abc\",-1)"), err(ErrorKind::Value));
    assert_eq!(
        ev("=SUBSTITUTE(\"abc\",\"b\",\"x\",0)"),
        err(ErrorKind::Value)
    );
    assert_eq!(ev("=VALUE(TRUE)"), err(ErrorKind::Value));
}

#[test]
fn text_counts_utf16_units() {
    assert_eq!(ev("=LEN(\"नमस्ते\")"), n(6.0));
    assert_eq!(ev("=LEFT(\"नमस्ते\",2)"), t("नम"));
    assert_eq!(ev("=MID(\"नमस्ते\",3,2)"), t("स्"));
    assert_eq!(ev("=UPPER(\"नमस्ते abc\")"), t("नमस्ते ABC"));
    assert_eq!(ev("=FIND(\"ते\",\"नमस्ते\")"), n(5.0));
    // An emoji outside the BMP is two UTF-16 units; cuts never split it.
    assert_eq!(ev("=LEN(\"a😀b\")"), n(4.0));
    assert_eq!(ev("=LEFT(\"😀a\",1)"), t(""));
    assert_eq!(ev("=LEFT(\"😀a\",2)"), t("😀"));
    assert_eq!(ev("=RIGHT(\"a😀\",1)"), t(""));
    assert_eq!(ev("=MID(\"a😀b\",2,2)"), t("😀"));
    assert_eq!(ev("=MID(\"a😀b\",3,2)"), t("b"));
    assert_eq!(ev("=FIND(\"b\",\"a😀b\")"), n(4.0));
    assert_eq!(ev("=SEARCH(\"B\",\"a😀b\")"), n(4.0));
}

/// Longer names of sheets are an error in Excel 2016 too.
#[test]
fn address_takes_sheets_of_255_letters() {
    let length = |n: u32| ev(&format!("=LEN(ADDRESS(1,1,1,1,REPT(\"क\",{n})))"));
    assert_eq!((length(10), length(253)), (n(15.0), n(258.0)));
    assert_eq!(length(256), err(ErrorKind::Value));
    assert_eq!(length(32_766), err(ErrorKind::Value));
}

#[test]
fn information() {
    let mut b = Book::new();
    b.set("A1", "")
        .set("A2", 1.0)
        .set("A3", "x")
        .set("A4", ErrorKind::Ref);
    assert_eq!(
        b.eval("=ISBLANK(A1)"),
        Value::Bool(false),
        "empty text is not blank"
    );
    assert_eq!(b.eval("=ISBLANK(A9)"), Value::Bool(true));
    assert_eq!(b.eval("=ISNUMBER(A2)"), Value::Bool(true));
    assert_eq!(b.eval("=ISNUMBER(\"1\")"), Value::Bool(false));
    assert_eq!(b.eval("=ISTEXT(A3)"), Value::Bool(true));
    assert_eq!(b.eval("=ISERROR(A4)"), Value::Bool(true));
    assert_eq!(b.eval("=ISERROR(A2)"), Value::Bool(false));
}

#[test]
fn subtotal_leaves_out_hidden_rows_from_101_on() {
    let mut b = Book::new();
    b.column("A1", &nums(&[120.0, 10.0, 150.0, 23.0]));
    b.store.hidden_rows = vec![1];
    assert_eq!(b.eval("=SUBTOTAL(9,A1:A4)"), n(303.0));
    assert_eq!(b.eval("=SUBTOTAL(109,A1:A4)"), n(293.0));
    assert_eq!(b.eval("=SUBTOTAL(102,A1:A4)"), n(3.0));
}

#[test]
fn sumproduct_evaluates_if_for_each_cell() {
    let mut b = Book::new();
    b.column("A1", &texts(&["x", "y", "x"]));
    b.column("B1", &nums(&[1.0, 10.0, 100.0]));
    assert_eq!(b.eval("=SUMPRODUCT(IF(A1:A3=\"x\",B1:B3,0))"), n(101.0));
    assert_eq!(b.eval("=SUMPRODUCT(IF(A1:A3=\"x\",B1:B3))"), n(101.0));
}

/// A small file must not be able to keep the program busy for minutes.
#[test]
fn hostile_formulas_end_soon() {
    let mut b = Book::new();
    b.set("A1", 1.0).set("A1048576", 1.0);
    b.set("XFD1", 1.0);
    let start = std::time::Instant::now();
    assert_eq!(
        b.eval("=SUMPRODUCT(1/COUNTIF(A:A,A:A))"),
        err(ErrorKind::Num)
    );
    assert_eq!(b.eval("=SUMPRODUCT(A:A*1:1)"), err(ErrorKind::Num));
    assert_eq!(
        b.eval("=SEARCH(REPT(\"a*\",9000)&\"b\",REPT(\"a\",32767))"),
        err(ErrorKind::Value)
    );
    assert_eq!(b.eval("=WORKDAY(1,-1E+300)"), err(ErrorKind::Num));
    for f in [
        "=SUM(COUNTIF(A:A,SEQUENCE(100000)))",
        "=SUM(MATCH(SEQUENCE(100000),A:A,0))",
        "=COMBIN(1E+300,1E+299)",
        "=FACT(1E+300)",
    ] {
        assert_eq!(b.eval(f), err(ErrorKind::Num), "{f}");
    }
    assert_eq!(
        b.eval("=SUM(MMULT(SEQUENCE(1000,1000),SEQUENCE(1000,1000)))"),
        err(ErrorKind::Num)
    );
    // 1 + 2 + … + 5000, a matrix longer than any that can be inverted.
    assert_eq!(
        b.eval("=SUM(MMULT(SEQUENCE(1,5000),SEQUENCE(5000)^0))"),
        n(12_502_500.0)
    );
    assert_eq!(b.eval("=ROWS(MMULT(SEQUENCE(5000),{1,2}))"), n(5000.0));
    assert!(start.elapsed().as_secs() < 20);
}

/// Excel stops at an error of about 1e-8, so its last digits are its own.
#[test]
fn xirr() {
    let mut b = Book::new();
    b.column("C1", &nums(&[39448.0, 39508.0, 39751.0, 39859.0, 39904.0]));
    b.column("D1", &nums(&[-10000.0, 2750.0, 4250.0, 3250.0, 2750.0]));
    for f in ["=XIRR(D1:D5,C1:C5)", "=XIRR(D1:D5,C1:C5,0.1)"] {
        assert_close(b.eval(f), 0.3733625352382659, 1e-8);
    }
    assert_close(b.eval("=XIRR({-100,20},{39448,39813})"), -0.8, 1e-8);
    assert_close(b.eval("=XIRR({-100,300},{39448,39813})"), 2.0, 1e-8);
}
