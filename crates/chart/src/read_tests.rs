use proptest::prelude::*;

use crate::*;

/// The shape Excel writes for a clustered column chart.
pub(crate) const COLUMNS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
<c:date1904 val="0"/><c:chart>
<c:title><c:tx><c:rich><a:bodyPr rot="0"/><a:p><a:pPr><a:defRPr sz="1400" b="0"><a:solidFill><a:schemeClr val="tx1"><a:lumMod val="65000"/><a:lumOff val="35000"/></a:schemeClr></a:solidFill><a:latin typeface="+mn-lt"/></a:defRPr></a:pPr><a:r><a:rPr lang="en-US"/><a:t>Sales &amp; </a:t></a:r><a:r><a:t>costs</a:t></a:r></a:p></c:rich></c:tx><c:overlay val="0"/></c:title>
<c:autoTitleDeleted val="0"/>
<c:plotArea><c:layout/>
<c:barChart><c:barDir val="col"/><c:grouping val="clustered"/><c:varyColors val="0"/>
<c:ser><c:idx val="0"/><c:order val="0"/><c:tx><c:strRef><c:f>Sheet1!$B$1</c:f><c:strCache><c:ptCount val="1"/><c:pt idx="0"><c:v>North</c:v></c:pt></c:strCache></c:strRef></c:tx>
<c:spPr><a:solidFill><a:schemeClr val="accent1"/></a:solidFill><a:ln><a:noFill/></a:ln></c:spPr><c:invertIfNegative val="0"/>
<c:cat><c:strRef><c:f>Sheet1!$A$2:$A$4</c:f><c:strCache><c:ptCount val="3"/><c:pt idx="0"><c:v>काठमाडौँ</c:v></c:pt><c:pt idx="1"><c:v>Pokhara</c:v></c:pt><c:pt idx="2"><c:v>Butwal</c:v></c:pt></c:strCache></c:strRef></c:cat>
<c:val><c:numRef><c:f>Sheet1!$B$2:$B$4</c:f><c:numCache><c:formatCode>General</c:formatCode><c:ptCount val="3"/><c:pt idx="0"><c:v>10</c:v></c:pt><c:pt idx="2"><c:v>30</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser>
<c:ser><c:idx val="1"/><c:order val="1"/><c:tx><c:v>South</c:v></c:tx><c:spPr><a:solidFill><a:srgbClr val="FF8000"/></a:solidFill></c:spPr>
<c:cat><c:strRef><c:f>Sheet1!$A$2:$A$4</c:f></c:strRef></c:cat>
<c:val><c:numRef><c:f>Sheet1!$C$2:$C$4</c:f><c:numCache><c:ptCount val="3"/><c:pt idx="0"><c:v>5</c:v></c:pt><c:pt idx="1"><c:v>#N/A</c:v></c:pt><c:pt idx="2"><c:v>2.5E1</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser>
<c:dLbls><c:showVal val="1"/></c:dLbls><c:gapWidth val="219"/><c:overlap val="-27"/><c:axId val="111"/><c:axId val="222"/></c:barChart>
<c:catAx><c:axId val="111"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="b"/><c:numFmt formatCode="General" sourceLinked="1"/><c:majorTickMark val="none"/><c:crossAx val="222"/><c:crosses val="autoZero"/></c:catAx>
<c:valAx><c:axId val="222"/><c:scaling><c:orientation val="minMax"/><c:max val="40"/><c:min val="0"/></c:scaling><c:axPos val="l"/><c:majorGridlines/><c:title><c:tx><c:rich><a:p><a:r><a:t>Lakhs</a:t></a:r></a:p></c:rich></c:tx></c:title><c:numFmt formatCode="0.0" sourceLinked="0"/><c:crossAx val="111"/><c:crosses val="autoZero"/><c:crossBetween val="between"/><c:majorUnit val="10"/></c:valAx>
</c:plotArea><c:legend><c:legendPos val="b"/></c:legend><c:dispBlanksAs val="gap"/></c:chart></c:chartSpace>"#;

#[test]
fn reads_a_column_chart() {
    let c = read(COLUMNS.as_bytes()).unwrap();
    let title = c.title.as_ref().unwrap();
    assert_eq!(title.text.as_ref().unwrap().text, "Sales & costs");
    assert_eq!(title.style.size, Some(14.0));
    assert_eq!(title.style.font, None);
    assert_eq!(c.legend.as_ref().unwrap().position, LegendPosition::Bottom);
    let plot = &c.plots[0];
    assert_eq!(
        plot.kind,
        PlotKind::Bar {
            horizontal: false,
            grouping: Grouping::Standard,
            gap: 219.0,
            overlap: -27.0
        }
    );
    assert!(plot.labels.as_ref().unwrap().value);
    let s = &plot.series[0];
    assert_eq!(s.name.as_ref().unwrap().text, "North");
    assert_eq!(
        s.categories.as_ref().unwrap().cells[0],
        Cell::Text("काठमाडौँ".into())
    );
    let v = &s.values;
    assert_eq!(
        [v.number(0), v.number(1), v.number(2)],
        [Some(10.0), None, Some(30.0)]
    );
    // An error value is a missing point.
    let v = &plot.series[1].values;
    assert_eq!(
        [v.number(0), v.number(1), v.number(2)],
        [Some(5.0), None, Some(25.0)]
    );
    let Fill::Solid(orange) = &plot.series[1].shape.fill else {
        panic!("no fill")
    };
    assert_eq!(orange.resolve(&Theme::default()), Color(0xFF8000FF));
    let axis = &c.axes[1];
    assert_eq!((axis.min, axis.max), (Some(0.0), Some(40.0)));
    assert_eq!(axis.major_unit, Some(10.0));
    assert_eq!(axis.format.as_deref(), Some("0.0"));
    assert!(axis.major_gridlines.is_some() && !axis.format_linked);
    assert_eq!(
        axis.title.as_ref().unwrap().text.as_ref().unwrap().text,
        "Lakhs"
    );
}

