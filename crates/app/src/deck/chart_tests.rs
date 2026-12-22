use ed_slides::SlideEditor;
use ed_text::FakeShaper;

use super::*;

fn editor() -> (SlideEditor<FakeShaper>, ed_pptx::PptxFile) {
    let (pres, file) = ed_pptx::blank().unwrap();
    (SlideEditor::new(FakeShaper, pres), file)
}

#[test]
fn a_new_chart_and_its_numbers_come_back_from_the_file() {
    let (mut e, file) = editor();
    let kind = Kind::Column(charts::Stacking::Beside);
    let (xml, data) = begin(kind).unwrap();
    let id = e.insert_chart(&xml, data).unwrap();
    assert_eq!(e.selected_chart().unwrap().id, id);
    let bytes = file.save(e.presentation()).unwrap();
    let (pres, _) = ed_pptx::open(&bytes).unwrap();
    let mut shapes = pres
        .slide_ids()
        .iter()
        .flat_map(|s| &pres.slide(*s).unwrap().shapes);
    let shape = shapes.find(|s| s.chart.is_some()).unwrap();
    let chart = charts::read(&shape.chart.as_ref().unwrap().0).unwrap();
    assert_eq!(Kind::of(&chart), Some(kind));
    let (wb, _) = ed_xlsx::open(&shape.chart_data.as_ref().unwrap().0).unwrap();
    let cell = |row, col| wb.sheets[0].cells[&CellRef { row, col }].value.clone();
    assert_eq!(cell(1, 0), CellValue::Text("Category 1".into()));
    assert_eq!(cell(1, 1), CellValue::Number(4.3));
    // The chart takes its numbers from those cells.
    let values = &chart.plots[0].series[0].values;
    assert_eq!(values.formula.as_deref(), Some("Sheet1!$B$2:$B$5"));
    e.undo();
    assert!(e.selected_chart().is_none());
}

#[test]
fn other_numbers_are_one_undo_step() {
    let (mut e, _) = editor();
    let kind = Kind::Column(charts::Stacking::Beside);
    let (xml, data) = begin(kind).unwrap();
    let id = e.insert_chart(&xml, data.clone()).unwrap();
    let slide = e.current_slide().unwrap();
    let old = e.selected_chart().unwrap().chart.clone().unwrap();
    let mut chart = charts::read(xml.as_bytes()).unwrap();
    for v in [9.0, 10.0] {
        chart.plots[0].series[0].values.cells[0] = charts::Cell::Number(v);
        let xml = charts::update(&old.0, &chart).unwrap();
        let part = ChartPart(Arc::from(xml.as_bytes()));
        let data = Some(ChartPart(data.clone().into()));
        e.set_chart(slide, id, part, data, Some(7)).unwrap();
    }
    let shown = |e: &SlideEditor<FakeShaper>| {
        let c = charts::read(&e.selected_chart().unwrap().chart.as_ref().unwrap().0).unwrap();
        c.plots[0].series[0].values.number(0)
    };
    assert_eq!(shown(&e), Some(10.0));
    e.undo();
    assert_eq!(shown(&e), Some(4.3));
}

/// A slide with every kind, to be opened in PowerPoint:
/// `ED_CHART_DECK=out.pptx`.
#[test]
#[ignore]
fn every_kind_in_a_file() {
    let Ok(to) = std::env::var("ED_CHART_DECK") else {
        return;
    };
    let (mut e, file) = editor();
    let blank = e.layouts().iter().position(|l| l.1 == "Blank").unwrap_or(0);
    for (kind, name) in KINDS.iter().flat_map(|g| g.1) {
        let layout = e.layouts()[blank].0;
        e.add_slide(layout).unwrap();
        let (xml, data) = begin(*kind).unwrap();
        e.insert_chart(&xml, data).unwrap();
        println!("{} {name}", e.slide_count());
    }
    std::fs::write(to, file.save(e.presentation()).unwrap()).unwrap();
}
