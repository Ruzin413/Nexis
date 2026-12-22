use ed_render::{Item, PathCmd, Point, Rect};
use ed_text::{FakeShaper, NOTO_SANS_DEVANAGARI, TextShaper};
use proptest::prelude::*;

use crate::read_tests::COLUMNS;
use crate::*;

const COLUMN: PlotKind = PlotKind::Bar {
    horizontal: false,
    grouping: Grouping::Standard,
    gap: 100.0,
    overlap: 0.0,
};
const LINE: PlotKind = PlotKind::Line {
    grouping: Grouping::Standard,
    markers: false,
};

fn chart(kind: PlotKind, rows: &[&[f64]]) -> Chart {
    let cell = |v: &f64| match v.is_nan() {
        true => Cell::Empty,
        false => Cell::Number(*v),
    };
    let series = rows.iter().enumerate().map(|(i, r)| Series {
        index: i,
        values: Data {
            cells: r.iter().map(cell).collect(),
            ..Data::default()
        },
        ..Series::default()
    });
    Chart {
        plots: vec![Plot {
            vary_colors: matches!(kind, PlotKind::Pie { .. } | PlotKind::Doughnut { .. }),
            kind,
            three_d: false,
            series: series.collect(),
            labels: None,
            axes: Vec::new(),
        }],
        ..Chart::default()
    }
}

fn show(c: &Chart) -> Drawing {
    draw(c, &FakeShaper, &Options::default(), 480.0, 288.0)
}

fn bar(d: &Drawing, series: usize, point: usize) -> Rect {
    let mark = d
        .marks
        .iter()
        .find(|m| (m.series, m.point) == (series, point));
    match mark.expect("no such point").place {
        Place::Bar(r) => r,
        other => panic!("{other:?}"),
    }
}

fn near(a: f32, b: f32) {
    assert!((a - b).abs() < 0.05, "{a} is not {b}");
}

#[test]
fn columns_stand_where_the_numbers_say() {
    let d = show(&read(COLUMNS.as_bytes()).unwrap());
    let p = d.plot;
    assert!(p.w > 300.0 && p.h > 120.0, "{p:?}");
    // The axis runs from 0 to 40; the gap is 219%, bars are 27% apart.
    let third = p.w / 3.0;
    let r = bar(&d, 0, 0);
    near(r.w, third / 4.46);
    near(r.x, p.x + third * 1.095 / 4.46);
    near(r.h, p.h * 10.0 / 40.0);
    near(r.y + r.h, p.y + p.h);
    let r = bar(&d, 1, 2);
    near(r.x, p.x + third * (2.0 + (1.095 + 1.27) / 4.46));
    near(r.h, p.h * 25.0 / 40.0);
    // The second category has no values at all.
    assert_eq!(d.marks.len(), 4);
    let fill = Color(0xFF8000FF);
    let orange = |i: &&Item| matches!(i, Item::Rect { color, .. } if *color == fill);
    // Two bars and the legend's key.
    assert_eq!(d.list.items.iter().filter(orange).count(), 3);
    // Five ticks from 0.0 to 40.0, all left of the plot; the axis title is
    // further out still.
    let (level, turned) = texts(&d);
    let ticks: Vec<_> = level.iter().filter(|t| t.2 < p.x).collect();
    assert_eq!(ticks.len(), 5);
    let edge = ticks.iter().map(|t| t.1).fold(p.x, f32::min);
    assert!(turned[0].0.x < edge && turned[0].0.x > 0.0 && turned[0].1 == -90.0);
}

#[test]
fn stacks_and_negative_values() {
    let mut c = chart(COLUMN, &[&[1.0, -2.0], &[3.0, 5.0]]);
    c.plots[0].kind = PlotKind::Bar {
        horizontal: false,
        grouping: Grouping::Stacked,
        gap: 100.0,
        overlap: 100.0,
    };
    let d = show(&c);
    // -2 to 5 with room: the axis runs from -3 to 6.
    let unit = d.plot.h / 9.0;
    let zero = d.plot.y + 6.0 * unit;
    near(bar(&d, 0, 0).y, zero - unit);
    near(bar(&d, 1, 0).y, zero - 4.0 * unit);
    near(bar(&d, 1, 0).h, 3.0 * unit);
    near(bar(&d, 0, 1).y, zero);
    near(bar(&d, 0, 1).h, 2.0 * unit);
    near(bar(&d, 0, 0).x, bar(&d, 1, 0).x);

    c.plots[0].kind = PlotKind::Bar {
        horizontal: true,
        grouping: Grouping::Percent,
        gap: 100.0,
        overlap: 100.0,
    };
    c.plots[0].series[0].values.cells[1] = Cell::Number(5.0);
    let d = show(&c);
    // 1 of 4, then 5 of 10; the first category is at the bottom.
    near(bar(&d, 0, 0).w, d.plot.w / 4.0);
    near(bar(&d, 1, 0).w, d.plot.w * 0.75);
    near(bar(&d, 1, 1).x, d.plot.x + d.plot.w / 2.0);
    assert!(bar(&d, 0, 0).y > bar(&d, 0, 1).y);
}

