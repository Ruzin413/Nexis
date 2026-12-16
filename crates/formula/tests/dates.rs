//! Date serials. Anchors: 1900-01-01 is 1, 2008-01-01 is 39448, 2011-01-01
//! is 40544 (Microsoft's DATE example), and the 1904 system is 1462 days
//! behind the 1900 system.

mod common;

use common::*;
use ed_formula::ErrorKind;
use ed_formula::date::{date_function, serial_from_ymd, ymd_from_serial};

#[test]
fn date_function_examples() {
    assert_eq!(ev("=DATE(2011,1,1)"), n(40544.0));
    assert_eq!(ev("=DATE(2008,1,1)"), n(39448.0));
    // Months and days carry over; years below 1900 have 1900 added.
    assert_eq!(ev("=DATE(2008,14,2)"), n(39846.0), "2 February 2009");
    assert_eq!(ev("=DATE(2008,-3,2)"), ev("=DATE(2007,9,2)"));
    assert_eq!(ev("=DATE(2008,1,35)"), ev("=DATE(2008,2,4)"));
    assert_eq!(ev("=DATE(2008,1,-15)"), ev("=DATE(2007,12,16)"));
    assert_eq!(ev("=DATE(108,1,2)"), ev("=DATE(2008,1,2)"));
    assert_eq!(ev("=DATE(-1,1,1)"), err(ErrorKind::Num));
    assert_eq!(ev("=DATE(10000,1,1)"), err(ErrorKind::Num));
    assert_eq!(ev("=DATE(9999,12,31)"), n(2_958_465.0));
}

#[test]
fn fictitious_leap_day_1900() {
    assert_eq!(ev("=DATE(1900,1,1)"), n(1.0));
    assert_eq!(ev("=DATE(1900,2,28)"), n(59.0));
    assert_eq!(ev("=DATE(1900,2,29)"), n(60.0));
    assert_eq!(ev("=DATE(1900,3,1)"), n(61.0));
    assert_eq!(ev("=DAY(60)"), n(29.0));
    assert_eq!(ev("=MONTH(60)"), n(2.0));
    assert_eq!(ev("=YEAR(60)"), n(1900.0));
    assert_eq!(ev("=DAY(61)"), n(1.0));
    assert_eq!(ev("=DAY(0)"), n(0.0), "serial 0 is 1900-01-00");
    assert_eq!(ev("=WEEKDAY(1)"), n(1.0), "Excel calls 1900-01-01 a Sunday");
    assert_eq!(ymd_from_serial(60, false), Some((1900, 2, 29)));
    assert_eq!(serial_from_ymd(1900, 2, 29, false), Some(60));
    assert_eq!(serial_from_ymd(1900, 2, 29, true), None);
}

#[test]
fn date_system_1904() {
    let mut b = Book::new();
    b.store.date1904 = true;
    assert_eq!(b.eval("=DATE(1904,1,1)"), n(0.0));
    assert_eq!(b.eval("=DATE(2008,1,1)"), n(39448.0 - 1462.0));
    assert_eq!(b.eval("=YEAR(0)"), n(1904.0));
    assert_eq!(b.eval("=DATE(1903,12,31)"), err(ErrorKind::Num));
    assert_eq!(b.eval("=WEEKDAY(0)"), n(6.0), "1904-01-01 was a Friday");
    assert_eq!(b.eval("=DATE(9999,12,31)"), n(2_957_003.0));
    assert_eq!(date_function(2008.0, 1.0, 1.0, true), Some(37986));
}

#[test]
fn parts_and_weekdays() {
    assert_eq!(ev("=YEAR(\"7/5/2008\")"), n(2008.0));
    assert_eq!(ev("=MONTH(\"15-Apr-11\")"), n(4.0));
    assert_eq!(ev("=DAY(\"15-Apr-11\")"), n(15.0));
    assert_eq!(ev("=WEEKDAY(\"2/14/2008\")"), n(5.0));
    assert_eq!(ev("=WEEKDAY(\"2/14/2008\",2)"), n(4.0));
    assert_eq!(ev("=WEEKDAY(\"2/14/2008\",3)"), n(3.0));
    assert_eq!(ev("=WEEKDAY(\"2/14/2008\",11)"), n(4.0));
    assert_eq!(
        ev("=WEEKDAY(\"2/14/2008\",14)"),
        n(1.0),
        "Thursday-first week"
    );
    assert_eq!(ev("=WEEKDAY(\"2/14/2008\",4)"), err(ErrorKind::Num));
    assert_eq!(ev("=YEAR(-1)"), err(ErrorKind::Num));
    assert_eq!(ev("=YEAR(39448.99)"), n(2008.0));
}

#[test]
fn month_arithmetic() {
    assert_eq!(ev("=EDATE(\"15-Jan-11\",1)"), n(40589.0));
    assert_eq!(ev("=EDATE(\"15-Jan-11\",-1)"), n(40527.0));
    assert_eq!(ev("=EOMONTH(\"1-Jan-11\",1)"), n(40602.0));
    assert_eq!(ev("=EOMONTH(\"1-Jan-11\",-3)"), n(40482.0));
    assert_eq!(ev("=EDATE(DATE(2011,1,31),1)"), ev("=DATE(2011,2,28)"));
    assert_eq!(ev("=EDATE(DATE(2012,1,31),1)"), ev("=DATE(2012,2,29)"));
}

#[test]
fn today_and_now_come_from_the_caller() {
    // NOW is 2026-12-16 18:00.
    assert_eq!(ev("=TODAY()"), ev("=DATE(2026,12,16)"));
    assert_close(ev("=NOW()-TODAY()"), 0.75, 1e-9);
}
