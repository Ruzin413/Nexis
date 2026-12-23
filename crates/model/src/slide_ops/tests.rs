use std::sync::Arc;

use proptest::prelude::*;

use super::*;
use crate::doc::{Align, Color};
use crate::history::History;
use crate::slides::tests::{Sample, sample};
use crate::suggest::{SuggestError, Suggestions};

fn texts(p: &Presentation, loc: TextLoc) -> Vec<String> {
    p.text(loc)
        .unwrap()
        .paragraphs
        .iter()
        .map(|x| x.text.text.clone())
        .collect()
}

#[test]
fn add_duplicate_move_and_delete_slides() {
    let Sample {
        mut pres,
        slide,
        layout,
        ..
    } = sample();
    let original = pres.clone();
    let op = pres.add_slide(layout, 1).unwrap();
    pres.apply(&op).unwrap();
    let added = pres.slide_ids()[1];
    let s = pres.slide(added).unwrap();
    // Title and body placeholders, empty, positioned by the layout.
    assert_eq!(s.shapes.len(), 2);
    assert_eq!(s.layout, layout);
    assert!(s.shapes.iter().all(|x| x.transform.is_none()));
    assert_eq!(
        pres.shape_transform(added, s.shapes[1].id).unwrap().x,
        1_000_000
    );
    // It joins the first section, after the slide before it.
    assert_eq!(pres.sections()[0].1, 0..2);

    let dup = pres.duplicate_slide(slide).unwrap();
    pres.apply(&dup).unwrap();
    let copy = pres.slide_ids()[1];
    assert_ne!(copy, slide);
    let (a, b) = (pres.slide(slide).unwrap(), pres.slide(copy).unwrap());
    assert_eq!(a.shapes.len(), b.shapes.len());
    assert!(a.shapes.iter().zip(&b.shapes).all(|(x, y)| x.id != y.id));
    assert_eq!(b.title().as_deref(), Some("Hello नमस्ते"));

    // Move the first slide to the end: it joins the last section.
    let op = pres.move_slide_op(slide, 3).unwrap();
    pres.apply(&op).unwrap();
    assert_eq!(pres.slide_ids()[3], slide);
    assert_eq!(pres.section_of(3), Some(1));
    assert_eq!(pres.sections()[0].1, 0..2);

    for id in pres.slide_ids().to_vec() {
        if id != slide {
            pres.apply(&SlideOp::DeleteSlide { id }).unwrap();
        }
    }
    assert_eq!(pres.slide_ids(), &[slide]);
    assert_eq!(pres.sections()[0].1, 0..0);
    assert_eq!(pres.sections()[1].1, 0..1);
    assert_ne!(pres, original);
}

#[test]
fn moving_slides_and_shapes_through_history() {
    let Sample {
        mut pres,
        slide,
        text_box,
        chart,
        ..
    } = sample();
    let original = pres.clone();
    let mut h = History::new();
    let t = Transform {
        rotation: 5_400_000,
        flip_h: true,
        ..Transform::new(10, 20, 30, 40)
    };
    h.apply(
        &mut pres,
        "move",
        &SlideOp::SetTransform {
            slide,
            shape: chart,
            transform: Some(t),
        },
    )
    .unwrap();
    assert_eq!(pres.shape_transform(slide, chart), Some(t));
    h.apply(
        &mut pres,
        "to back",
        &SlideOp::ReorderShape {
            slide,
            shape: chart,
            index: 0,
        },
    )
    .unwrap();
    assert_eq!(pres.slide(slide).unwrap().shapes[0].id, chart);
    // A chart keeps its own look: no fill or outline.
    assert_eq!(
        pres.apply(&SlideOp::SetFill {
            slide,
            shape: chart,
            fill: Some(Fill::None),
        }),
        Err(SlideError::NotEditable(chart))
    );
    h.apply(
        &mut pres,
        "fill",
        &SlideOp::SetFill {
            slide,
            shape: text_box,
            fill: Some(Fill::Solid(Color::Rgb(0x00FF00))),
        },
    )
    .unwrap();
    assert_eq!(pres.shape_fill(slide, text_box), Paint::Solid(0x00FF00));
    h.apply(
        &mut pres,
        "outline",
        &SlideOp::SetOutline {
            slide,
            shape: text_box,
            outline: Some(Outline {
                width: Some(25_400),
                fill: Some(Fill::None),
                ..Outline::default()
            }),
        },
    )
    .unwrap();
    assert_eq!(pres.shape_outline(slide, text_box), (Paint::None, 25_400));
    h.apply(
        &mut pres,
        "delete",
        &SlideOp::DeleteShape {
            slide,
            shape: chart,
        },
    )
    .unwrap();
    assert!(pres.shape(slide, chart).is_none());
    while h.undo(&mut pres).unwrap() {}
    assert_eq!(pres, original);
    // A negative size is refused.
    assert!(matches!(
        pres.apply(&SlideOp::SetTransform {
            slide,
            shape: chart,
            transform: Some(Transform::new(0, 0, -1, 5)),
        }),
        Err(SlideError::BadSize(-1, 5))
    ));
}

