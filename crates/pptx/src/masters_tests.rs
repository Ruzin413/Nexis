use ed_model::history::Document;
use ed_model::slide_ops::SlideOp;
use ed_model::slides::*;
use ed_opc::Package;

use crate::look_tests::check_package;
use crate::tests::data_file;
use crate::{PptxFile, open};

fn by_name(p: &Presentation, name: &str) -> LayoutId {
    let l = p.layouts.iter().find(|(_, l)| l.name == name);
    *l.unwrap_or_else(|| panic!("no layout {name}")).0
}

fn run(p: &mut Presentation, ops: Vec<SlideOp>) {
    for op in ops {
        p.apply(&op).unwrap();
    }
}

fn reopen(file: &PptxFile, p: &Presentation) -> (Presentation, String) {
    let saved = file.save(p).unwrap();
    check_package(&saved);
    let package = Package::open(&saved).unwrap();
    let part = package.part("/ppt/slides/slide2.xml").unwrap();
    let text = String::from_utf8(part.to_vec()).unwrap();
    (open(&saved).unwrap().0, text)
}

/// Kind, number and text of the placeholders.
fn holders(s: &Slide) -> Vec<(String, u32, String)> {
    let one = |x: &Shape| {
        let p = x.placeholder.as_ref()?;
        let text = x.text().map(TextBody::to_plain).unwrap_or_default();
        Some((p.kind.name().to_string(), p.index, text))
    };
    s.shapes.iter().filter_map(one).collect()
}

#[test]
fn another_layout_survives_a_file() {
    let (mut p, file) = open(&data_file("powerpoint.pptx")).unwrap();
    let slide = p.slide_ids()[1];
    let before = holders(p.slide(slide).unwrap());
    assert_eq!(before[0].2, "Bullets");
    let to = by_name(&p, "Title Slide");
    let ops = p.layout_ops(slide, to).unwrap();
    run(&mut p, ops);
    let want = holders(p.slide(slide).unwrap());
    let kinds: Vec<&str> = want.iter().map(|h| h.0.as_str()).collect();
    assert_eq!(kinds, ["ctrTitle", "subTitle"]);
    assert_eq!(want[1].2, before[1].2);

    let (back, xml) = reopen(&file, &p);
    let s = back.slide(back.slide_ids()[1]).unwrap();
    assert_eq!(back.layouts[&s.layout].name, "Title Slide");
    assert_eq!(holders(s), want);
    assert!(xml.contains(r#"<p:ph type="ctrTitle"/>"#), "{xml}");
    assert!(xml.contains(r#"<p:ph type="subTitle" idx="1"/>"#), "{xml}");
}

#[test]
fn a_reset_slide_has_no_places_and_no_formatting_of_its_own() {
    let (mut p, file) = open(&data_file("powerpoint.pptx")).unwrap();
    let slide = p.slide_ids()[1];
    let body = p.slide(slide).unwrap().shapes[1].id;
    run(
        &mut p,
        vec![
            SlideOp::SetTransform {
                slide,
                shape: body,
                transform: Some(Transform::new(1000, 1000, 500_000, 500_000)),
            },
            SlideOp::SetFill {
                slide,
                shape: body,
                fill: Some(Fill::None),
            },
        ],
    );
    let (moved, xml) = reopen(&file, &p);
    assert!(xml.contains("<a:off x=\"1000\" y=\"1000\"/>"), "{xml}");
    drop(moved);
    let ops = p.reset_ops(slide).unwrap();
    run(&mut p, ops);
    let (back, xml) = reopen(&file, &p);
    let s = back.slide(back.slide_ids()[1]).unwrap();
    assert!(!xml.contains("<a:off x=\"1000\""), "{xml}");
    assert!(!xml.contains("b=\"1\""), "{xml}");
    assert_eq!((s.shapes[1].transform, &s.shapes[1].fill), (None, &None));
    assert_eq!(
        s.shapes[1].text().unwrap().to_plain(),
        "first point\nsecond क्ष\nthird"
    );
}

#[test]
fn sections_survive_a_file() {
    let (mut p, file) = open(&data_file("powerpoint.pptx")).unwrap();
    let op = p.add_section(2, "भाग & part").unwrap();
    run(&mut p, vec![op]);
    let ops = p.move_section(1, 0).unwrap();
    run(&mut p, ops);
    let (back, _) = reopen(&file, &p);
    let lens = |p: &Presentation| -> Vec<(String, String, usize)> {
        let all = p.sections().into_iter();
        all.map(|(s, r)| (s.name.clone(), s.id.clone(), r.len()))
            .collect()
    };
    assert_eq!(lens(&back), lens(&p));
    assert_eq!(lens(&back)[0].0, "भाग & part");
    assert_eq!(lens(&back)[0].2, 2);
    let title = back.slide(back.slide_ids()[1]).unwrap().title();
    assert_eq!(title.as_deref(), Some("End"));
}
