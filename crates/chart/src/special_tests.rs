//! The later types against what Excel shows for the same cells.

use ed_render::Rect;
use ed_text::FakeShaper;
use proptest::prelude::*;

use crate::special_draw::{Step, bins, squares, steps, summary};
use crate::*;

/// Sales by region and item, as in the workbook Excel drew.
const ROWS: [(&str, &str, f64); 8] = [
    ("North", "Tea", 12.0),
    ("North", "दूध", 30.0),
    ("South", "Tea", -8.0),
    ("South", "Bread", 45.0),
    ("West", "दूध", 18.0),
    ("West", "Rice", 27.0),
    ("West", "Oil", 5.0),
    ("East", "Salt", 90.0),
];

fn values() -> Vec<f64> {
    ROWS.iter().map(|r| r.2).collect()
}

fn made(kind: Kind) -> Chart {
    let text = |t: &str| Cell::Text(t.into());
    let names = Data {
        formula: Some("Data!$A$2:$B$9".into()),
        cells: ROWS.iter().map(|r| text(r.1)).collect(),
        format: None,
        levels: 2,
        outer: vec![ROWS.iter().map(|r| text(r.0)).collect()],
    };
    let table = Table {
        labels: Some(Column {
            name: None,
            data: names,
        }),
        columns: vec![Column {
            name: Some(TextSource {
                formula: Some("Data!$C$1".into()),
                text: "Sales".into(),
            }),
            data: Data {
                formula: Some("Data!$C$2:$C$9".into()),
                cells: ROWS.iter().map(|r| Cell::Number(r.2)).collect(),
                format: Some("General".into()),
                levels: 1,
                outer: Vec::new(),
            },
        }],
    };
    let look = Look {
        text_size: 9.0,
        framed: true,
    };
    kind.chart(&table, &look)
}

fn all() -> impl Iterator<Item = Kind> {
    SHEET_KINDS.iter().flat_map(|g| g.1).map(|k| k.0)
}

fn show(c: &Chart) -> Drawing {
    draw(c, &FakeShaper, &Options::default(), 480.0, 288.0)
}

fn bar(d: &Drawing, point: usize) -> Rect {
    let mark = d.marks.iter().find(|m| m.point == point);
    match mark.expect("no such point").place {
        Place::Bar(r) => r,
        other => panic!("{other:?}"),
    }
}

fn cut(v: &[f64], how: &Bins) -> Vec<(String, f64)> {
    let show = |v: f64| format_number(v, "General");
    let list = bins(v, how, &show);
    list.into_iter().map(|b| (b.name, b.value)).collect()
}

fn named(list: &[(&str, f64)]) -> Vec<(String, f64)> {
    list.iter().map(|(n, v)| ((*n).to_owned(), *v)).collect()
}

#[test]
fn a_histogram_has_the_columns_of_excel() {
    let auto = Bins::default();
    assert_eq!(
        cut(&values(), &auto),
        named(&[("[-8, 45]", 7.0), ("(45, 98]", 1.0)])
    );
    let of = |rule, below, above| Bins {
        rule,
        below,
        above,
        closed_left: false,
    };
    assert_eq!(
        cut(&values(), &of(BinRule::Width(20.0), Some(0.0), Some(40.0))),
        named(&[
            ("≤ 0", 1.0),
            ("(0, 20]", 3.0),
            ("(20, 40]", 2.0),
            ("> 40", 2.0)
        ])
    );
    let tenths = [0.1, 0.2, 0.3, 0.4];
    assert_eq!(
        cut(&tenths, &of(BinRule::Width(0.1), None, None)),
        named(&[
            ("[0.1, 0.2]", 2.0),
            ("(0.2, 0.3]", 1.0),
            ("(0.3, 0.4]", 1.0)
        ])
    );
    let left = Bins {
        closed_left: true,
        rule: BinRule::Count(3),
        ..Bins::default()
    };
    assert_eq!(
        cut(&[1.0, 2.0, 3.0, 4.0], &left),
        named(&[("[1, 2)", 1.0), ("[2, 3)", 1.0), ("[3, 4]", 2.0)])
    );
    assert_eq!(cut(&[5.0, 5.0], &auto), named(&[("[5, 6]", 2.0)]));
    assert!(cut(&[], &auto).is_empty());
}

#[test]
fn quarters_are_those_of_excel() {
    let s = summary(values(), false).unwrap();
    assert_eq!(s.quarters, [6.75, 22.5, 41.25]);
    assert_eq!((s.low, s.high, s.mean), (-8.0, 90.0, 27.375));
    let s = summary(values(), true).unwrap();
    assert_eq!(s.quarters, [10.25, 22.5, 33.75]);
    // 90 lies more than one and a half times 23.5 above.
    assert_eq!((s.high, s.outliers), (45.0, vec![90.0]));
    assert_eq!(summary(vec![3.0], false).unwrap().quarters, [3.0; 3]);
    assert_eq!(summary(Vec::new(), false), None);
}