#[test]
fn typing_splitting_and_formatting_text() {
    let Sample {
        mut pres,
        slide,
        body,
        table,
        ..
    } = sample();
    let original = pres.clone();
    let loc = TextLoc::shape(slide, body);
    let mut h = History::new();
    h.apply(
        &mut pres,
        "type",
        &SlideOp::InsertText {
            at: loc.at(1, "second ".len()),
            text: RichText::plain("नेपाली ", CharFormat::default()),
        },
    )
    .unwrap();
    assert_eq!(texts(&pres, loc)[1], "second नेपाली क्ष");
    // Enter in the middle of the first paragraph; the new paragraph keeps
    // the first's format.
    h.apply(
        &mut pres,
        "split",
        &SlideOp::SplitParagraph {
            at: loc.at(0, 3),
            format: None,
        },
    )
    .unwrap();
    assert_eq!(texts(&pres, loc), ["fir", "st", "second नेपाली क्ष"]);
    assert!(pres.char_format(loc.at(1, 0)).unwrap().bold);
    h.apply(
        &mut pres,
        "level",
        &SlideOp::FormatParagraph {
            loc,
            para: 1,
            props: vec![
                SlideParaProp::Level(Some(1)),
                SlideParaProp::Align(Some(Align::Right)),
            ],
        },
    )
    .unwrap();
    assert_eq!(pres.char_format(loc.at(1, 0)).unwrap().size, 48);
    assert_eq!(pres.para_format(loc, 1).unwrap().align, Align::Right);
    assert_eq!(
        pres.apply(&SlideOp::FormatParagraph {
            loc,
            para: 1,
            props: vec![SlideParaProp::Level(Some(9))],
        }),
        Err(SlideError::BadLevel(9))
    );
    h.apply(
        &mut pres,
        "italic",
        &SlideOp::FormatText {
            at: loc.at(2, 0),
            len: "second".len(),
            props: vec![CharProp::Italic(Some(true))],
        },
    )
    .unwrap();
    assert!(pres.char_format(loc.at(2, 0)).unwrap().italic);
    assert!(!pres.char_format(loc.at(2, 7)).unwrap().italic);
    h.apply(&mut pres, "join", &SlideOp::JoinParagraph { loc, para: 1 })
        .unwrap();
    assert_eq!(texts(&pres, loc), ["fir", "stsecond नेपाली क्ष"]);
    let cell = TextLoc::cell(slide, table, 1, 1);
    h.apply(
        &mut pres,
        "cell",
        &SlideOp::InsertText {
            at: cell.at(0, 0),
            text: RichText::plain("b2", CharFormat::default()),
        },
    )
    .unwrap();
    assert_eq!(texts(&pres, cell), ["b2"]);
    // Deleting inside a conjunct's bytes is refused.
    assert!(matches!(
        pres.apply(&SlideOp::DeleteText {
            at: TextLoc::cell(slide, table, 1, 0).at(0, 4),
            len: 1,
        }),
        Err(SlideError::BadOffset { .. })
    ));
    while h.undo(&mut pres).unwrap() {}
    assert_eq!(pres, original);
    while h.redo(&mut pres).unwrap() {}
    assert_eq!(texts(&pres, cell), ["b2"]);
}

