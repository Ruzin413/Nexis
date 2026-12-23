use ed_model::slides::{Geometry, Transform};
use ed_slides::SlideEditor;
use ed_text::FakeShaper;

use super::*;

fn png() -> Vec<u8> {
    include_bytes!("../../../../assets/brand/nexis-192.png").to_vec()
}

/// Shapes of a slide, written as for another window and read again.
#[test]
fn shapes_travel_with_their_pictures_and_charts() {
    let (pres, base) = ed_pptx::blank().unwrap();
    let mut e = SlideEditor::new(FakeShaper, pres);
    let picture = e.insert_picture(png(), "logo").unwrap();
    let chart = ed_slides::charts::KINDS[0].1[0].0;
    let (chart, data) = crate::deck::chart::begin(chart).unwrap();
    let chart = e.insert_chart(&chart, data).unwrap();
    let slide = e.current_slide().unwrap();
    let mut form = Shape::geometry(
        ShapeId(0),
        Transform::new(1, 2, 300_000, 400_000),
        Geometry::Ellipse,
    );
    form.name = "Round".into();
    e.paste_shapes(&[form]).unwrap();
    let round = e.selected_shapes()[0];
    for (chosen, count) in [(vec![picture, chart, round], 3), (vec![round], 1)] {
        let ask = LeaveSlide {
            mark: String::new(),
            ending: SHAPES,
            pres: Arc::new(e.presentation().clone()),
            slide,
            shapes: chosen,
        };
        for base in [Some(&base), None] {
            let bytes = ask.write(base).unwrap();
            let (theirs, shapes) = shapes_of(&bytes).unwrap();
            assert_eq!(shapes.len(), count);
            if count == 1 {
                assert_eq!(shapes[0].name, "Round");
                assert_eq!(shapes[0].transform.unwrap().width, 300_000);
                continue;
            }
            let key = shapes.iter().flat_map(Shape::media).next().unwrap();
            assert_eq!(theirs.media[key].bytes[..], png()[..]);
            let chart = shapes.iter().find(|s| s.chart.is_some()).unwrap();
            assert!(chart.chart_data.is_some());
        }
    }
    // The whole slide has all of them.
    let ask = LeaveSlide {
        mark: String::new(),
        ending: SLIDE,
        pres: Arc::new(e.presentation().clone()),
        slide,
        shapes: Vec::new(),
    };
    let (theirs, _) = ed_pptx::open(&ask.write(Some(&base)).unwrap()).unwrap();
    assert_eq!(theirs.slide_ids().len(), 1);
    let id = theirs.slide_ids()[0];
    let own = e.presentation().slide(slide).unwrap().shapes.len();
    assert_eq!(theirs.slide(id).unwrap().shapes.len(), own);
}

#[test]
fn a_picture_gets_the_name_it_has_here() {
    let (pres, _) = ed_pptx::blank().unwrap();
    let mut e = SlideEditor::new(FakeShaper, pres);
    e.insert_picture(png(), "logo").unwrap();
    let mut s = e.copy_shapes().remove(0);
    let old = s.media()[0].to_string();
    rename(&mut s, &[(old, "new".to_string())].into());
    assert_eq!(s.media(), ["new"]);
}