#[test]
fn a_waterfall_goes_on_where_it_was() {
    let cells = [5.0, -8.0, 4.0, 1.0, 2.0].map(Cell::Number).to_vec();
    let d = Data {
        cells,
        ..Data::default()
    };
    let step = |from, to, kind| Some(Step { from, to, kind });
    assert_eq!(
        steps(&d, &[3]),
        [
            step(0.0, 5.0, 0),
            step(5.0, -3.0, 1),
            step(-3.0, 1.0, 0),
            step(0.0, 1.0, 2),
            step(1.0, 3.0, 0),
        ]
    );
    let c = made(Kind::Waterfall);
    let d = show(&c);
    let (third, fourth) = (bar(&d, 2), bar(&d, 3));
    // Down from 42 to 34, then up to 79.
    let unit = third.h / 8.0;
    assert!((fourth.h - 45.0 * unit).abs() < 0.1);
    assert!((third.y + third.h - fourth.y - fourth.h).abs() < 0.1);
    assert_eq!(d.marks.len(), 8);
}

#[test]
fn a_treemap_is_divided_as_excel_does() {
    // East, West, South and North in a box of 388 by 235.
    let list = squares(
        &[90.0, 50.0, 45.0, 42.0],
        Rect::new(221.0, 559.0, 388.0, 235.0),
    );
    let is = |r: Rect, x: f32, y: f32, w: f32, h: f32| {
        let off = [r.x - x, r.y - y, r.w - w, r.h - h];
        assert!(off.iter().all(|d| d.abs() < 1.5), "{r:?}");
    };
    is(list[0], 221.0, 559.0, 154.0, 235.0);
    is(list[1], 375.0, 559.0, 123.0, 163.0);
    is(list[2], 498.0, 559.0, 111.0, 163.0);
    is(list[3], 375.0, 722.0, 234.0, 72.0);
    // What is below zero has no field, and the rest fill the plot.
    let d = show(&made(Kind::Treemap));
    assert_eq!(d.marks.len(), 7);
    let area: f32 = d
        .marks
        .iter()
        .map(|m| bar(&d, m.point))
        .map(|r| (r.w + 1.5) * (r.h + 1.5))
        .sum();
    assert!((area / (d.plot.w * d.plot.h) - 1.0).abs() < 0.01);
}

#[test]
fn a_sunburst_begins_with_the_largest() {
    let d = show(&made(Kind::Sunburst));
    let first = d.marks.iter().find(|m| m.point == 7).unwrap();
    let Place::Slice {
        inner,
        outer,
        start,
        sweep,
        ..
    } = first.place
    else {
        panic!("{first:?}")
    };
    assert_eq!(start, 0.0);
    assert!((sweep - 360.0 * 90.0 / 227.0).abs() < 0.01);
    // Two rings around a hole as wide as one of them.
    assert!((outer / inner - 1.5).abs() < 1e-3);
}

#[test]
fn a_funnel_is_as_wide_as_its_values() {
    let d = show(&made(Kind::Funnel));
    let (tea, salt) = (bar(&d, 0), bar(&d, 7));
    assert!((salt.w - d.plot.w).abs() < 0.1);
    assert!((tea.w / salt.w - 12.0 / 90.0).abs() < 1e-3);
    assert!((tea.x + tea.w / 2.0 - salt.x - salt.w / 2.0).abs() < 0.1);
    assert!(tea.y < salt.y);
    assert_eq!(d.marks.len(), 7);
}

#[test]
fn a_pareto_chart_goes_from_the_most_to_the_least() {
    let d = show(&made(Kind::Pareto));
    // Salt 90, milk 48, bread 45, rice 27, oil 5, tea 4.
    let heights: Vec<f32> = (0..6).map(|i| bar(&d, i).h / bar(&d, 0).h * 90.0).collect();
    for (h, v) in heights.iter().zip([90.0, 48.0, 45.0, 27.0, 5.0, 4.0]) {
        assert!((h - v).abs() < 0.1, "{heights:?}");
    }
}

#[test]
fn every_kind_is_written_and_read_again() {
    for kind in all() {
        let c = made(kind);
        assert_eq!(Kind::of(&c), Some(kind));
        let xml = write(&c);
        let back = read(xml.as_bytes()).unwrap();
        assert_eq!(Kind::of(&back), Some(kind), "{xml}");
        assert_eq!(back.title_shown().as_deref(), Some("Chart Title"));
        assert_eq!(back.legend.is_some(), c.legend.is_some());
        let (old, new) = (&c.plots[0].series[0], &back.plots[0].series[0]);
        assert_eq!(new.values, old.values);
        assert_eq!(new.name, old.name);
        if !matches!(kind, Kind::Histogram) {
            assert_eq!(new.categories, old.categories);
        }
        assert_eq!(write(&back), xml);
        assert_eq!(update(xml.as_bytes(), &back).unwrap(), xml);
        // The same cells as an ordinary kind and back.
        let look = Look {
            text_size: 9.0,
            framed: true,
        };
        let column = Kind::Column(Stacking::Beside).apply(&back, &look);
        assert!(write(&column).contains("<c:barChart>"));
        let again = kind.apply(&column, &look);
        assert_eq!(Kind::of(&again), Some(kind));
        assert_eq!(show(&again).marks.len(), show(&c).marks.len(), "{kind:?}");
    }
}

