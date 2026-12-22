use super::*;
use ed_model::history::Document;
use ed_model::slide_ops::SlideOp;

fn all() -> ShowSettings {
    ShowSettings {
        kind: ShowKind::Kiosk,
        range: ShowRange::Custom(4),
        again: true,
        narration: false,
        animation: false,
        timings: false,
        pen: Color::Rgb(0x00B050),
        shows: vec![CustomShow {
            id: 4,
            name: "छोटो & \"short\"".into(),
            slides: Vec::new(),
        }],
    }
}

#[test]
fn settings_come_back_and_the_rest_stays() {
    let text = EMPTY.replace(
        "</p:presentationPr>",
        r#"<p:prnPr/><p:showPr loop="1"><p:present/><p:extLst><p:ext uri="{X}"/></p:extLst></p:showPr><p:clrMru/></p:presentationPr>"#,
    );
    let new = write_settings(&text, &all()).unwrap();
    assert!(new.contains(r#"<p:prnPr/><p:showPr loop="1" showNarration="0" showAnimation="0" useTimings="0"><p:kiosk/><p:custShow id="4"/><p:penClr><a:srgbClr val="00B050"/></p:penClr><p:extLst><p:ext uri="{X}"/></p:extLst></p:showPr><p:clrMru/>"#), "{new}");
    let mut back = ShowSettings {
        shows: all().shows,
        ..ShowSettings::default()
    };
    read_settings(&new, &mut back).unwrap();
    assert_eq!(back, all());
    // Into a part without any.
    let new = write_settings(EMPTY, &ShowSettings::default()).unwrap();
    let mut back = all();
    read_settings(&new, &mut back).unwrap();
    assert_eq!((back.kind, back.range, back.again), Default::default());
}

#[test]
fn custom_shows_are_saved_with_the_presentation() {
    let (mut p, file) = crate::blank().unwrap();
    let layout = *p.layouts.keys().next().unwrap();
    for i in 1..4 {
        let op = p.add_slide(layout, i).unwrap();
        p.apply(&op).unwrap();
    }
    let ids = p.slide_ids().to_vec();
    let mut show = all();
    show.shows[0].slides = vec![ids[2], ids[0], ids[2]];
    let undo = p.apply(&SlideOp::SetShow(Box::new(show))).unwrap();
    // A hidden or repeated slide of a custom show is shown.
    assert_eq!(p.show_order(p.show.range), [2, 0, 2]);
    assert_eq!(p.show_order(ShowRange::Slides(2, 9)), [1, 2, 3]);
    let bytes = file.save(&p).unwrap();
    let (mut q, saved) = crate::open(&bytes).unwrap();
    assert_eq!(q.show_order(q.show.range), [2, 0, 2]);
    let shows = |p: &ed_model::slides::Presentation| {
        let mut s = p.show.clone();
        s.shows[0].slides.clear();
        s
    };
    assert_eq!(shows(&q), all());
    // Without the slide, and then without the show.
    let id = q.slide_ids()[2];
    q.apply(&SlideOp::DeleteSlide { id }).unwrap();
    let (r, _) = crate::open(&saved.save(&q).unwrap()).unwrap();
    assert_eq!(r.show_order(r.show.range), [0]);
    p.apply(&undo).unwrap();
    let (r, _) = crate::open(&file.save(&p).unwrap()).unwrap();
    assert_eq!(r.show, ShowSettings::default());
}
