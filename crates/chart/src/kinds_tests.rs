use std::fmt::Write as _;

use ed_render::{Item, PathCmd, Point};
use ed_text::{FakeShaper, Shaper, TextShaper};
use proptest::prelude::*;

use crate::extras::Reach;
use crate::round::second_points;
use crate::*;

const LOOK: Look = Look {
    text_size: 12.0,
    framed: false,
};

fn new(kind: Kind) -> Chart {
    kind.chart(&Table::from_rows(&kind.sample(), "Sheet1"), &LOOK)
}

fn all() -> impl Iterator<Item = Kind> {
    KINDS.iter().flat_map(|g| g.1).map(|k| k.0)
}

fn show(c: &Chart) -> Drawing {
    draw(c, &FakeShaper, &Options::default(), 480.0, 288.0)
}

fn near(a: f32, b: f32) {
    assert!((a - b).abs() < 0.05, "{a} is not {b}");
}

fn data(values: &[f64]) -> Data {
    Data {
        cells: values.iter().map(|v| Cell::Number(*v)).collect(),
        ..Data::default()
    }
}

fn width(cmds: &[PathCmd]) -> f32 {
    let x = |c: &PathCmd| match c {
        PathCmd::MoveTo(p) | PathCmd::LineTo(p) | PathCmd::CubicTo(_, _, p) => Some(p.x),
        _ => None,
    };
    let all = || cmds.iter().filter_map(x);
    all().fold(f32::MIN, f32::max) - all().fold(f32::MAX, f32::min)
}

#[test]
fn every_kind_marks_all_its_points() {
    for kind in all() {
        let c = new(kind);
        let d = show(&c);
        let count = c.plots.iter().flat_map(|p| &p.series);
        let count: usize = count.map(|s| s.values.cells.len()).sum();
        assert_eq!(d.marks.len(), count, "{kind:?}");
        assert!(d.plot.w > 100.0 && d.plot.h > 80.0, "{kind:?}");
        for m in &d.marks {
            let p = match m.place {
                Place::Bar(r) => Point::new(r.x + r.w, r.y + r.h),
                Place::Point(p) => p,
                Place::Slice { center, .. } => center,
            };
            assert!((0.0..=480.0).contains(&p.x), "{kind:?} {p:?}");
            assert!((0.0..=288.0).contains(&p.y), "{kind:?} {p:?}");
        }
    }
}

#[test]
fn bubbles_have_the_area_of_their_number() {
    let mut c = new(Kind::Bubble);
    let s = &mut c.plots[0].series[0];
    s.sizes = Some(data(&[1.0, 4.0, 0.0]));
    let widths = |c: &Chart| -> Vec<f32> {
        let d = show(c);
        let round = |i: &Item| match i {
            Item::Path {
                cmds, stroke: None, ..
            } => Some(width(cmds)),
            _ => None,
        };
        d.list.items.iter().filter_map(round).collect()
    };
    let w = widths(&c);
    assert_eq!(w.len(), 2, "one without a size does not show");
    near(w[0], w[1] * 2.0);
    c.plots[0].kind = PlotKind::Bubble {
        scale: 0.5,
        by_width: true,
    };
    let half = widths(&c);
    near(half[0], half[1] * 4.0);
}

#[test]
fn a_radar_goes_around_from_the_top() {
    let mut c = new(Kind::Radar);
    c.plots[0].series.truncate(1);
    c.plots[0].series[0].values = data(&[4.0, 2.0, 4.0, 1.0]);
    c.plots[0].series[0].categories = None;
    let d = show(&c);
    let at = |i: usize| match d.marks[i].place {
        Place::Point(p) => p,
        other => panic!("{other:?}"),
    };
    let (x, y) = (d.plot.x + d.plot.w / 2.0, d.plot.y + d.plot.h / 2.0);
    near(at(0).x, x);
    near(at(1).y, y);
    near(at(2).x, x);
    // As far from the middle as the numbers say.
    near(y - at(0).y, at(2).y - y);
    near(y - at(0).y, (at(1).x - x) * 2.0);
    near(at(1).x - x, (x - at(3).x) * 2.0);
}

#[test]
fn the_second_pie_takes_the_last_third() {
    assert_eq!(
        second_points(&Split::Auto, &[1.0; 4]),
        [false, false, true, true]
    );
    assert_eq!(
        second_points(&Split::Share(0.2), &[8.0, 1.0, 1.0]),
        [false, true, true]
    );
    let mut c = new(Kind::PieOfPie);
    c.plots[0].series[0].values = data(&[5.0, 3.0, 1.5, 0.5]);
    let d = show(&c);
    let slice = |i: usize| {
        let mark = d.marks.iter().find(|m| m.point == i).unwrap();
        match mark.place {
            Place::Slice {
                center,
                start,
                sweep,
                ..
            } => (center, start, sweep),
            other => panic!("{other:?}"),
        }
    };
    // The two together are a fifth: 72 degrees, facing right.
    near(slice(0).1, 90.0 + 36.0);
    near(slice(0).2, 180.0);
    near(slice(1).2, 108.0);
    near(slice(2).2, 270.0);
    near(slice(3).2, 90.0);
    assert!(slice(2).0.x > slice(0).0.x + 50.0);
}