#[test]
fn set_text_and_text_less_shapes() {
    let Sample {
        mut pres,
        slide,
        picture,
        table,
        chart,
        ..
    } = sample();
    let id = pres.new_shape_id();
    let rect = Shape::geometry(id, Transform::new(0, 0, 100, 100), Geometry::Ellipse);
    pres.apply(&SlideOp::InsertShape {
        slide,
        index: 6,
        shape: Box::new(rect),
    })
    .unwrap();
    let loc = TextLoc::shape(slide, id);
    assert!(matches!(
        pres.apply(&SlideOp::InsertText {
            at: loc.at(0, 0),
            text: RichText::plain("x", CharFormat::default()),
        }),
        Err(SlideError::NoText(_))
    ));
    let inv = pres
        .apply(&SlideOp::SetText {
            loc,
            body: Some(Box::new(TextBody::plain("in a circle"))),
        })
        .unwrap();
    assert_eq!(texts(&pres, loc), ["in a circle"]);
    pres.apply(&inv).unwrap();
    assert!(pres.text(loc).is_none());
    for shape in [picture, chart] {
        assert!(matches!(
            pres.apply(&SlideOp::SetText {
                loc: TextLoc::shape(slide, shape),
                body: None,
            }),
            Err(SlideError::NoText(_))
        ));
    }
    assert_eq!(
        pres.apply(&SlideOp::SetText {
            loc: TextLoc::cell(slide, table, 0, 0),
            body: None,
        }),
        Err(SlideError::EmptyBody)
    );
    assert_eq!(
        pres.apply(&SlideOp::InsertShape {
            slide,
            index: 0,
            shape: Box::new(Shape::geometry(id, Transform::default(), Geometry::Rect)),
        }),
        Err(SlideError::IdInUse(id.0))
    );
}

#[test]
fn suggestions_conflict_with_changed_shapes() {
    let Sample {
        mut pres,
        slide,
        title,
        ..
    } = sample();
    let mut h = History::new();
    let mut sug = Suggestions::new();
    let loc = TextLoc::shape(slide, title);
    let id = sug
        .propose(
            &mut pres,
            "shorter title",
            "AI",
            vec![SlideOp::DeleteText {
                at: loc.at(0, 0),
                len: "Hello ".len(),
            }],
        )
        .unwrap();
    assert_eq!(texts(&pres, loc), ["Hello नमस्ते"]);
    h.apply(
        &mut pres,
        "type",
        &SlideOp::InsertText {
            at: loc.at(0, 0),
            text: RichText::plain("!", CharFormat::default()),
        },
    )
    .unwrap();
    assert!(matches!(
        sug.accept(id, &mut pres, &mut h),
        Err(SuggestError::Conflict(_))
    ));
    h.undo(&mut pres).unwrap();
    sug.accept(id, &mut pres, &mut h).unwrap();
    assert_eq!(texts(&pres, loc), ["नमस्ते"]);
}

// ---------------------------------------------------------------------------
// Random operations