#[test]
fn live_values_replace_stored_ones() {
    let mut c = read(COLUMNS.as_bytes()).unwrap();
    let used: Vec<String> = c.references().into_iter().map(|r| r.formula).collect();
    assert_eq!(
        used,
        [
            "Sheet1!$B$1",
            "Sheet1!$A$2:$A$4",
            "Sheet1!$B$2:$B$4",
            "Sheet1!$C$2:$C$4"
        ]
    );
    let text = |v: f64| format!("{v}");
    let column = |v: &[f64]| v.iter().map(|v| vec![Cell::Number(*v)]).collect::<Vec<_>>();
    assert!(c.set_data("Sheet1!$B$2:$B$4", &column(&[1.0, 2.0, 3.0]), &text));
    assert!(c.set_data("Sheet1!$B$1", &column(&[2026.0]), &text));
    assert!(!c.set_data("Sheet1!$Z$1", &[], &text));
    let s = &c.plots[0].series[0];
    assert_eq!(s.values.number(1), Some(2.0));
    assert_eq!(s.name.as_ref().unwrap().text, "2026");
}

#[test]
fn other_types_are_named_not_refused() {
    let c = read(
        br#"<c:chartSpace><c:chart><c:plotArea><c:radarChart><c:ser><c:val><c:numRef><c:f>S!A1:A3</c:f></c:numRef></c:val></c:ser></c:radarChart></c:plotArea></c:chart></c:chartSpace>"#,
    )
    .unwrap();
    assert!(matches!(c.plots[0].kind, PlotKind::Radar { .. }));
    assert_eq!(c.unsupported().count(), 0);
    assert_eq!(c.references()[0].formula, "S!A1:A3");
    let c = read(
        br#"<cx:chartSpace><cx:chart><cx:plotArea><cx:plotAreaRegion><cx:series layoutId="regionMap"/></cx:plotAreaRegion></cx:plotArea></cx:chart></cx:chartSpace>"#,
    )
    .unwrap();
    assert_eq!(c.unsupported().collect::<Vec<_>>(), ["regionMap"]);
}

#[test]
fn utf16_parts_are_read() {
    let text = COLUMNS.encode_utf16().flat_map(u16::to_le_bytes);
    let bytes: Vec<u8> = [0xFF, 0xFE].into_iter().chain(text).collect();
    assert_eq!(read(&bytes).unwrap(), read(COLUMNS.as_bytes()).unwrap());
}

#[test]
fn hostile_files_are_bounded() {
    assert!(matches!(read(b"<a/>"), Err(Error::NotAChart)));
    let deep = "<c:chartSpace>".to_string() + &"<a>".repeat(100_000);
    assert!(matches!(read(deep.as_bytes()), Err(Error::TooLarge)));
    // One point far away, in many series, must not reserve room for all.
    let ser = r#"<c:ser><c:val><c:numLit><c:ptCount val="4000000000"/><c:pt idx="1000000"><c:v>1</c:v></c:pt><c:pt idx="4000000000"><c:v>1</c:v></c:pt></c:numLit></c:val></c:ser>"#;
    let xml = format!(
        "<c:chartSpace><c:chart><c:plotArea><c:lineChart>{}</c:lineChart></c:plotArea></c:chart></c:chartSpace>",
        ser.repeat(50)
    );
    let c = read(xml.as_bytes()).unwrap();
    let total: usize = c.plots[0].series.iter().map(|s| s.values.cells.len()).sum();
    assert!(total <= 1_500_000);
}

proptest! {
    #[test]
    fn random_bytes_never_panic(b in prop::collection::vec(any::<u8>(), 0..300)) {
        let _ = read(&b);
    }

    #[test]
    fn damaged_charts_never_panic(at in 0usize..5000, cut in 0usize..40, put in prop::collection::vec(any::<u8>(), 0..12)) {
        let mut b = COLUMNS.as_bytes().to_vec();
        let at = at.min(b.len());
        let end = (at + cut).min(b.len());
        b.splice(at..end, put);
        let _ = read(&b);
    }
}