/// The part Excel wrote for the treemap, which leaves the values to the
/// cells.
const TREEMAP: &str = r#"<cx:chartSpace xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:cx="http://schemas.microsoft.com/office/drawing/2014/chartex"><cx:chartData><cx:data id="0"><cx:strDim type="cat"><cx:f>_xlchart.v1.6</cx:f></cx:strDim><cx:numDim type="size"><cx:f>_xlchart.v1.8</cx:f></cx:numDim></cx:data></cx:chartData><cx:chart><cx:title pos="t" align="ctr" overlay="0" /><cx:plotArea><cx:plotAreaRegion><cx:series layoutId="treemap" uniqueId="{00000000-1F95-47ED-AE24-E6FA3EF884E5}"><cx:tx><cx:txData><cx:f>_xlchart.v1.7</cx:f><cx:v>Sales</cx:v></cx:txData></cx:tx><cx:dataLabels pos="inEnd"><cx:visibility seriesName="0" categoryName="1" value="0" /></cx:dataLabels><cx:dataId val="0" /><cx:layoutPr><cx:parentLabelLayout val="overlapping" /></cx:layoutPr></cx:series></cx:plotAreaRegion></cx:plotArea><cx:legend pos="t" align="ctr" overlay="0" /></cx:chart></cx:chartSpace>"#;

#[test]
fn a_chart_of_excel_takes_its_levels_from_the_cells() {
    let mut c = read(TREEMAP.as_bytes()).unwrap();
    let uses: Vec<_> = c.references().into_iter().map(|r| r.formula).collect();
    assert_eq!(uses, ["_xlchart.v1.7", "_xlchart.v1.6", "_xlchart.v1.8"]);
    let show_number = |v: f64| v.to_string();
    let text = |t: &str| Cell::Text(t.into());
    let names: Vec<Vec<Cell>> = ROWS.iter().map(|r| vec![text(r.0), text(r.1)]).collect();
    let sizes: Vec<Vec<Cell>> = ROWS.iter().map(|r| vec![Cell::Number(r.2)]).collect();
    assert!(c.set_data("_xlchart.v1.6", &names, &show_number));
    assert!(c.set_data("_xlchart.v1.8", &sizes, &show_number));
    let own = made(Kind::Treemap);
    let (a, b) = (&c.plots[0].series[0], &own.plots[0].series[0]);
    let cells = |s: &Series| {
        s.categories
            .as_ref()
            .map(|d| (d.cells.clone(), d.outer.clone()))
    };
    assert_eq!(cells(a), cells(b));
    assert_eq!(a.values.cells, b.values.cells);
    // One cell changes.
    let mut names = names;
    names[7][0] = text("पूर्व");
    c.set_data("_xlchart.v1.6", &names, &show_number);
    let first = c.plots[0].series[0].categories.as_ref().unwrap();
    assert_eq!(first.outer[0][7], text("पूर्व"));
}

proptest! {
    #[test]
    fn any_values_are_drawn(
        v in prop::collection::vec(prop_oneof![any::<f64>(), -100.0..100.0f64, Just(0.0)], 0..40),
        w in 1.0..600.0f32,
        h in 1.0..400.0f32,
    ) {
        for kind in all() {
            let mut c = made(kind);
            c.plots[0].series[0].values.cells = v.iter().map(|v| Cell::Number(*v)).collect();
            draw(&c, &FakeShaper, &Options::default(), w, h);
        }
    }

    #[test]
    fn damaged_parts_never_panic(
        kind in 0usize..7,
        at in 0usize..6000,
        cut in 0usize..40,
        put in prop::collection::vec(any::<u8>(), 0..12),
    ) {
        let mut b = write(&made(all().nth(kind).unwrap())).into_bytes();
        let at = at.min(b.len());
        let end = (at + cut).min(b.len());
        b.splice(at..end, put);
        if let Ok(c) = read(&b) {
            show(&c);
            write(&c);
        }
    }
}

#[test]
#[ignore = "speed"]
fn speed_of_a_hundred_thousand_values() {
    for kind in all() {
        let mut c = made(kind);
        let n = 100_000;
        let s = &mut c.plots[0].series[0];
        s.values.cells = (0..n)
            .map(|i| Cell::Number(((i * 7919) % 10_007) as f64))
            .collect();
        let names = s.categories.as_mut().unwrap();
        names.cells = (0..n).map(|i| Cell::Text(format!("n{i}"))).collect();
        names.outer = vec![
            (0..n)
                .map(|i| Cell::Text(format!("g{}", i / 500)))
                .collect(),
        ];
        let t = std::time::Instant::now();
        show(&c);
        println!("{kind:?}: {:?}", t.elapsed());
    }
}