#[derive(Clone, Debug)]
enum Action {
    Look(usize, usize, u8),
    AddSlide(usize, bool),
    Duplicate(usize),
    DeleteSlide(usize),
    MoveSlide(usize, usize),
    Background(usize, bool),
    Hidden(usize),
    AddShape(usize, u8),
    DeleteShape(usize, usize),
    Reorder(usize, usize, usize),
    Transform(usize, usize, i32),
    Fill(usize, usize, u8),
    Outline(usize, usize, bool),
    Insert(usize, usize, usize, &'static str),
    Delete(usize, usize, usize, usize),
    Format(usize, usize, usize, usize),
    ParaFormat(usize, usize, u8),
    End(usize, usize),
    Split(usize, usize, usize),
    Join(usize, usize),
    SetText(usize, usize, bool),
}

const SNIPPETS: [&str; 5] = ["a", "नमस्ते", "क्ष ", "😀\n", "\tx"];

fn action() -> impl Strategy<Value = Action> {
    let n = || 0usize..12;
    prop_oneof![
        (n(), n(), any::<u8>()).prop_map(|(k, j, v)| Action::Look(k, j, v)),
        (n(), any::<bool>()).prop_map(|(a, b)| Action::AddSlide(a, b)),
        n().prop_map(Action::Duplicate),
        n().prop_map(Action::DeleteSlide),
        (n(), n()).prop_map(|(a, b)| Action::MoveSlide(a, b)),
        (n(), any::<bool>()).prop_map(|(a, b)| Action::Background(a, b)),
        n().prop_map(Action::Hidden),
        (n(), any::<u8>()).prop_map(|(a, b)| Action::AddShape(a, b)),
        (n(), n()).prop_map(|(a, b)| Action::DeleteShape(a, b)),
        (n(), n(), n()).prop_map(|(a, b, c)| Action::Reorder(a, b, c)),
        (n(), n(), -500i32..500).prop_map(|(a, b, c)| Action::Transform(a, b, c)),
        (n(), n(), any::<u8>()).prop_map(|(a, b, c)| Action::Fill(a, b, c)),
        (n(), n(), any::<bool>()).prop_map(|(a, b, c)| Action::Outline(a, b, c)),
        (n(), n(), n(), 0usize..5).prop_map(|(a, b, c, d)| Action::Insert(a, b, c, SNIPPETS[d])),
        (n(), n(), n(), n()).prop_map(|(a, b, c, d)| Action::Delete(a, b, c, d)),
        (n(), n(), n(), n()).prop_map(|(a, b, c, d)| Action::Format(a, b, c, d)),
        (n(), n(), any::<u8>()).prop_map(|(a, b, c)| Action::ParaFormat(a, b, c)),
        (n(), n()).prop_map(|(a, b)| Action::End(a, b)),
        (n(), n(), n()).prop_map(|(a, b, c)| Action::Split(a, b, c)),
        (n(), n()).prop_map(|(a, b)| Action::Join(a, b)),
        (n(), n(), any::<bool>()).prop_map(|(a, b, c)| Action::SetText(a, b, c)),
    ]
}

/// Every place with text on a slide: shapes' own text and table cells.
fn text_locs(p: &Presentation, slide: SlideId) -> Vec<TextLoc> {
    let mut out = Vec::new();
    for s in &p.slide(slide).unwrap().shapes {
        match &s.kind {
            ShapeKind::Auto(_) => out.push(TextLoc::shape(slide, s.id)),
            ShapeKind::Table(t) => {
                for r in 0..t.rows.len() {
                    for c in 0..t.columns.len() {
                        out.push(TextLoc::cell(slide, s.id, r, c));
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// A character boundary of `text` picked by `k`; may be past the end on
/// purpose, to exercise refusals.
fn boundary(text: &str, k: usize) -> usize {
    let mut b: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    b.push(text.len());
    if k == 11 {
        // Inside a character, or past the end.
        return text.len() + 1;
    }
    b[k % b.len()]
}

fn concrete(p: &mut Presentation, a: &Action, layouts: &[LayoutId]) -> Option<SlideOp> {
    let slides = p.slide_ids().to_vec();
    let pick_slide = |k: usize| slides.get(k % slides.len().max(1)).copied();
    let pick_shape = |p: &Presentation, s: SlideId, k: usize| {
        let shapes = &p.slide(s)?.shapes;
        shapes.get(k % shapes.len().max(1)).map(|x| x.id)
    };
    let pick_text = |p: &Presentation, s: SlideId, k: usize| {
        let locs = text_locs(p, s);
        locs.get(k % locs.len().max(1)).copied()
    };
    Some(match *a {
        Action::AddSlide(k, blank) => {
            let layout = layouts[usize::from(blank)];
            p.add_slide(layout, k % (slides.len() + 1)).ok()?
        }
        Action::Duplicate(k) => p.duplicate_slide(pick_slide(k)?).ok()?,
        Action::DeleteSlide(k) => SlideOp::DeleteSlide { id: pick_slide(k)? },
        Action::MoveSlide(k, to) => {
            if to == 11 {
                // A move into a section that cannot take it.
                SlideOp::MoveSlide {
                    id: pick_slide(k)?,
                    index: 0,
                    section: Some(5),
                }
            } else {
                p.move_slide_op(pick_slide(k)?, to % slides.len().max(1))
                    .ok()?
            }
        }
        Action::Background(k, solid) => SlideOp::SetBackground {
            slide: pick_slide(k)?,
            background: if solid {
                Background::Solid(Color::Rgb(k as u32))
            } else {
                Background::Inherit
            },
        },
        Action::Hidden(k) => SlideOp::SetHidden {
            slide: pick_slide(k)?,
            hidden: k % 2 == 0,
        },
        Action::AddShape(k, v) => {
            let slide = pick_slide(k)?;
            let id = p.new_shape_id();
            let t = Transform::new(i64::from(v) * 1000, 0, 500_000, 300_000);
            let shape = match v % 4 {
                0 => Shape::text_box(id, t, "new क्ष"),
                1 => Shape::geometry(id, t, Geometry::RoundRect),
                2 => Shape::geometry(id, t, Geometry::Line),
                _ => {
                    let mut s = Shape::new(
                        id,
                        "Picture",
                        ShapeKind::Picture(Picture {
                            // Sometimes missing media, which is refused.
                            media: if v % 8 == 3 {
                                "/missing.png".into()
                            } else {
                                "/ppt/media/image1.png".into()
                            },
                            crop: Crop::default(),
                            clip: None,
                        }),
                    );
                    s.transform = Some(t);
                    s
                }
            };
            let n = p.slide(slide)?.shapes.len();
            SlideOp::InsertShape {
                slide,
                index: usize::from(v) % (n + 2),
                shape: Box::new(shape),
            }
        }
        Action::DeleteShape(k, j) => {
            let slide = pick_slide(k)?;
            SlideOp::DeleteShape {
                slide,
                shape: pick_shape(p, slide, j)?,
            }
        }
        Action::Reorder(k, j, to) => {
            let slide = pick_slide(k)?;
            SlideOp::ReorderShape {
                slide,
                shape: pick_shape(p, slide, j)?,
                index: to,
            }
        }
        Action::Transform(k, j, d) => {
            let slide = pick_slide(k)?;
            let shape = pick_shape(p, slide, j)?;
            SlideOp::SetTransform {
                slide,
                shape,
                transform: (d % 7 != 0).then(|| Transform {
                    rotation: d * 1000,
                    flip_v: d < 0,
                    ..Transform::new(i64::from(d), 7, i64::from(d) * 100, 50)
                }),
            }
        }
        Action::Fill(k, j, v) => {
            let slide = pick_slide(k)?;
            SlideOp::SetFill {
                slide,
                shape: pick_shape(p, slide, j)?,
                fill: match v % 3 {
                    0 => None,
                    1 => Some(Fill::None),
                    _ => Some(Fill::Solid(Color::Rgb(u32::from(v)))),
                },
            }
        }
        Action::Look(k, j, v) => {
            let slide = pick_slide(k)?;
            let shape = pick_shape(p, slide, j)?;
            let n = u32::from(v);
            let detail = if v % 3 == 0 {
                FillDetail::picture(if v % 2 == 0 {
                    "/ppt/media/image1.png"
                } else {
                    "/missing.png"
                })
            } else {
                FillDetail::gradient(
                    Color::Rgb(n),
                    Color::Rgb(0),
                    GradientShape::Linear { angle: n as i32 },
                )
            };
            match v % 16 {
                0 => SlideOp::SetNotes {
                    slide,
                    notes: (v > 40).then(|| format!("टिप्पणी\n{v}")),
                },
                1 => SlideOp::fill_background(slide, detail),
                2 => SlideOp::fill_shape(slide, shape, detail),
                3 => SlideOp::SetShadow {
                    slide,
                    shape,
                    shadow: (v > 40).then(|| ShadowSetting::On(Shadow::default())),
                },
                4 => SlideOp::SetTransition {
                    slide,
                    transition: (v > 40).then(|| Transition::new(TransitionKind::None)),
                },
                5 => SlideOp::SetLink {
                    slide,
                    shape,
                    link: (v > 40).then(|| ShapeLink::new(LinkTarget::Slide(slide))),
                },
                11 => SlideOp::SetAnimations {
                    slide,
                    animations: (0..v / 20)
                        .map(|_| Animation::new(shape, AnimationEffect::Fade, AnimationKind::Exit))
                        .collect(),
                },
                15 => SlideOp::SetForm {
                    slide,
                    shape,
                    geometry: Geometry::Preset("chevron".into()),
                    form: Form {
                        adjusts: vec![("adj".into(), i64::from(v) * 500)],
                        custom: None,
                    },
                },
                14 if v % 32 > 15 => SlideOp::SetName {
                    slide,
                    shape,
                    name: format!("आकार {v}"),
                    hidden: v % 3 == 0,
                },
                14 if v % 32 > 7 => SlideOp::SetStyle {
                    slide,
                    shape,
                    style: quick_style(usize::from(v) % 6, 2).map(|s| Box::new(s.style)),
                },
                14 => SlideOp::SetDescription {
                    slide,
                    shape,
                    text: format!("चित्र {v}"),
                },
                13 => {
                    let first = Remark {
                        id: CommentId(u128::from(v)),
                        author: Arc::default(),
                        created: 0,
                        text: "टिप्पणी".into(),
                    };
                    let c = Comment {
                        first,
                        at: (0, 0),
                        resolved: v > 40,
                        replies: Vec::new(),
                    };
                    p.add_comment(slide, c).ok()?
                }
                12 if v % 3 == 0 => {
                    let to = SlideSize {
                        width: 9_144_000,
                        height: 6_858_000 + i64::from(v) * 1000,
                    };
                    p.resize_op(to, v > 40).ok()?
                }
                12 => SlideOp::SetNoTitleFooters(v > 40),
                6 | 7 => p.ungroup_shape(slide, shape).ok()?,
                8 => {
                    let all: Vec<LayoutId> = p.layouts.keys().copied().collect();
                    let layout = all[k % all.len()];
                    SlideOp::SetLayout { slide, layout }
                }
                9 => {
                    let mut deck = p.master_deck();
                    let page = deck.slide_ids()[j % deck.slide_ids().len()];
                    let op = match v % 5 {
                        0 => deck.duplicate_slide(page).ok()?,
                        1 => SlideOp::DeleteSlide { id: page },
                        2 => deck.move_slide_op(page, k % 3).ok()?,
                        _ => SlideOp::fill_background(page, detail),
                    };
                    deck.apply(&op).ok()?;
                    p.take_master_deck(&deck)?
                }
                10 => {
                    let n = p.slide_ids().len();
                    let first = usize::from(v) % (n + 1);
                    let all = vec![Section::new("पहिलो", first), Section::new("B", n - first)];
                    SlideOp::SetSections(if v > 40 { all } else { Vec::new() })
                }
                _ => {
                    let all: Vec<ShapeId> = p.slide(slide)?.shapes.iter().map(|s| s.id).collect();
                    let other = all[usize::from(v) % all.len()];
                    p.group_shapes(slide, &[shape, other]).ok()?
                }
            }
        }
        Action::Outline(k, j, on) => {
            let slide = pick_slide(k)?;
            SlideOp::SetOutline {
                slide,
                shape: pick_shape(p, slide, j)?,
                outline: on.then(|| Outline {
                    width: Some(12_700),
                    fill: None,
                    dash: Some("dash".into()),
                    ..Outline::default()
                }),
            }
        }
        Action::Insert(k, j, at, text) => {
            let slide = pick_slide(k)?;
            let loc = pick_text(p, slide, j)?;
            let n = p.text(loc).map_or(1, |t| t.paragraphs.len());
            let para = at % n;
            let off = p
                .paragraph(loc, para)
                .map_or(0, |x| boundary(&x.text.text, at));
            let mut rich = RichText::default();
            for (i, part) in text.split('\n').enumerate() {
                if i > 0 {
                    rich.push_str("\n", CharFormat::default());
                }
                rich.push_str(
                    part,
                    CharFormat {
                        bold: Some(at % 2 == 0),
                        ..CharFormat::default()
                    },
                );
            }
            SlideOp::InsertText {
                at: loc.at(para, off),
                text: rich,
            }
        }
        Action::Delete(k, j, at, len) | Action::Format(k, j, at, len) => {
            let slide = pick_slide(k)?;
            let loc = pick_text(p, slide, j)?;
            let n = p.text(loc).map_or(1, |t| t.paragraphs.len());
            let para = at % n;
            let text = p.paragraph(loc, para).map(|x| x.text.text.clone())?;
            let a1 = boundary(&text, at);
            let b1 = boundary(&text, at + len).max(a1);
            let pos = loc.at(para, a1);
            if matches!(a, Action::Delete(..)) {
                SlideOp::DeleteText {
                    at: pos,
                    len: b1 - a1,
                }
            } else {
                SlideOp::FormatText {
                    at: pos,
                    len: b1 - a1,
                    props: vec![
                        CharProp::Size(Some(20 + len as u32)),
                        CharProp::Color(Some(Color::Rgb(at as u32))),
                    ],
                }
            }
        }
        Action::ParaFormat(k, j, v) => {
            let slide = pick_slide(k)?;
            let loc = pick_text(p, slide, j)?;
            SlideOp::FormatParagraph {
                loc,
                para: usize::from(v) % 3,
                props: vec![
                    SlideParaProp::Level(Some(v % 10)),
                    SlideParaProp::Bullet(Some(Bullet::AutoNumber {
                        scheme: "arabicPeriod".into(),
                        start: u32::from(v),
                    })),
                    SlideParaProp::SpaceBefore(Some(Spacing::Points(i32::from(v)))),
                ],
            }
        }
        Action::End(k, j) => {
            let slide = pick_slide(k)?;
            SlideOp::SetParaEnd {
                loc: pick_text(p, slide, j)?,
                para: 0,
                end: CharFormat {
                    size: Some(j as u32 + 10),
                    ..CharFormat::default()
                },
            }
        }
        Action::Split(k, j, at) => {
            let slide = pick_slide(k)?;
            let loc = pick_text(p, slide, j)?;
            let n = p.text(loc).map_or(1, |t| t.paragraphs.len());
            let para = at % n;
            let off = p
                .paragraph(loc, para)
                .map_or(0, |x| boundary(&x.text.text, at));
            SlideOp::SplitParagraph {
                at: loc.at(para, off),
                format: (at % 2 == 0).then(|| {
                    Box::new((
                        SlideParaFormat {
                            level: Some(1),
                            ..SlideParaFormat::default()
                        },
                        CharFormat::default(),
                    ))
                }),
            }
        }
        Action::Join(k, j) => {
            let slide = pick_slide(k)?;
            SlideOp::JoinParagraph {
                loc: pick_text(p, slide, j)?,
                para: j % 3,
            }
        }
        Action::SetText(k, j, some) => {
            let slide = pick_slide(k)?;
            let shape = pick_shape(p, slide, j)?;
            let cell = p.shape(slide, shape)?.table().map(|_| (0, 0));
            SlideOp::SetText {
                loc: TextLoc { slide, shape, cell },
                body: some.then(|| Box::new(TextBody::plain("replaced\nदुई"))),
            }
        }
    })
}

fn check_all_text(p: &Presentation) -> Result<(), SlideError> {
    for id in p.slide_ids() {
        for loc in text_locs(p, *id) {
            if let Some(t) = p.text(loc) {
                t.check()?;
            }
        }
    }
    let total: usize = p.sections().iter().map(|(s, _)| s.len()).sum();
    assert!(p.sections().is_empty() || total == p.slide_ids().len());
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    /// Random operations, then all their inverses: the presentation is as it
    /// was. Redoing them gives the edited one again. Failed operations leave
    /// it untouched.
    #[test]
    fn undo_all_and_redo_all(actions in proptest::collection::vec(action(), 1..40)) {
        let s = sample();
        let layouts = [s.layout, s.blank];
        let original = s.pres;
        let mut pres = original.clone();
        let mut done = Vec::new();
        let mut inverses = Vec::new();
        for a in &actions {
            let Some(op) = concrete(&mut pres, a, &layouts) else { continue };
            let before = pres.clone();
            match pres.apply(&op) {
                Ok(inverse) => {
                    done.push(op);
                    inverses.push(inverse);
                    prop_assert_eq!(check_all_text(&pres), Ok(()));
                }
                Err(_) => prop_assert_eq!(&pres, &before, "a failed {:?} changed the presentation", op),
            }
        }
        let edited = pres.clone();
        for inverse in inverses.iter().rev() {
            pres.apply(inverse).unwrap();
        }
        prop_assert_eq!(&pres, &original);
        for op in &done {
            pres.apply(op).unwrap();
        }
        prop_assert_eq!(&pres, &edited);
    }
}