#[test]
fn error_bars_reach_as_statistics_say() {
    let d = data(&[2.0, 4.0, 4.0, 4.0, 5.0, 5.0, 7.0, 9.0]);
    let ends = |size: ErrorSize| {
        let bars = ErrorBars {
            across: false,
            plus: true,
            minus: true,
            caps: true,
            size,
            shape: Shape::default(),
        };
        let (a, b) = Reach::new(&bars, &d).of(0, 2.0, 2.0);
        ((a * 1e4).round() / 1e4, (b * 1e4).round() / 1e4)
    };
    assert_eq!(ends(ErrorSize::Fixed(0.5)), (1.5, 2.5));
    assert_eq!(ends(ErrorSize::Percent(25.0)), (1.5, 2.5));
    // The mean is 5, the deviation of a sample 2.1381.
    assert_eq!(ends(ErrorSize::Deviation(1.0)), (2.8619, 7.1381));
    assert_eq!(ends(ErrorSize::StandardError), (1.2441, 2.7559));
    let own = ErrorSize::Custom {
        plus: data(&[1.0]),
        minus: data(&[0.25, 9.0]),
    };
    assert_eq!(ends(own), (1.75, 3.0));
}

#[test]
fn solid_columns_keep_their_heights() {
    let mut c = new(Kind::Column3d(Stacking::Beside));
    c.plots[0].series.truncate(1);
    c.plots[0].series[0].values = data(&[1.0, 2.0, 4.0]);
    let d = show(&c);
    let high: Vec<f32> = d
        .marks
        .iter()
        .map(|m| match m.place {
            Place::Bar(r) => r.h,
            other => panic!("{other:?}"),
        })
        .collect();
    near(high[1], high[0] * 2.0);
    near(high[2], high[0] * 4.0);
}

#[test]
fn a_stock_shows_its_days() {
    let mut c = new(Kind::StockOpen);
    for (s, v) in c.plots[0].series.iter_mut().zip([
        [2.0, 5.0], // Open
        [8.0, 9.0], // High
        [1.0, 3.0], // Low
        [6.0, 4.0], // Close
    ]) {
        s.values = data(&v);
        s.categories = None;
    }
    c.axes[1].major_gridlines = None;
    let d = show(&c);
    let p = d.plot;
    let unit = p.h / 10.0;
    let lines: Vec<(f32, f32)> = (d.list.items.iter())
        .filter_map(|i| match i {
            Item::Line { from, to, .. } if from.x == to.x => Some((from.y, to.y)),
            _ => None,
        })
        .collect();
    near(lines[0].0, p.y + p.h - unit);
    near(lines[0].1, p.y + p.h - unit * 8.0);
    near(lines[1].1, p.y + p.h - unit * 9.0);
    let boxes: Vec<_> = (d.list.items.iter())
        .filter_map(|i| match i {
            Item::Rect { rect, color } if rect.w > 50.0 && rect.w < 200.0 => Some((*rect, *color)),
            _ => None,
        })
        .collect();
    assert_eq!(boxes.len(), 2);
    near(boxes[0].0.h, unit * 4.0);
    assert_eq!(boxes[0].1, Color(0xFFFF_FFFF), "a day of gain is hollow");
    near(boxes[1].0.h, unit);
    assert_ne!(boxes[1].1, Color(0xFFFF_FFFF));
}

#[test]
fn the_table_below_has_a_row_for_every_series() {
    let mut c = new(Kind::Column(Stacking::Beside));
    let before = show(&c).plot;
    c.table = Some(DataTable {
        across: true,
        down: true,
        outline: true,
        keys: true,
        ..DataTable::default()
    });
    let d = show(&c);
    assert!(d.plot.h < before.h && d.plot.x > before.x);
    let level = |i: &&Item| match i {
        Item::Line { from, to, .. } => from.y == to.y && from.y > d.plot.y + d.plot.h + 1.0,
        _ => false,
    };
    // Under the names, between the series, and the last edge.
    assert_eq!(d.list.items.iter().filter(level).count(), 4);
}

