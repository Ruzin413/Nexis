use std::sync::Arc;

use ed_model::doc::Opaque;
use ed_model::history::Document;
use ed_model::slide_ops::SlideOp;
use ed_model::slides::*;
use ed_opc::Package;

use crate::look_tests::check_package;
use crate::open;
use crate::tests::data_file;

const CHART: &str = "<c:chartSpace xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\"><c:chart><c:plotArea/></c:chart></c:chartSpace>";
const FRAME: &str = "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"2\" name=\"Chart 1\"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x=\"100\" y=\"200\"/><a:ext cx=\"3000\" cy=\"4000\"/></p:xfrm><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/chart\"><c:chart xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" r:id=\"\"/></a:graphicData></a:graphic></p:graphicFrame>";

fn part(text: &str) -> ChartPart {
    ChartPart(Arc::from(text.as_bytes()))
}

fn new_chart(p: &mut Presentation) -> Shape {
    let raw: Arc<str> = Arc::from(FRAME);
    let kind = ShapeKind::Opaque(Opaque {
        kind: "chart".into(),
        text: String::new(),
        raw: raw.clone(),
    });
    let mut s = Shape::new(p.new_shape_id(), "Chart 1", kind);
    s.origin = Some(raw);
    s.chart = Some(part(CHART));
    s.chart_data = Some(part("PK one"));
    s
}

fn charts(p: &Presentation, slide: SlideId) -> Vec<&Shape> {
    let all = &p.slide(slide).unwrap().shapes;
    all.iter().filter(|s| s.chart.is_some()).collect()
}

fn text(c: &Option<ChartPart>) -> String {
    String::from_utf8(c.as_ref().unwrap().0.to_vec()).unwrap()
}

#[test]
fn new_charts_bring_their_workbooks() {
    let (mut p, file) = crate::blank().unwrap();
    let slide = p.slide_ids()[0];
    for data in ["PK one", "PK two"] {
        let mut shape = new_chart(&mut p);
        shape.chart_data = Some(part(data));
        let index = p.slide(slide).unwrap().shapes.len();
        p.apply(&SlideOp::InsertShape {
            slide,
            index,
            shape: Box::new(shape),
        })
        .unwrap();
    }
    let saved = file.save(&p).unwrap();
    check_package(&saved);
    let (q, file) = open(&saved).unwrap();
    let slide = q.slide_ids()[0];
    let found = charts(&q, slide);
    let data: Vec<String> = found.iter().map(|s| text(&s.chart_data)).collect();
    assert_eq!(data, ["PK one", "PK two"]);
    for s in &found {
        assert!(text(&s.chart).contains("<c:externalData"));
        assert_eq!(s.transform.unwrap().x, 100);
    }
    let package = Package::open(&saved).unwrap();
    let kind = package.content_type("/ppt/charts/chart2.xml").unwrap();
    assert!(kind.ends_with("drawingml.chart+xml"));
    // Saved again, nothing moves.
    let again = Package::open(&file.save(&q).unwrap()).unwrap();
    assert_eq!(again.part_names(), package.part_names());
}

#[test]
fn a_changed_chart_stays_in_its_part() {
    let bytes = data_file("python-pptx.pptx");
    let (mut p, file) = open(&bytes).unwrap();
    let slide = p.slide_ids()[3];
    let shape = charts(&p, slide)[0].id;
    let before = charts(&p, slide)[0].clone();
    assert!(text(&before.chart).contains("externalData"));
    assert!(before.chart_data.as_ref().unwrap().0.starts_with(b"PK"));
    let xml = text(&before.chart).replace("</c:chart>", "</c:chart><!-- new -->");
    let op = SlideOp::SetChart {
        slide,
        shape,
        chart: Some(part(&xml)),
        data: Some(part("PK new")),
    };
    let back = p.apply(&op).unwrap();
    let saved = file.save(&p).unwrap();
    check_package(&saved);
    let package = Package::open(&saved).unwrap();
    let old = Package::open(&bytes).unwrap();
    assert_eq!(package.part_names(), old.part_names());
    let changed: Vec<&str> = (package.part_names().into_iter())
        .filter(|n| package.part(n) != old.part(n))
        .collect();
    assert_eq!(
        changed,
        [
            "/ppt/charts/chart1.xml",
            "/ppt/embeddings/Microsoft_Excel_Sheet1.xlsx"
        ]
    );
    p.apply(&back).unwrap();
    assert_eq!(charts(&p, slide)[0], &before);
}

#[test]
fn a_pasted_chart_gets_parts_of_its_own() {
    let bytes = data_file("python-pptx.pptx");
    let (mut p, file) = open(&bytes).unwrap();
    let (from, to) = (p.slide_ids()[3], p.slide_ids()[0]);
    for slide in [to, from] {
        let mut copy = charts(&p, from)[0].clone();
        copy.id = p.new_shape_id();
        p.apply(&SlideOp::InsertShape {
            slide,
            index: 0,
            shape: Box::new(copy),
        })
        .unwrap();
    }
    let saved = file.save(&p).unwrap();
    check_package(&saved);
    let (q, _) = open(&saved).unwrap();
    let ids = q.slide_ids().to_vec();
    assert_eq!(charts(&q, ids[0]).len(), 1);
    assert_eq!(charts(&q, ids[3]).len(), 2);
    let own = &charts(&p, from)[0].chart_data;
    for s in charts(&q, ids[0]).into_iter().chain(charts(&q, ids[3])) {
        assert_eq!(&s.chart_data, own);
    }
    let package = Package::open(&saved).unwrap();
    let count = |part: &str| {
        let names = package.part_names();
        names.iter().filter(|n| n.starts_with(part)).count()
    };
    assert_eq!(count("/ppt/charts/chart"), 3);
    assert_eq!(count("/ppt/embeddings/"), 3);
}

#[test]
fn only_charts_take_charts() {
    let (mut p, _) = open(&data_file("python-pptx.pptx")).unwrap();
    let slide = p.slide_ids()[0];
    let shape = p.slide(slide).unwrap().shapes[0].id;
    let op = SlideOp::SetChart {
        slide,
        shape,
        chart: Some(part(CHART)),
        data: None,
    };
    assert_eq!(p.apply(&op), Err(SlideError::NotEditable(shape)));
}
