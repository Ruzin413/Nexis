use ed_model::slides::{Geometry, LineEnds, Outline, Shape, ShapeId, Transform};
use ed_render::{PathCmd, Point, Rect};
use ed_shapes::{EndKind, EndSize, LineEnd};
use proptest::prelude::*;

use crate::form::*;
use crate::props;

const ARROW: &str = r#"<a:prstGeom prst="rightArrow"><a:avLst><a:gd name="adj1" fmla="val 60000"/><a:gd name="adj2" fmla="val -20000"/></a:avLst></a:prstGeom>"#;

/// A right triangle as PowerPoint writes a freeform.
const DRAWN: &str = r#"<a:custGeom><a:avLst/><a:gdLst><a:gd name="connsiteX0" fmla="*/ 0 w 200"/></a:gdLst><a:ahLst/><a:cxnLst><a:cxn ang="0"><a:pos x="connsiteX0" y="0"/></a:cxn></a:cxnLst><a:rect l="l" t="t" r="r" b="b"/><a:pathLst><a:path w="200" h="100"><a:moveTo><a:pt x="0" y="0"/></a:moveTo><a:lnTo><a:pt x="200" y="100"/></a:lnTo><a:cubicBezTo><a:pt x="150" y="100"/><a:pt x="50" y="100"/><a:pt x="0" y="100"/></a:cubicBezTo><a:close/></a:path></a:pathLst></a:custGeom>"#;

fn shape(geometry: Geometry, form: ed_model::slides::Form) -> Shape {
    let t = Transform::new(0, 0, 952_500, 952_500);
    Shape {
        form,
        ..Shape::geometry(ShapeId(1), t, geometry)
    }
}

#[test]
fn adjust_values_come_back() {
    let (g, form) = read_preset(ARROW);
    assert_eq!(g, Geometry::Preset("rightArrow".into()));
    let want = [("adj1".to_string(), 60_000), ("adj2".to_string(), -20_000)];
    assert_eq!(form.adjusts, want);
    assert_eq!(write(&shape(g, form)), ARROW);
}

#[test]
fn a_drawn_outline_fills_its_frame() {
    let (g, form) = read_custom(DRAWN);
    assert_eq!(g, Geometry::Custom);
    let steps = &form.custom.as_ref().unwrap().geometry;
    let parts = steps.outlines(Rect::new(10.0, 20.0, 100.0, 80.0), &[]);
    assert_eq!(parts.len(), 1);
    let p = Point::new;
    let want = [
        PathCmd::MoveTo(p(10.0, 20.0)),
        PathCmd::LineTo(p(110.0, 100.0)),
        PathCmd::CubicTo(p(85.0, 100.0), p(35.0, 100.0), p(10.0, 100.0)),
        PathCmd::Close,
    ];
    assert_eq!(parts[0].cmds, want);
    assert_eq!(write(&shape(g, form)), DRAWN);
}

#[test]
fn heads_of_lines_are_read_and_changed() {
    let theme = ed_model::doc::Theme::default();
    let slides = std::collections::HashMap::new();
    let ctx = props::Ctx {
        theme: &theme,
        map: Default::default(),
        rels: &[],
        part: "",
        slides: &slides,
    };
    let ln = r#"<a:ln w="12700"><a:prstDash val="dash"/><a:round/><a:headEnd type="oval" w="sm" len="lg"/></a:ln>"#;
    let old = props::read_outline(ln, &ctx).unwrap();
    let dot = LineEnd {
        kind: EndKind::Oval,
        width: EndSize::Small,
        length: EndSize::Large,
    };
    assert_eq!(old.ends.start, dot);
    assert_eq!(old.ends.end, LineEnd::default());
    let new = Outline {
        ends: LineEnds {
            start: LineEnd::default(),
            end: LineEnd {
                kind: EndKind::Triangle,
                ..LineEnd::default()
            },
        },
        ..old.clone()
    };
    assert_eq!(
        props::write_outline(Some(ln), &old, &new).unwrap(),
        r#"<a:ln w="12700"><a:prstDash val="dash"/><a:round/><a:tailEnd type="triangle" w="med" len="med"/></a:ln>"#
    );
}

proptest! {
    #[test]
    fn broken_outlines_do_no_harm(cuts in proptest::collection::vec((0usize..900, ".{0,6}"), 0..6)) {
        for text in [ARROW, DRAWN] {
            let mut s = text.to_string();
            for (at, new) in &cuts {
                let mut at = at % s.len().max(1);
                while !s.is_char_boundary(at) {
                    at -= 1;
                }
                let to = (at..=s.len()).skip(3).find(|i| s.is_char_boundary(*i)).unwrap_or(s.len());
                s.replace_range(at..to, new);
            }
            let _ = read_preset(&s);
            if let Some(c) = read_custom(&s).1.custom {
                c.geometry.outlines(Rect::new(0.0, 0.0, 50.0, 50.0), &[]);
            }
        }
    }
}
