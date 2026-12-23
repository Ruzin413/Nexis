//! What a key press, a drag and a slide take in a large presentation:
//! `NX_BIG=big.pptx python tools/check.py test ed-app -- deck::speed --include-ignored --nocapture`

use std::time::{Duration, Instant};

use ed_model::slides::{Presentation, TextLoc};
use ed_render::Point;
use ed_slides::SlideEditor;
use ed_text::TextShaper;

fn times(name: &str, count: usize, mut f: impl FnMut(usize)) {
    let mut all: Vec<Duration> = (0..count)
        .map(|i| {
            let t = Instant::now();
            f(i);
            t.elapsed()
        })
        .collect();
    all.sort_unstable();
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    println!(
        "{name}: middle {:.2} ms, longest {:.2} ms, of {count}",
        ms(all[count / 2]),
        ms(all[count - 1])
    );
}

fn a_text(p: &Presentation, slide: usize) -> TextLoc {
    let id = p.slide_ids()[slide];
    let mut shapes = p.slide(id).unwrap().shapes.iter();
    TextLoc::shape(id, shapes.find(|x| x.text().is_some()).unwrap().id)
}

#[test]
#[ignore = "measures"]
fn a_large_presentation() {
    let Ok(file) = std::env::var("NX_BIG") else {
        return;
    };
    let bytes = std::fs::read(file).unwrap();
    let mut read = None;
    times("open", 5, |_| read = Some(ed_pptx::open(&bytes).unwrap()));
    let (pres, file) = read.unwrap();
    let count = pres.slide_ids().len();
    let mut e = SlideEditor::new(TextShaper::bundled().unwrap(), pres);
    println!("{count} slides");
    let show = |e: &mut SlideEditor<TextShaper>, i| {
        e.slide_list(i, 1.0, Point::new(0.0, 0.0), true);
    };
    times("a slide for the first time", count, |i| show(&mut e, i));
    times("a slide again", count, |i| show(&mut e, i));
    // The sorter on a full screen: six rows of eight.
    let sheet = |e: &mut SlideEditor<TextShaper>, from: usize| {
        for i in (from..count).take(48) {
            e.slide_list(i, 0.17, Point::new(0.0, 0.0), false);
        }
    };
    times("the sorter for the first time", 4, |i| {
        sheet(&mut e, i * 48);
    });
    times("the sorter scrolled by a row", 60, |i| {
        sheet(&mut e, (i * 8) % (count - 47));
    });
    let middle = count / 2;
    e.go_to(middle);
    let loc = a_text(e.presentation(), middle);
    e.click_text(loc, Point::new(5.0, 5.0), false);
    assert!(e.editing_text().is_some());
    times("a letter typed", 60, |i| {
        e.type_text(if i % 2 == 0 { "k" } else { "का" }).unwrap();
        show(&mut e, middle);
        // The ribbon asks after every key.
        e.text_state();
        e.has_timings();
        e.listed_animations();
    });
    e.select_shapes(vec![loc.shape]);
    times("a shape moved", 60, |_| {
        e.move_shapes(9_525, 9_525, true).unwrap();
        show(&mut e, middle);
    });
    times("undo", 2, |_| {
        e.undo();
        show(&mut e, middle);
    });
    times("where a dragged shape snaps", 60, |_| {
        e.snap_targets();
    });
    times("the show begins", 5, |_| {
        std::hint::black_box(e.presentation().clone());
    });
    times("save", 3, |_| {
        file.save(e.presentation()).unwrap();
    });
}
