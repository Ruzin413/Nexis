use super::*;
use crate::doc::{Align, Color};
use crate::history::Document;
use crate::slides::tests::sample;

fn holder(p: &mut Presentation, kind: PlaceholderKind, index: u32, text: &str) -> Shape {
    let mut s = Shape::text_box(p.new_shape_id(), Transform::new(10, 20, 300, 40), text);
    s.placeholder = Some(Placeholder { kind, index });
    s
}

struct Pages {
    pres: Presentation,
    master: MasterId,
    layout: LayoutId,
    slide: SlideId,
    /// The title and the text of the slide.
    text: [TextLoc; 2],
}

/// A master with a title and two levels of text, a layout that has both,
/// and a slide with that layout.
fn pages() -> Pages {
    let mut pres = sample().pres;
    let master = *pres.masters.keys().next().unwrap();
    let title = holder(&mut pres, PlaceholderKind::Title, 0, "Click to edit");
    let mut body = holder(&mut pres, PlaceholderKind::Body, 1, "First level");
    if let ShapeKind::Auto(a) = &mut body.kind {
        let mut second = SlidePara::new("दोस्रो level");
        second.format.level = Some(1);
        a.text.as_mut().unwrap().paragraphs.push(second);
    }
    pres.masters.get_mut(&master).unwrap().shapes = vec![title, body];
    let mut shapes = vec![
        holder(&mut pres, PlaceholderKind::Title, 0, "Click to edit"),
        holder(&mut pres, PlaceholderKind::Body, 1, "First level"),
    ];
    for s in &mut shapes {
        s.transform = None;
    }
    let layout = pres
        .add_layout(Layout {
            name: "Title and Content".into(),
            kind: Some("obj".into()),
            master,
            background: Background::Inherit,
            shapes,
            show_master_shapes: true,
            color_map: None,
            source: None,
        })
        .unwrap();
    let mut s = Slide::new(layout);
    s.shapes = vec![
        holder(&mut pres, PlaceholderKind::Title, 0, "Head"),
        holder(&mut pres, PlaceholderKind::Body, 1, "Text"),
    ];
    for x in &mut s.shapes {
        x.transform = None;
    }
    let ids = [s.shapes[0].id, s.shapes[1].id];
    let slide = pres.push_slide(s).unwrap();
    Pages {
        pres,
        master,
        layout,
        slide,
        text: ids.map(|id| TextLoc::shape(slide, id)),
    }
}

fn on_page(deck: &Presentation, page: u64, n: usize) -> TextLoc {
    let slide = SlideId(page);
    TextLoc::shape(slide, deck.slide(slide).unwrap().shapes[n].id)
}

fn color(deck: &mut Presentation, loc: TextLoc, para: usize, rgb: u32) {
    let len = deck.paragraph(loc, para).unwrap().text.text.len();
    deck.apply(&SlideOp::FormatText {
        at: loc.at(para, 0),
        len,
        props: vec![CharProp::Color(Some(Color::Rgb(rgb)))],
    })
    .unwrap();
}

#[test]
fn every_page_is_a_slide_that_looks_like_it() {
    let p = pages();
    let deck = p.pres.master_deck();
    assert_eq!(deck.slide_ids()[0].0, p.master.0);
    assert_eq!(deck.slide_ids().len(), 1 + p.pres.layouts.len());
    let page = SlideId(p.layout.0);
    assert_eq!(p.pres.master_page(page), Some(MasterPage::Layout(p.layout)));
    let title = on_page(&deck, p.layout.0, 0);
    // It has no place of its own, so the master's.
    let place = deck.shape_transform(page, title.shape);
    assert_eq!(place, Some(Transform::new(10, 20, 300, 40)));
    assert_eq!(p.pres.take_master_deck(&deck), None);
}

