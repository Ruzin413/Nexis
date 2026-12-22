use super::*;
use crate::history::Document;
use crate::slides::tests::sample;

fn shape(p: &Presentation, slide: SlideId, id: ShapeId) -> &Shape {
    p.slide(slide).unwrap().find_shape(id).unwrap()
}

fn half_wide(fill: bool) -> Rescale {
    Rescale {
        from: SlideSize::WIDESCREEN,
        to: SlideSize {
            width: 6_096_000,
            height: 6_858_000,
        },
        fill,
    }
}

/// The numbers are what PowerPoint made of the same file.
#[test]
fn boxes_go_where_powerpoint_puts_them() {
    let r = Rescale {
        from: SlideSize::WIDESCREEN,
        to: SlideSize::STANDARD,
        fill: false,
    };
    assert_eq!(r.scale(), 0.75);
    // A square in the middle keeps its form and its place about the middle.
    assert_eq!(
        r.place([914_400, 2_743_200, 1_828_800, 1_828_800], false),
        [685_800, 2_914_650, 1_371_600, 1_371_600]
    );
    // The date of the master keeps its share of the slide.
    assert_eq!(
        r.place([457_200, 6_356_351, 2_133_600, 365_125], true),
        [342_900, 6_356_351, 1_600_200, 365_125]
    );
    // 18 point letters became 13.5 points.
    assert_eq!(r.letters(36), 27);
}

#[test]
fn filling_uses_the_larger_change() {
    assert_eq!(half_wide(false).scale(), 0.5);
    assert_eq!(half_wide(true).scale(), 1.0);
    let whole = [0, 0, 12_192_000, 6_858_000];
    assert_eq!(
        half_wide(false).place(whole, false),
        [0, 1_714_500, 6_096_000, 3_429_000]
    );
    assert_eq!(
        half_wide(true).place(whole, false),
        [-3_048_000, 0, 12_192_000, 6_858_000]
    );
}

#[test]
fn everything_follows_and_one_undo_brings_it_back() {
    let s = sample();
    let mut p = s.pres;
    let before = p.clone();
    let from = p.size;
    let to = SlideSize {
        width: from.width / 2,
        height: from.height / 2,
    };
    let op = p.resize_op(to, false).unwrap();
    let back = p.apply(&op).unwrap();
    assert_eq!(p.size, to);
    assert_eq!(p.rescales.len(), 1);
    let (ShapeKind::Table(old), ShapeKind::Table(new)) = (
        &shape(&before, s.slide, s.table).kind,
        &shape(&p, s.slide, s.table).kind,
    ) else {
        panic!("a table")
    };
    assert_eq!(new.columns[0], old.columns[0] / 2);
    assert_eq!(new.rows[0].height, old.rows[0].height / 2);
    // Letters half as large, whether the text says how large or not.
    for id in [s.text_box, s.title, s.body] {
        let size = |p: &Presentation| {
            let loc = TextLoc::shape(s.slide, id);
            let span = p.paragraph(loc, 0).unwrap().text.spans[0].format.clone();
            p.resolve_char(loc, 0, &span).size.unwrap()
        };
        assert_eq!(size(&p), size(&before).div_ceil(2), "{id:?}");
    }
    let redo = p.apply(&back).unwrap();
    assert!(p == before);
    assert!(p.rescales.is_empty());
    assert_eq!(redo, op);
}

#[test]
fn a_size_no_file_can_have_is_refused() {
    let p = sample().pres;
    let to = SlideSize {
        width: 0,
        height: 6_858_000,
    };
    assert!(p.resize_op(to, false).is_err());
}
