//! `python tools/check.py test ed-shapes --only speed -- --include-ignored --nocapture`

use ed_render::Rect;
use std::time::Instant;

#[test]
#[ignore = "measures"]
fn all_presets() {
    let start = Instant::now();
    let all: Vec<_> = ed_shapes::preset_names()
        .map(|n| (n, ed_shapes::preset(n).unwrap()))
        .collect();
    println!("unpacking all: {:?}", start.elapsed());
    let frame = Rect::new(10.0, 10.0, 200.0, 150.0);
    let mut times: Vec<_> = all
        .iter()
        .map(|(name, g)| {
            let start = Instant::now();
            for _ in 0..1000 {
                std::hint::black_box(g.outlines(std::hint::black_box(frame), &[]));
            }
            (start.elapsed().as_secs_f64() * 1000.0, *name)
        })
        .collect();
    times.sort_by(|a, b| b.0.total_cmp(&a.0));
    let sum: f64 = times.iter().map(|t| t.0).sum();
    println!(
        "mean {:.2} µs, slowest {:.2?} µs",
        sum / times.len() as f64,
        &times[..5]
    );
}
