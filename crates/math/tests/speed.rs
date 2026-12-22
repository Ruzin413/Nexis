//! How long equations take. Run alone:
//! `python tools/check.py test ed-math --only speed -- --include-ignored --nocapture`

mod common;

use std::hint::black_box;
use std::time::Instant;

use common::*;
use ed_math::*;

#[test]
#[ignore = "measures"]
fn typical_and_long_equations() {
    let Some(font) = cambria() else {
        return;
    };
    let time = |label: &str, count: u32, work: &dyn Fn()| {
        work();
        let start = Instant::now();
        (0..count).for_each(|_| work());
        println!(
            "{label}: {:.1} µs",
            start.elapsed().as_secs_f64() * 1e6 / f64::from(count)
        );
    };
    let typical = "(x+a)^n=∑_(k=0)^n▒〖(n¦k) x^k a^(n-k)〗";
    let long = vec!["(-b±√(b^2-4ac))/2a"; 200].join("+");
    for (label, linear, count) in [("typical", typical, 2000), ("200 fractions", &long, 20)] {
        let row = from_linear(linear);
        let markup = write(&row, "");
        time(&format!("{label}, layout"), count, &|| {
            black_box(laid(&font, &row, true));
        });
        time(&format!("{label}, read"), count, &|| {
            black_box(read(&markup).unwrap());
        });
        time(&format!("{label}, write"), count, &|| {
            black_box(write(&row, ""));
        });
        time(&format!("{label}, build from text"), count, &|| {
            black_box(from_linear(linear));
        });
    }
}
