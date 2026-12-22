use proptest::prelude::*;

use crate::read_tests::COLUMNS;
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

/// What a file cannot say apart from its default.
fn settled(mut c: Chart) -> Chart {
    for a in &mut c.axes {
        a.between = (a.kind == AxisKind::Value).then_some(a.between != Some(false));
    }
    c
}

#[test]
fn every_kind_reads_back_as_it_was_written() {
    for kind in all() {
        let c = new(kind);
        let back = read(write(&c).as_bytes()).unwrap();
        for (a, b) in back.plots.iter().zip(&c.plots) {
            assert_eq!(a, b, "{kind:?}");
        }
        assert_eq!(settled(back), settled(c.clone()), "{kind:?}");
        let same = match kind {
            // The same to look at.
            Kind::Radar => Kind::Radar,
            k => k,
        };
        assert_eq!(Kind::of(&c), Some(same));
        assert!(!kind.name().is_empty());
        assert_eq!(c.unsupported().count(), 0);
    }
}

#[test]
fn a_new_chart_names_its_cells() {
    let c = new(Kind::Column(Stacking::Beside));
    let s = &c.plots[0].series[1];
    let name = s.name.as_ref().unwrap();
    assert_eq!(name.formula.as_deref(), Some("Sheet1!$C$1"));
    assert_eq!(name.text, "Series 2");
    assert_eq!(s.values.formula.as_deref(), Some("Sheet1!$C$2:$C$5"));
    let names = s.categories.as_ref().unwrap();
    assert_eq!(names.formula.as_deref(), Some("Sheet1!$A$2:$A$5"));
    assert_eq!(names.cells[3], Cell::Text("Category 4".into()));
    // A bubble takes two columns.
    let c = new(Kind::Bubble);
    let [s] = &c.plots[0].series[..] else {
        panic!();
    };
    let sizes = s.sizes.as_ref().unwrap();
    assert_eq!(sizes.formula.as_deref(), Some("Sheet1!$C$2:$C$4"));
    assert_eq!(sizes.number(0), Some(10.0));
    let t = Table::from_rows(&vec![vec![Cell::Empty; 28]; 3], "बिक्री 'क'");
    let last = t.columns.last().unwrap().data.formula.as_deref();
    assert_eq!(last, Some("'बिक्री ''क'''!$AB$2:$AB$3"));
}

#[test]
fn an_unchanged_chart_keeps_every_byte() {
    let c = read(COLUMNS.as_bytes()).unwrap();
    let same = update(COLUMNS.as_bytes(), &c).unwrap();
    // Only the blanks between elements go.
    let bare = |s: &str| s.replace(['\n', '\r'], "");
    assert_eq!(bare(&same), bare(COLUMNS));
}

/// What Nexis does not know, in every place it may be.
const FANCY: &str = r#"<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:c16="urn:c16"><c:roundedCorners val="1"/><c:style val="7"/><c:chart><c:autoTitleDeleted val="1"/><c:plotArea><c:layout/><c:barChart><c:barDir val="col"/><c:grouping val="clustered"/><c:varyColors val="0"/><c:ser><c:idx val="4"/><c:order val="0"/><c:tx><c:v>A</c:v></c:tx><c:spPr><a:gradFill><a:gsLst><a:gs pos="0"><a:srgbClr val="112233"/></a:gs></a:gsLst></a:gradFill><a:effectLst><a:glow rad="5"/></a:effectLst></c:spPr><c:val><c:numLit><c:ptCount val="2"/><c:pt idx="0"><c:v>1</c:v></c:pt></c:numLit></c:val><c:extLst><c:ext uri="u"><c16:id val="9"/></c:ext></c:extLst></c:ser><c:gapWidth val="50"/><c:serLines/><c:axId val="1"/><c:axId val="2"/></c:barChart><c:catAx><c:axId val="1"/><c:scaling/><c:axPos val="b"/><c:crossAx val="2"/><c:tickMarkSkip val="3"/></c:catAx><c:valAx><c:axId val="2"/><c:scaling/><c:axPos val="l"/><c:crossAx val="1"/><c:dispUnits><c:builtInUnit val="hundreds"/></c:dispUnits></c:valAx></c:plotArea></c:chart><c:externalData r:id="rId3" xmlns:r="r"><c:autoUpdate val="0"/></c:externalData></c:chartSpace>"#;