#[test]
fn slices_have_the_right_angles() {
    let c = chart(PlotKind::Pie { start: 90.0 }, &[&[1.0, f64::NAN, 1.0, 2.0]]);
    let d = show(&c);
    let got: Vec<_> = d
        .marks
        .iter()
        .map(|m| match m.place {
            Place::Slice {
                start,
                sweep,
                inner,
                ..
            } => (m.point, start.round(), sweep.round(), inner),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        got,
        [
            (0, 90.0, 90.0, 0.0),
            (2, 180.0, 90.0, 0.0),
            (3, 270.0, 180.0, 0.0)
        ]
    );
    // The first slice starts at three o'clock.
    let first = d.list.items.iter().find_map(|i| match i {
        Item::Path {
            cmds, stroke: None, ..
        } => Some(cmds.clone()),
        _ => None,
    });
    let Place::Slice { center, outer, .. } = d.marks[0].place else {
        panic!("not a slice")
    };
    let cmds = first.unwrap();
    let PathCmd::MoveTo(p) = cmds[0] else {
        panic!("no start")
    };
    near(p.x, center.x + outer);
    near(p.y, center.y);
    let PathCmd::CubicTo(_, _, p) = cmds[1] else {
        panic!("no arc")
    };
    near(p.x, center.x);
    near(p.y, center.y + outer);

    let hole = PlotKind::Doughnut {
        start: 0.0,
        hole: 0.5,
    };
    let d = show(&chart(hole, &[&[1.0], &[1.0, 3.0]]));
    let Place::Slice {
        inner,
        outer,
        sweep,
        ..
    } = d.marks[1].place
    else {
        panic!("not a slice")
    };
    // Two rings share the outer half; the second one is outside.
    near(inner / outer, 0.75);
    near(sweep, 90.0);
}

fn line_pieces(c: &Chart) -> usize {
    let is_move = |c: &&PathCmd| matches!(c, PathCmd::MoveTo(_));
    let blue = Color(0x4472C4FF);
    let count = |i: &Item| match i {
        Item::Path { cmds, color, .. } if *color == blue => cmds.iter().filter(is_move).count(),
        _ => 0,
    };
    show(c).list.items.iter().map(count).sum()
}

#[test]
fn missing_points_leave_gaps() {
    let mut c = chart(LINE, &[&[1.0, 2.0, f64::NAN, 3.0, 4.0]]);
    assert_eq!(line_pieces(&c), 2);
    c.blanks = Blanks::Span;
    assert_eq!(line_pieces(&c), 1);
    c.blanks = Blanks::Zero;
    assert_eq!(line_pieces(&c), 1);
    assert_eq!(show(&c).marks.len(), 5);
}

#[test]
fn points_of_a_scatter_chart() {
    let kind = PlotKind::Scatter {
        lines: false,
        smooth: false,
    };
    let mut c = chart(kind, &[&[10.0, 30.0]]);
    c.plots[0].series[0].categories = Some(Data {
        cells: vec![Cell::Number(-20.0), Cell::Number(30.0)],
        ..Data::default()
    });
    c.axes = vec![
        Axis {
            id: "x".into(),
            kind: AxisKind::Value,
            min: Some(-20.0),
            max: Some(60.0),
            ..Axis::default()
        },
        Axis {
            id: "y".into(),
            kind: AxisKind::Value,
            min: Some(0.0),
            max: Some(40.0),
            reversed: true,
            ..Axis::default()
        },
    ];
    c.plots[0].axes = vec!["x".into(), "y".into()];
    let d = show(&c);
    let Place::Point(p) = d.marks[1].place else {
        panic!("not a point")
    };
    near(p.x, d.plot.x + d.plot.w * 50.0 / 80.0);
    // The Y axis runs downwards.
    near(p.y, d.plot.y + d.plot.h * 0.75);
}

type Level = Vec<(f32, f32, f32)>;

/// Level text as (baseline, left, right), and slanted text as its pivot.
/// `FakeShaper` makes every character half the size wide.
fn texts(d: &Drawing) -> (Level, Vec<(Point, f32)>) {
    let (mut level, mut slanted) = (Vec::new(), Vec::new());
    for i in &d.list.items {
        match i {
            Item::Glyphs {
                origin,
                size,
                glyphs,
                ..
            } => {
                let w = glyphs.len() as f32 * size / 2.0;
                level.push((origin.y, origin.x, origin.x + w));
            }
            Item::Rotated {
                center, degrees, ..
            } => slanted.push((*center, *degrees)),
            _ => {}
        }
    }
    (level, slanted)
}

#[test]
fn axis_labels_do_not_overlap() {
    for kind in [COLUMN, LINE] {
        for name in ["रु", "Q", "काठमाडौँ महानगरपालिका", "Unbreakable-long-name"]
        {
            for n in [1usize, 3, 7, 12, 40, 365, 20_000] {
                let values: Vec<f64> = (0..n).map(|i| i as f64).collect();
                let mut c = chart(kind.clone(), &[&values]);
                let cells = (0..n).map(|i| Cell::Text(format!("{name} {i}")));
                c.plots[0].series[0].categories = Some(Data {
                    cells: cells.collect(),
                    ..Data::default()
                });
                let d = show(&c);
                let (mut level, slanted) = texts(&d);
                level.sort_by(|a, b| a.partial_cmp(b).unwrap());
                for w in level.windows(2) {
                    let row = (w[0].0 - w[1].0).abs() < 1.0;
                    assert!(!row || w[0].2 <= w[1].1 + 0.1, "{name} {n}: {w:?}");
                }
                // Lines of text 13.3 high at 45 degrees.
                for w in slanted.windows(2) {
                    assert!((w[1].0.x - w[0].0.x) / 2f32.sqrt() >= 13.2, "{name} {n}");
                }
                assert!(level.len() + slanted.len() > 2);
                for (_, a, b) in level {
                    assert!(a > -1.0 && b < 481.0, "{name} {n}: {a} {b}");
                }
            }
        }
    }
}

#[test]
fn devanagari_is_shaped_with_its_own_font() {
    let shaper = TextShaper::bundled().unwrap();
    let c = read(COLUMNS.as_bytes()).unwrap();
    let d = draw(&c, &shaper, &Options::default(), 480.0, 288.0);
    let label = d.list.items.iter().find_map(|i| match i {
        Item::Glyphs { glyphs, .. } if glyphs[0].font == NOTO_SANS_DEVANAGARI => Some(glyphs),
        _ => None,
    });
    let label = label.expect("no Devanagari label");
    assert!(
        label
            .iter()
            .all(|g| g.id != 0 && g.font == NOTO_SANS_DEVANAGARI)
    );
}

#[test]
fn an_unsupported_chart_says_so() {
    let mut c = chart(PlotKind::Unsupported("radarChart".into()), &[&[1.0]]);
    let d = show(&c);
    assert!(d.marks.is_empty());
    assert_eq!(texts(&d).0.len(), 1);
    // Next to a type that is drawn it is left out.
    c.plots.extend(chart(COLUMN, &[&[1.0]]).plots);
    assert_eq!(show(&c).marks.len(), 1);
}

fn finite(items: &[Item]) -> bool {
    let p = |p: &Point| p.x.abs() <= 2e6 && p.y.abs() <= 2e6;
    let r = |r: &Rect| p(&Point::new(r.x, r.y)) && r.w.abs() <= 2e6 && r.h.abs() <= 2e6;
    items.iter().all(|i| match i {
        Item::Rect { rect, .. } => r(rect),
        Item::Line { from, to, .. } => p(from) && p(to),
        Item::Glyphs { origin, size, .. } => p(origin) && size.is_finite(),
        Item::Path { cmds, .. } => cmds.iter().all(|c| match c {
            PathCmd::MoveTo(a) | PathCmd::LineTo(a) => p(a),
            PathCmd::QuadTo(a, b) => p(a) && p(b),
            PathCmd::CubicTo(a, b, c) => p(a) && p(b) && p(c),
            PathCmd::Close => true,
        }),
        Item::Rotated { center, items, .. } => p(center) && finite(items),
        _ => false,
    })
}

fn any_kind() -> impl Strategy<Value = PlotKind> {
    let grouping = prop_oneof![
        Just(Grouping::Standard),
        Just(Grouping::Stacked),
        Just(Grouping::Percent)
    ];
    (0..6, grouping, any::<bool>(), 0f32..1.0).prop_map(|(k, grouping, on, f)| match k {
        0 => PlotKind::Bar {
            horizontal: on,
            grouping,
            gap: f * 500.0,
            overlap: f * 200.0 - 100.0,
        },
        1 => PlotKind::Line {
            grouping,
            markers: on,
        },
        2 => PlotKind::Area { grouping },
        3 => PlotKind::Pie { start: f * 360.0 },
        4 => PlotKind::Doughnut {
            start: f * 360.0,
            hole: f * 0.89 + 0.01,
        },
        _ => PlotKind::Scatter {
            lines: on,
            smooth: f > 0.5,
        },
    })
}

fn any_number() -> impl Strategy<Value = f64> {
    prop_oneof![
        any::<f64>(),
        -100f64..100.0,
        Just(f64::NAN),
        Just(f64::MAX),
        Just(f64::MIN),
        Just(f64::INFINITY),
        Just(f64::MIN_POSITIVE),
        Just(0.0),
    ]
}

fn any_axis(id: &'static str, kind: AxisKind) -> impl Strategy<Value = Axis> {
    let limit = || prop::option::of(any_number());
    let crosses = prop_oneof![
        Just(Crossing::Auto),
        Just(Crossing::Max),
        any_number().prop_map(Crossing::At)
    ];
    (
        (limit(), limit(), limit()),
        prop::option::of(2f64..1000.0),
        any::<bool>(),
        crosses,
        prop::option::of(-90f32..90.0),
        prop::option::of(1usize..9),
    )
        .prop_map(
            move |((min, max, unit), log, on, crosses, angle, skip)| Axis {
                id: id.into(),
                kind,
                min,
                max,
                major_unit: unit.filter(|u| *u > 0.0),
                log_base: log,
                reversed: on,
                crosses,
                title: on.then(Title::default),
                major_gridlines: Some(Shape::default()),
                label_skip: skip,
                style: TextStyle {
                    angle,
                    ..TextStyle::default()
                },
                ..Axis::default()
            },
        )
}

proptest! {
    #[test]
    fn any_values_draw_within_bounds(
        kind in any_kind(),
        rows in prop::collection::vec(prop::collection::vec(any_number(), 0..9), 0..4),
        xs in prop::option::of(prop::collection::vec(any_number(), 0..9)),
        x in any_axis("x", AxisKind::Category),
        y in any_axis("y", AxisKind::Value),
        (w, h) in (any_size(), any_size()),
        labels: bool,
    ) {
        let rows: Vec<&[f64]> = rows.iter().map(Vec::as_slice).collect();
        let mut c = chart(kind, &rows);
        c.axes = vec![x, y];
        c.plots[0].axes = vec!["x".into(), "y".into()];
        c.legend = Some(Legend::default());
        c.title = Some(Title::default());
        c.plots[0].labels = labels.then(|| Labels { value: true, percent: true, ..Labels::default() });
        if let (Some(s), Some(xs)) = (c.plots[0].series.first_mut(), xs) {
            s.categories = Some(Data {
                cells: xs.into_iter().map(Cell::Number).collect(),
                ..Data::default()
            });
        }
        let d = draw(&c, &FakeShaper, &Options::default(), w, h);
        prop_assert!(finite(&d.list.items));
    }

    #[test]
    fn damaged_charts_draw(at in 0usize..5000, cut in 0usize..40, put in "[0-9<>/a-z\" ]{0,8}") {
        let mut b = COLUMNS.as_bytes().to_vec();
        let at = at.min(b.len());
        let end = (at + cut).min(b.len());
        b.splice(at..end, put.bytes());
        if let Ok(c) = read(&b) {
            prop_assert!(finite(&show(&c).list.items));
        }
    }
}

fn any_size() -> impl Strategy<Value = f32> {
    prop_oneof![1f32..800.0, any::<f32>(), Just(f32::NAN), Just(1.0)]
}