#[test]
fn a_color_on_the_master_goes_to_every_slide_and_back() {
    let mut p = pages();
    let start = p.pres.clone();
    let mut deck = p.pres.master_deck();
    let title = on_page(&deck, p.master.0, 0);
    color(&mut deck, title, 0, 0x112233);
    let body = on_page(&deck, p.master.0, 1);
    color(&mut deck, body, 1, 0x445566);
    let op = p.pres.take_master_deck(&deck).unwrap();
    let back = p.pres.apply(&op).unwrap();
    let [title, body] = p.text;
    let shown = |p: &Presentation, loc: TextLoc, level| {
        p.resolve_char(loc, level, &CharFormat::default()).color
    };
    assert_eq!(shown(&p.pres, title, 0), Some(Color::Rgb(0x112233)));
    assert_eq!(shown(&p.pres, body, 1), Some(Color::Rgb(0x445566)));
    assert_ne!(shown(&p.pres, body, 0), Some(Color::Rgb(0x445566)));
    // The text on the master itself has nothing of its own any more.
    let m = &p.pres.masters[&p.master];
    let own = &m.shapes[0].text().unwrap().paragraphs[0].text.spans[0];
    assert_eq!(own.format.color, None);
    assert_eq!(p.pres.take_master_deck(&p.pres.master_deck()), None);
    p.pres.apply(&back).unwrap();
    assert!(p.pres == start);
}

#[test]
fn a_layout_changes_only_its_own_slides() {
    let mut p = pages();
    let mut deck = p.pres.master_deck();
    let title = on_page(&deck, p.layout.0, 0);
    let to = Transform::new(50, 60, 700, 80);
    let slide = title.slide;
    deck.apply(&SlideOp::SetTransform {
        slide,
        shape: title.shape,
        transform: Some(to),
    })
    .unwrap();
    deck.apply(&SlideOp::FormatParagraph {
        loc: title,
        para: 0,
        props: vec![SlideParaProp::Align(Some(Align::Center))],
    })
    .unwrap();
    let op = p.pres.take_master_deck(&deck).unwrap();
    p.pres.apply(&op).unwrap();
    let [own, _] = p.text;
    assert_eq!(p.pres.shape_transform(p.slide, own.shape), Some(to));
    assert_eq!(p.pres.para_format(own, 0).unwrap().align, Align::Center);
    let m = &p.pres.masters[&p.master];
    assert_eq!(
        m.title_style.level(0).and_then(|l| l.para.align.clone()),
        None
    );
    assert_eq!(m.shapes[0].transform, Some(Transform::new(10, 20, 300, 40)));
}

#[test]
fn layouts_are_copied_moved_and_taken_away() {
    let mut p = pages();
    let start = p.pres.clone();
    let count = p.pres.layouts.len();
    let mut deck = p.pres.master_deck();
    let op = deck.duplicate_slide(SlideId(p.layout.0)).unwrap();
    deck.apply(&op).unwrap();
    let back = {
        let op = p.pres.take_master_deck(&deck).unwrap();
        p.pres.apply(&op).unwrap()
    };
    assert_eq!(p.pres.layouts.len(), count + 1);
    let listed = p.pres.masters[&p.master].layouts.clone();
    let at = listed.iter().position(|l| *l == p.layout).unwrap();
    let copy = listed[at + 1];
    assert_eq!(p.pres.layouts[&copy].name, "1_Title and Content");
    // The one a slide uses stays, the copy goes.
    let mut deck = p.pres.master_deck();
    for id in [p.layout, copy] {
        let id = SlideId(id.0);
        deck.apply(&SlideOp::DeleteSlide { id }).unwrap();
    }
    let op = p.pres.take_master_deck(&deck).unwrap();
    let again = p.pres.apply(&op).unwrap();
    assert!(p.pres == start);
    p.pres.apply(&again).unwrap();
    assert!(p.pres.layouts.contains_key(&copy));
    p.pres.apply(&back).unwrap();
    assert!(p.pres == start);
}

#[test]
fn a_wrong_change_leaves_everything_as_it_was() {
    let mut p = pages();
    let start = p.pres.clone();
    let gone = MasterPages {
        layouts: vec![(p.layout, None)],
        ..MasterPages::default()
    };
    let r = p.pres.apply(&SlideOp::SetPages(Box::new(gone)));
    assert!(r.is_err());
    assert!(p.pres == start);
}
