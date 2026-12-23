//! FORECAST.ETS and its kin. The numbers are from the real Excel.

use crate::common::*;
use ed_formula::{ErrorKind, Value};

const Y: [f64; 24] = [
    112.0, 118.0, 132.0, 129.0, 121.0, 135.0, 148.0, 148.0, 136.0, 119.0, 104.0, 118.0, 115.0,
    126.0, 141.0, 135.0, 125.0, 149.0, 170.0, 170.0, 158.0, 133.0, 114.0, 140.0,
];

/// Places in A, values in B, months in C; D and E lack the fifth, F and G
/// run backwards and have the third twice.
fn book() -> Book {
    let mut b = Book::new();
    for (i, v) in Y.iter().enumerate() {
        let (row, place) = (i + 1, i as f64 + 1.0);
        b.set(&format!("A{row}"), place).set(&format!("B{row}"), *v);
        b.typed(&format!("C{row}"), &format!("=DATE(2023,{row},1)"));
    }
    let kept = Y.iter().enumerate().filter(|(i, _)| *i != 4);
    for (row, (i, v)) in kept.enumerate() {
        let place = i as f64 + 1.0;
        b.set(&format!("D{}", row + 1), place);
        b.set(&format!("E{}", row + 1), *v);
        b.set(&format!("F{}", 23 - row), place);
        b.set(&format!("G{}", 23 - row), *v);
    }
    b.set("F24", 3.0).set("G24", 200.0);
    b
}

fn check(cases: &[(&str, f64)]) {
    let mut b = book();
    for (i, (text, _)) in cases.iter().enumerate() {
        b.typed(&format!("K{}", i + 1), text);
    }
    b.recalc_all();
    for (i, (text, wanted)) in cases.iter().enumerate() {
        let at = format!("K{}", i + 1);
        let Value::Number(n) = b.get(&at) else {
            panic!("{text}: {:?}", b.get(&at));
        };
        let off = (n - wanted).abs();
        assert!(off < 1e-8 * wanted.abs().max(1.0), "{text}: {n}, {wanted}");
    }
}

#[test]
fn what_follows() {
    check(&[
        ("=FORECAST.ETS(25,B1:B24,A1:A24,0)", 138.69607025814878),
        ("=FORECAST.ETS(25,B1:B24,A1:A24)", 138.69607025814878),
        ("=FORECAST.ETS(25.5,B1:B24,A1:A24,0)", 139.18303349922166),
        ("=FORECAST.ETS(3,B1:B24,A1:A24,0)", 117.2696876509428),
        ("=FORECAST.ETS(25,B1:B24,A1:A24,8761)", 138.69607025814878),
        ("=FORECAST.ETS(25,B1:B2,A1:A2,0)", 256.0),
        (
            "=FORECAST.ETS(DATE(2025,1,1),B1:B24,C1:C24,0)",
            138.69607025814878,
        ),
        (
            "=FORECAST.ETS(DATE(2025,1,15),B1:B24,C1:C24,0)",
            139.1359080242791,
        ),
        (
            "=FORECAST.ETS.CONFINT(25,B1:B24,A1:A24,0.95,0)",
            28.342985095907473,
        ),
        (
            "=FORECAST.ETS.CONFINT(26.5,B1:B24,A1:A24,0.95,0)",
            42.216807321901747,
        ),
        ("=FORECAST.ETS.CONFINT(25,B1:B24,A1:A24,0,0)", 0.0),
        ("=FORECAST.ETS.SEASONALITY(B1:B24,C1:C24)", 0.0),
    ]);
}

#[test]
fn gaps_and_doubles() {
    check(&[
        ("=FORECAST.ETS(25,E1:E23,D1:D23,0)", 138.61833867022023),
        ("=FORECAST.ETS(25,E1:E23,D1:D23,0,0)", 152.904357542993),
        ("=FORECAST.ETS(25,G1:G24,F1:F24,0)", 135.95430446122333),
        ("=FORECAST.ETS(25,G1:G24,F1:F24,0,1,7)", 134.87327660311837),
    ]);
}

#[test]
fn how_good_it_is() {
    let wanted = [
        0.9,
        0.001,
        0.0,
        1.587330173130389,
        0.11733359703302397,
        16.440205364564743,
        18.502643289824206,
        31.0,
    ];
    let texts: Vec<String> = (1..=8)
        .map(|k| format!("=FORECAST.ETS.STAT(B1:B24,C1:C24,{k},0)"))
        .collect();
    let cases: Vec<(&str, f64)> = texts.iter().map(String::as_str).zip(wanted).collect();
    check(&cases);
}

#[test]
fn what_is_refused() {
    let mut b = book();
    let cases = [
        ("=FORECAST.ETS(0,B1:B24,A1:A24,0)", ErrorKind::Num),
        ("=FORECAST.ETS(25,B1:B24,A1:A24,-1)", ErrorKind::Num),
        ("=FORECAST.ETS(25,B1:B1,A1:A1,0)", ErrorKind::Div0),
        ("=FORECAST.ETS(25,B1:B23,A1:A24,0)", ErrorKind::NA),
        (
            "=FORECAST.ETS.CONFINT(25,B1:B24,A1:A24,1,0)",
            ErrorKind::Num,
        ),
        ("=FORECAST.ETS.STAT(B1:B24,A1:A24,9,0)", ErrorKind::Num),
    ];
    for (i, (text, _)) in cases.iter().enumerate() {
        b.typed(&format!("K{}", i + 1), text);
    }
    b.recalc_all();
    for (i, (text, kind)) in cases.iter().enumerate() {
        assert_eq!(b.get(&format!("K{}", i + 1)), err(*kind), "{text}");
    }
}

/// Formulas that share one series follow a change of it.
#[test]
fn a_change_is_seen_by_all() {
    let mut b = Book::new();
    for row in 1..=10 {
        b.set(&format!("A{row}"), f64::from(row));
        b.set(&format!("B{row}"), 2.0 * f64::from(row));
        b.typed(
            &format!("D{row}"),
            &format!("=FORECAST.ETS({row}+10,B1:B10,A1:A10,0)"),
        );
    }
    let near = |b: &Book, wanted: f64| {
        let Value::Number(n) = b.get("D10") else {
            panic!("{:?}", b.get("D10"));
        };
        assert!((n - wanted).abs() < 1e-9, "{n}");
    };
    b.recalc_all();
    near(&b, 40.0);
    for row in 1..=10 {
        b.set(&format!("B{row}"), 3.0 * f64::from(row));
    }
    b.recalc_all();
    near(&b, 60.0);
}