#[test]
fn a_change_leaves_the_rest_alone() {
    let mut c = read(FANCY.as_bytes()).unwrap();
    let s = &mut c.plots[0].series[0];
    s.values.cells = vec![Cell::Number(5.0), Cell::Number(-0.25)];
    s.name.as_mut().unwrap().text = "नयाँ <x>".into();
    c.axes[1].max = Some(1e20);
    c.legend = Some(Legend::default());
    let out = update(FANCY.as_bytes(), &c).unwrap();
    assert_eq!(read(out.as_bytes()).unwrap(), c);
    for kept in [
        r#"<c:roundedCorners val="1"/><c:style val="7"/>"#,
        r#"<a:gradFill><a:gsLst><a:gs pos="0"><a:srgbClr val="112233"/></a:gs></a:gsLst></a:gradFill><a:effectLst><a:glow rad="5"/></a:effectLst>"#,
        r#"<c16:id val="9"/>"#,
        "<c:serLines/>",
        r#"<c:tickMarkSkip val="3"/>"#,
        r#"<c:builtInUnit val="hundreds"/>"#,
        r#"<c:externalData r:id="rId3""#,
    ] {
        assert!(out.contains(kept), "{kept} is not in {out}");
    }
    assert!(out.contains("<c:max val=\"1E20\"/>"));
    // Another colour: the glow stays, the gradient goes.
    c.plots[0].series[0].shape.fill = Fill::Solid(ChartColor::fixed(0xFF000080));
    let out = update(out.as_bytes(), &c).unwrap();
    assert!(out.contains("<a:glow") && !out.contains("gradFill"));
    assert!(out.contains(r#"<a:srgbClr val="FF0000"><a:alpha val="50196"/>"#));
}

#[test]
fn another_kind_keeps_data_names_and_colours() {
    let mut c = new(Kind::Column(Stacking::Beside));
    let red = Fill::Solid(ChartColor::fixed(0xFF0000FF));
    c.plots[0].series[1].shape.fill = red.clone();
    for kind in all() {
        let new = kind.apply(&c, &LOOK);
        assert_eq!(Kind::of(&new), Some(kind));
        let series: Vec<_> = new.plots.iter().flat_map(|p| &p.series).collect();
        assert_eq!(series.len(), 3);
        assert_eq!(series[1].shape.fill, red);
        assert_eq!(series[2].values, c.plots[0].series[2].values);
        let xml = update(write(&c).as_bytes(), &new).unwrap();
        let back = read(xml.as_bytes()).unwrap();
        assert_eq!(settled(back).plots, settled(new).plots, "{kind:?}");
    }
}

#[test]
fn trends_errors_and_tables_read_back() {
    let mut c = new(Kind::Column(Stacking::Beside));
    c.table = Some(DataTable {
        across: true,
        keys: true,
        ..DataTable::default()
    });
    let s = &mut c.plots[0].series[0];
    for kind in [
        TrendKind::Linear,
        TrendKind::Exponential,
        TrendKind::Logarithmic,
        TrendKind::Power,
        TrendKind::Polynomial(3),
        TrendKind::MovingAverage(2),
    ] {
        s.trends.push(Trend {
            kind,
            forward: 0.5,
            backward: 0.0,
            intercept: None,
            show_equation: true,
            show_fit: false,
            name: Some("रेखा".into()),
            shape: Shape {
                line_width: Some(1.5),
                dash: Dash::RoundDot,
                ..Shape::default()
            },
        });
    }
    s.errors = vec![ErrorBars {
        across: false,
        plus: true,
        minus: false,
        caps: true,
        size: ErrorSize::Custom {
            plus: s.values.clone(),
            minus: Data {
                levels: 1,
                ..Data::default()
            },
        },
        shape: Shape::default(),
    }];
    s.labels = Some(Labels {
        value: true,
        position: Some(LabelPosition::OutsideEnd),
        ..Labels::default()
    });
    s.point_labels.insert(1, None);
    s.point_labels.insert(
        2,
        Some(Labels {
            value: true,
            text: Some("अधिकतम".into()),
            ..Labels::default()
        }),
    );
    let back = read(write(&c).as_bytes()).unwrap();
    assert_eq!(back.plots, c.plots);
    assert_eq!(back.table, c.table);
}

proptest! {
    #[test]
    fn changing_a_damaged_part_never_panics(
        at in any::<usize>(),
        junk in proptest::collection::vec(any::<char>(), 0..8),
        cut in 0usize..60,
        kind in 0usize..50,
    ) {
        let mut from = at % FANCY.len();
        while !FANCY.is_char_boundary(from) {
            from -= 1;
        }
        let mut to = (from + cut).min(FANCY.len());
        while !FANCY.is_char_boundary(to) {
            to += 1;
        }
        let junk: String = junk.into_iter().collect();
        let bad = format!("{}{junk}{}", &FANCY[..from], &FANCY[to..]);
        if let Ok(c) = read(bad.as_bytes()) {
            let kind = all().nth(kind % all().count()).unwrap();
            let c = kind.apply(&c, &LOOK);
            let out = update(bad.as_bytes(), &c).unwrap();
            read(out.as_bytes()).unwrap();
        }
    }
}