proptest! {
    #[test]
    fn any_kind_draws_any_numbers(
        kind in 0usize..60,
        rows in prop::collection::vec(prop::collection::vec(prop_oneof![
            -100f64..100.0, any::<f64>(), Just(0.0), Just(f64::NAN)
        ], 1..7), 1..8),
        (tilt, turn, right_angles) in (-400f32..400.0, -400f32..400.0, any::<bool>()),
        (w, h) in (1f32..900.0, 1f32..900.0),
        extras: bool,
    ) {
        let kind = all().nth(kind % all().count()).unwrap();
        let cells: Vec<Vec<Cell>> = rows
            .iter()
            .map(|r| r.iter().map(|v| Cell::Number(*v)).collect())
            .collect();
        let mut c = kind.chart(&Table::from_rows(&cells, "Sheet1"), &LOOK);
        if c.view.is_some() {
            c.view = Some(View3d { tilt, turn, right_angles });
        }
        if extras {
            c.table = Some(DataTable::default());
            for s in c.plots.iter_mut().flat_map(|p| &mut p.series) {
                s.labels = Some(Labels { value: true, percent: true, size: true, ..Labels::default() });
                for kind in [TrendKind::Linear, TrendKind::Power, TrendKind::MovingAverage(2)] {
                    s.trends.push(Trend {
                        kind,
                        forward: 1.0,
                        backward: 0.5,
                        intercept: None,
                        show_equation: true,
                        show_fit: true,
                        name: None,
                        shape: Shape { dash: Dash::RoundDot, ..Shape::default() },
                    });
                }
                for across in [false, true] {
                    s.errors.push(ErrorBars {
                        across,
                        plus: true,
                        minus: true,
                        caps: true,
                        size: ErrorSize::Deviation(1.0),
                        shape: Shape::default(),
                    });
                }
            }
        }
        let d = show(&c);
        prop_assert!(crate::draw_tests::finite(&d.list.items));
        let d = draw(&c, &FakeShaper, &Options::default(), w, h);
        prop_assert!(crate::draw_tests::finite(&d.list.items));
    }
}

/// Writes every kind as SVG into the folder `ED_CHART_PICTURES` names, to
/// look at.
#[test]
#[ignore = "writes files to look at"]
fn pictures() {
    let Ok(folder) = std::env::var("ED_CHART_PICTURES") else {
        return;
    };
    let shaper = TextShaper::bundled().unwrap();
    for (n, kind) in all().enumerate() {
        let mut c = new(kind);
        if c.title.is_none() {
            c.title = Some(Title {
                text: Some(TextSource {
                    formula: None,
                    text: kind.name().into(),
                }),
                ..Title::default()
            });
        }
        let d = draw(&c, &shaper, &Options::default(), 480.0, 300.0);
        let mut svg =
            String::from("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"480\" height=\"300\">");
        items(&mut svg, &shaper, &d.list.items);
        svg.push_str("</svg>");
        std::fs::write(format!("{folder}/{n:02}.svg"), svg).unwrap();
    }
}

fn items(svg: &mut String, shaper: &TextShaper, list: &[Item]) {
    let ink = |c: &Color| {
        format!(
            "#{:06X}\" fill-opacity=\"{}",
            c.0 >> 8,
            (c.0 & 255) as f32 / 255.0
        )
    };
    let path = |cmds: &[PathCmd], dx: f32, dy: f32| {
        let mut d = String::new();
        let p = |p: &Point| format!("{} {}", p.x + dx, p.y + dy);
        for c in cmds {
            match c {
                PathCmd::MoveTo(a) => d += &format!("M{} ", p(a)),
                PathCmd::LineTo(a) => d += &format!("L{} ", p(a)),
                PathCmd::QuadTo(a, b) => d += &format!("Q{} {} ", p(a), p(b)),
                PathCmd::CubicTo(a, b, c) => d += &format!("C{} {} {} ", p(a), p(b), p(c)),
                PathCmd::Close => d.push('Z'),
            }
        }
        d
    };
    for i in list {
        match i {
            Item::Rect { rect: r, color } => {
                let _ = write!(
                    svg,
                    "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{}\"/>",
                    r.x,
                    r.y,
                    r.w,
                    r.h,
                    ink(color)
                );
            }
            Item::Line {
                from,
                to,
                width,
                color,
            } => {
                let _ = write!(
                    svg,
                    "<path d=\"M{} {}L{} {}\" stroke-width=\"{width}\" stroke=\"#{:06X}\"/>",
                    from.x,
                    from.y,
                    to.x,
                    to.y,
                    color.0 >> 8
                );
            }
            Item::Path {
                cmds,
                color,
                stroke,
            } => {
                let d = path(cmds, 0.0, 0.0);
                let _ = match stroke {
                    None => write!(svg, "<path d=\"{d}\" fill=\"{}\"/>", ink(color)),
                    Some(w) => write!(
                        svg,
                        "<path d=\"{d}\" fill=\"none\" stroke-width=\"{w}\" stroke=\"#{:06X}\"/>",
                        color.0 >> 8
                    ),
                };
            }
            Item::Glyphs {
                origin,
                size,
                color,
                glyphs,
            } => {
                for g in glyphs {
                    let shape = shaper.outline(g.font, g.id, *size);
                    let d = path(&shape, origin.x + g.x, origin.y + g.y);
                    let _ = write!(svg, "<path d=\"{d}\" fill=\"{}\"/>", ink(color));
                }
            }
            Item::Rotated {
                center,
                degrees,
                items: inner,
                ..
            } => {
                let _ = write!(
                    svg,
                    "<g transform=\"rotate({degrees} {} {})\">",
                    center.x, center.y
                );
                items(svg, shaper, inner);
                svg.push_str("</g>");
            }
            _ => {}
        }
    }
}
