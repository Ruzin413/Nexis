//! Notes, backgrounds, fills, shadows, groups, transitions and links in
//! files. Markup in `FILE_SHAPES` is written the way PowerPoint writes it.

use std::collections::BTreeMap;

use ed_model::doc::*;
use ed_model::history::Document;
use ed_model::slide_ops::*;
use ed_model::slides::Shape;
use ed_model::slides::*;
use ed_opc::{Package, Relationship};
use proptest::prelude::*;

use crate::tests::data_file;
use crate::{PptxFile, open};

const SLIDE4: &str = "/ppt/slides/slide4.xml";

fn part_map(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let p = Package::open(bytes).unwrap();
    p.part_names()
        .into_iter()
        .map(|n| (n.to_string(), p.part(n).unwrap().to_vec()))
        .collect()
}

fn text_of(bytes: &[u8], name: &str) -> String {
    String::from_utf8(part_map(bytes)[name].clone()).unwrap()
}

fn changed(a: &[u8], b: &[u8]) -> Vec<String> {
    let (a, b) = (part_map(a), part_map(b));
    let mut out: Vec<String> = a
        .keys()
        .chain(b.keys())
        .filter(|k| a.get(*k) != b.get(*k))
        .cloned()
        .collect();
    out.sort();
    out.dedup();
    out
}

fn named<'a>(p: &'a Presentation, slide: usize, name: &str) -> &'a Shape {
    let mut found = None;
    for s in &p.slide(p.slide_ids()[slide]).unwrap().shapes {
        s.visit(&mut |x| {
            if x.name == name {
                found = Some(x);
            }
        });
    }
    found.unwrap_or_else(|| panic!("no shape {name}"))
}

fn apply(p: &mut Presentation, op: SlideOp) {
    let before = p.clone();
    let inverse = p.apply(&op).unwrap();
    let after = p.clone();
    p.apply(&inverse).unwrap();
    assert_eq!(*p, before);
    p.apply(&op).unwrap();
    assert_eq!(*p, after);
}

/// Every relationship leads to a part, every part has a content type, and
/// every `r:id`, `r:embed` in a slide has its relationship.
pub(crate) fn check_package(bytes: &[u8]) {
    let p = Package::open(bytes).unwrap();
    let names: Vec<String> = p.part_names().iter().map(|s| s.to_string()).collect();
    for n in &names {
        if n.ends_with(".rels") {
            continue;
        }
        assert!(p.content_type(n).is_some(), "{n} has no content type");
        let rels = p.relationships(Some(n)).unwrap();
        for r in rels.iter().filter(|r| !r.external) {
            let t = ed_opc::resolve_target(Some(n), &r.target).unwrap();
            assert!(p.part(&t).is_some(), "{n} leads to missing {t}");
        }
        if n.starts_with("/ppt/slides/") || n == "/ppt/presentation.xml" {
            let text = std::str::from_utf8(p.part(n).unwrap()).unwrap();
            for key in ["r:id=\"", "r:embed=\""] {
                for (at, _) in text.match_indices(key) {
                    let id = text[at + key.len()..].split('"').next().unwrap();
                    let ok = id.is_empty() || rels.iter().any(|r| r.id == id);
                    assert!(ok, "{n} uses unknown {id}");
                }
            }
        }
    }
}

const FILE_SHAPES: &str = r##"<p:sp><p:nvSpPr><p:cNvPr id="20" name="Grad"><a:hlinkClick r:id="rId91" action="ppaction://hlinksldjump" tooltip="पहिलो"/></p:cNvPr><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="100" cy="100"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:gradFill flip="none" rotWithShape="1"><a:gsLst><a:gs pos="0"><a:srgbClr val="FF0000"><a:alpha val="50000"/></a:srgbClr></a:gs><a:gs pos="100000"><a:schemeClr val="accent2"/></a:gs></a:gsLst><a:lin ang="5400000" scaled="1"/><a:tileRect/></a:gradFill><a:effectLst><a:glow rad="63500"><a:srgbClr val="00FF00"/></a:glow><a:outerShdw blurRad="50800" dist="38100" dir="2700000" algn="tl" rotWithShape="0"><a:prstClr val="black"><a:alpha val="40000"/></a:prstClr></a:outerShdw></a:effectLst></p:spPr></p:sp><p:grpSp><p:nvGrpSpPr><p:cNvPr id="21" name="Pair"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm rot="5400000"><a:off x="1000" y="1000"/><a:ext cx="200" cy="100"/><a:chOff x="0" y="0"/><a:chExt cx="400" cy="200"/></a:xfrm></p:grpSpPr><p:sp><p:nvSpPr><p:cNvPr id="22" name="Left"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="200" cy="200"/></a:xfrm><a:prstGeom prst="ellipse"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="ne-NP"><a:hlinkClick r:id="" action="ppaction://hlinkshowjump?jump=nextslide"/></a:rPr><a:t>अर्को</a:t></a:r></a:p></p:txBody></p:sp><p:grpSp><p:nvGrpSpPr><p:cNvPr id="23" name="Inner"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="200" y="0"/><a:ext cx="200" cy="200"/><a:chOff x="200" y="0"/><a:chExt cx="200" cy="200"/></a:xfrm></p:grpSpPr><p:sp><p:nvSpPr><p:cNvPr id="24" name="Right"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="200" y="0"/><a:ext cx="200" cy="200"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:grpFill/></p:spPr></p:sp></p:grpSp></p:grpSp>"##;

/// `powerpoint.pptx` with a picture background, the shapes above, a morph
/// transition and an animation of the first of them on slide 4.
pub(crate) fn rich_file() -> Vec<u8> {
    let mut p = Package::open(&data_file("powerpoint.pptx")).unwrap();
    let image = p
        .part_names()
        .into_iter()
        .find(|n| n.starts_with("/ppt/media/"))
        .unwrap()
        .to_string();
    for (id, kind, target) in [("rId91", "slide", "slide1.xml".to_string()), {
        ("rId92", "image", image.replace("/ppt/", "../"))
    }] {
        p.add_relationship(
            Some(SLIDE4),
            Relationship {
                id: id.into(),
                rel_type: format!("{}{kind}", crate::REL_BASE),
                target,
                external: false,
            },
        )
        .unwrap();
    }
    let text = std::str::from_utf8(p.part(SLIDE4).unwrap()).unwrap();
    let bg = r#"<p:cSld><p:bg><p:bgPr><a:blipFill dpi="0" rotWithShape="1"><a:blip r:embed="rId92"><a:lum/></a:blip><a:srcRect t="5000"/><a:stretch><a:fillRect/></a:stretch></a:blipFill><a:effectLst/></p:bgPr></p:bg>"#;
    let tail = r#"</p:clrMapOvr><mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><mc:Choice xmlns:p159="http://schemas.microsoft.com/office/powerpoint/2015/09/main" Requires="p159"><p:transition spd="slow" advTm="3000"><p159:morph option="byObject"/></p:transition></mc:Choice><mc:Fallback><p:transition spd="slow" advTm="3000"><p:fade/></p:transition></mc:Fallback></mc:AlternateContent>"#;
    // PowerPoint's own animation from slide 3, now of the shape Grad.
    let animated = std::str::from_utf8(p.part("/ppt/slides/slide3.xml").unwrap()).unwrap();
    let timing = &animated[animated.find("<p:timing>").unwrap()..];
    let timing = &timing[..timing.find("</p:timing>").unwrap() + "</p:timing>".len()];
    let timing = timing.replace(r#"spid="4""#, r#"spid="20""#);
    let (head, rest) = text.split_once("</p:clrMapOvr>").unwrap();
    let rest = rest.find("<p:extLst>").map_or("</p:sld>", |i| &rest[i..]);
    let new = format!("{head}{tail}{timing}{rest}")
        .replacen("<p:cSld>", bg, 1)
        .replacen("</p:spTree>", &format!("{FILE_SHAPES}</p:spTree>"), 1);
    let ct = p.content_type(SLIDE4).unwrap().to_string();
    p.set_part(SLIDE4, &ct, new).unwrap();
    p.save().unwrap()
}

fn reopen(file: &PptxFile, p: &Presentation) -> (Presentation, Vec<u8>) {
    let saved = file.save(p).unwrap();
    check_package(&saved);
    (open(&saved).unwrap().0, saved)
}

#[test]
fn a_rich_slide_reads_and_keeps_its_bytes() {
    let bytes = rich_file();
    let (p, file) = open(&bytes).unwrap();
    let id = p.slide_ids()[3];
    let s = p.slide(id).unwrap();
    let Some(FillDetail::Picture(bg)) = p.background_detail(id) else {
        panic!("{:?}", s.background_detail)
    };
    assert_eq!((bg.crop.top, bg.tile, bg.alpha), (5000, false, OPAQUE));
    assert!(p.media.contains_key(&bg.media));
    let grad = named(&p, 3, "Grad");
    assert_eq!(
        grad.fill_detail,
        Some(FillDetail::Gradient(Gradient {
            stops: vec![
                GradientStop {
                    alpha: 50_000,
                    ..GradientStop::new(0, Color::Rgb(0xFF0000))
                },
                GradientStop::new(
                    100_000,
                    Color::Theme {
                        color: ThemeColor::Accent2,
                        tint: None,
                        shade: None
                    }
                ),
            ],
            shape: GradientShape::Linear { angle: 5_400_000 },
        }))
    );
    assert_eq!(p.shape_shadow(id, grad.id), Some(&Shadow::default()));
    assert_eq!(
        grad.link,
        Some(ShapeLink {
            target: LinkTarget::Slide(p.slide_ids()[0]),
            tooltip: Some("पहिलो".into())
        })
    );
    let t = s.transition.as_ref().unwrap();
    assert!(matches!(&t.kind, TransitionKind::Other { name, .. } if name.starts_with("morph")));
    assert_eq!((t.duration, t.on_click, t.after), (1000, true, Some(3000)));
    // Half size and a quarter turn about 1100,1050: Left's middle, 50 to
    // the left of it, comes 50 above.
    let flat = named(&p, 3, "Pair").flattened();
    let places: Vec<(&str, Transform)> = flat
        .iter()
        .map(|s| (s.name.as_str(), s.transform.unwrap()))
        .collect();
    let turned = |x, y| Transform {
        rotation: 5_400_000,
        ..Transform::new(x, y, 100, 100)
    };
    assert_eq!(
        places,
        [("Left", turned(1050, 950)), ("Right", turned(1050, 1050))]
    );
    let left = named(&p, 3, "Left").id;
    let link = p
        .char_format(TextLoc::shape(id, left).at(0, 0))
        .unwrap()
        .link;
    assert_eq!(
        LinkTarget::of_text(&link.unwrap()),
        Some(LinkTarget::NextSlide)
    );
    assert!(changed(&bytes, &file.save(&p).unwrap()).is_empty());

    // PowerPoint's own transition on slide 1.
    let t = p.slide(p.slide_ids()[0]).unwrap().transition.clone();
    assert_eq!(
        t,
        Some(Transition {
            duration: 2000,
            ..Transition::new(TransitionKind::Fade {
                through_black: true
            })
        })
    );
}

#[test]
fn editing_notes_changes_only_the_notes() {
    let bytes = data_file("powerpoint.pptx");
    let (mut p, file) = open(&bytes).unwrap();
    let slide = p.slide_ids()[0];
    let notes = "speaker notes\nनोट्स थप्नुहोस् & <more>";
    apply(
        &mut p,
        SlideOp::SetNotes {
            slide,
            notes: Some(notes.into()),
        },
    );
    let (q, saved) = reopen(&file, &p);
    assert_eq!(q.slide(slide).unwrap().notes.as_deref(), Some(notes));
    assert_eq!(
        changed(&bytes, &saved),
        ["/ppt/notesSlides/notesSlide1.xml"]
    );
    let xml = text_of(&saved, "/ppt/notesSlides/notesSlide1.xml");
    // The first paragraph and the page number are as they were.
    assert!(
        xml.contains(r#"<a:p><a:r><a:rPr lang="en-US"/><a:t>speaker notes</a:t></a:r></a:p><a:p>"#)
    );
    assert!(xml.contains(r#"type="slidenum""#));

    apply(&mut p, SlideOp::SetNotes { slide, notes: None });
    let (q, saved) = reopen(&file, &p);
    assert_eq!(q.slide(slide).unwrap().notes, None);
    let parts = part_map(&saved);
    assert!(!parts.keys().any(|k| k.contains("/notesSlides/")));
    assert!(parts.contains_key("/ppt/notesMasters/notesMaster1.xml"));
}

#[test]
fn first_notes_bring_a_notes_master() {
    let (mut p, file) = crate::blank().unwrap();
    let first = p.slide_ids()[0];
    let op = p.duplicate_slide(first).unwrap();
    p.apply(&op).unwrap();
    let ids = p.slide_ids().to_vec();
    for (i, slide) in ids.iter().enumerate() {
        apply(
            &mut p,
            SlideOp::SetNotes {
                slide: *slide,
                notes: Some(format!("टिप्पणी {i}\nsecond")),
            },
        );
    }
    let (q, saved) = reopen(&file, &p);
    for (i, slide) in q.slide_ids().iter().enumerate() {
        assert_eq!(
            q.slide(*slide).unwrap().notes,
            Some(format!("टिप्पणी {i}\nsecond"))
        );
    }
    let parts = part_map(&saved);
    let count = |s: &str| parts.keys().filter(|k| k.starts_with(s)).count();
    assert_eq!(count("/ppt/notesMasters/notesMaster"), 1);
    assert_eq!(count("/ppt/notesSlides/notesSlide"), 2);
    let main = text_of(&saved, "/ppt/presentation.xml");
    let at = |s: &str| main.find(s).unwrap_or_else(|| panic!("no {s}"));
    assert!(at("</p:sldMasterIdLst>") < at("<p:notesMasterIdLst>"));
    assert!(at("</p:notesMasterIdLst>") < at("<p:sldIdLst>"));
    let pkg = Package::open(&saved).unwrap();
    assert_eq!(
        pkg.content_type("/ppt/notesSlides/notesSlide1.xml"),
        Some(crate::notes::NOTES_CT)
    );
    // Saved again with another slide, there is still one master.
    let (mut p, file) = open(&saved).unwrap();
    let op = p.add_slide(p.slide(p.slide_ids()[0]).unwrap().layout, 2);
    p.apply(&op.unwrap()).unwrap();
    let slide = p.slide_ids()[2];
    apply(
        &mut p,
        SlideOp::SetNotes {
            slide,
            notes: Some("three".into()),
        },
    );
    let (_, saved) = reopen(&file, &p);
    let masters = part_map(&saved);
    let masters = masters
        .keys()
        .filter(|k| k.starts_with("/ppt/notesMasters/notesMaster"));
    assert_eq!(masters.count(), 1);
}

#[test]
fn backgrounds_fills_and_shadows_are_written() {
    let bytes = rich_file();
    let (mut p, file) = open(&bytes).unwrap();
    let ids = p.slide_ids().to_vec();
    let Some(FillDetail::Picture(pic)) = p.background_detail(ids[3]).cloned() else {
        panic!()
    };
    let gradient = FillDetail::Gradient(Gradient {
        stops: vec![
            GradientStop::new(0, Color::Rgb(0x112233)),
            GradientStop {
                alpha: 25_000,
                ..GradientStop::new(
                    40_000,
                    Color::Theme {
                        color: ThemeColor::Accent1,
                        tint: None,
                        shade: None,
                    },
                )
            },
            GradientStop::new(100_000, Color::Rgb(0xFFFFFF)),
        ],
        shape: GradientShape::Circle,
    });
    let tiled = FillDetail::Picture(PictureFill {
        tile: true,
        alpha: 60_000,
        ..pic
    });
    let grad = named(&p, 3, "Grad").id;
    let still = named(&p, 2, "Still").id;
    let shadow = Shadow {
        color: Color::Rgb(0x0000FF),
        alpha: 70_000,
        blur: 100_000,
        distance: 50_000,
        direction: 5_400_000,
    };
    for op in [
        SlideOp::fill_background(ids[0], gradient.clone()),
        SlideOp::fill_background(ids[1], tiled.clone()),
        SlideOp::fill_shape(ids[2], still, tiled.clone()),
        SlideOp::SetShadow {
            slide: ids[2],
            shape: still,
            shadow: Some(ShadowSetting::On(shadow.clone())),
        },
        SlideOp::fill_shape(ids[3], grad, gradient.clone()),
        SlideOp::SetShadow {
            slide: ids[3],
            shape: grad,
            shadow: Some(ShadowSetting::On(shadow.clone())),
        },
    ] {
        apply(&mut p, op);
    }
    let (q, saved) = reopen(&file, &p);
    let ids = q.slide_ids().to_vec();
    assert_eq!(q.background_detail(ids[0]), Some(&gradient));
    assert_eq!(q.background_detail(ids[1]), Some(&tiled));
    let s = named(&q, 2, "Still");
    assert_eq!(s.fill_detail, Some(tiled));
    assert_eq!(q.shape_shadow(ids[2], s.id), Some(&shadow));
    let g = named(&q, 3, "Grad");
    assert_eq!(g.fill_detail, Some(gradient));
    assert_eq!(q.shape_shadow(ids[3], g.id), Some(&shadow));
    let xml = text_of(&saved, SLIDE4);
    // The glow stays, and what the shadow said besides.
    assert!(xml.contains(r#"<a:glow rad="63500">"#));
    assert!(xml.contains(
        r#"<a:outerShdw blurRad="100000" dist="50000" dir="5400000" algn="tl" rotWithShape="0"><a:srgbClr val="0000FF"><a:alpha val="70000"/></a:srgbClr></a:outerShdw>"#
    ));

    // Off leaves an empty list, which stops the theme's shadow; none leaves
    // nothing.
    for (setting, want) in [
        (Some(ShadowSetting::Off), Some("<a:effectLst/>")),
        (None, None),
    ] {
        let mut p = p.clone();
        apply(
            &mut p,
            SlideOp::SetShadow {
                slide: ids[2],
                shape: still,
                shadow: setting.clone(),
            },
        );
        let (q, saved) = reopen(&file, &p);
        assert_eq!(named(&q, 2, "Still").shadow, setting);
        let xml = text_of(&saved, "/ppt/slides/slide3.xml");
        assert_eq!(xml.find("<a:effectLst"), want.and_then(|w| xml.find(w)));
    }
}

#[test]
fn groups_are_edited_made_and_taken_apart() {
    let bytes = rich_file();
    let (mut p, file) = open(&bytes).unwrap();
    let id = p.slide_ids()[3];
    // Text inside a group: only that shape's markup changes.
    let left = named(&p, 3, "Left").id;
    apply(
        &mut p,
        SlideOp::InsertText {
            at: TextLoc::shape(id, left).at(0, 0),
            text: RichText::plain("Go ", CharFormat::default()),
        },
    );
    let (q, saved) = reopen(&file, &p);
    assert_eq!(named(&q, 3, "Left").text().unwrap().to_plain(), "Go अर्को");
    assert_eq!(changed(&bytes, &saved), [SLIDE4]);
    let (old, new) = (text_of(&bytes, SLIDE4), text_of(&saved, SLIDE4));
    let cut = |s: &str| {
        let (a, b) = s.split_once(r#"name="Left""#).unwrap();
        let b = b.split_once("</p:sp>").unwrap().1;
        (a.to_string(), b.to_string())
    };
    assert_eq!(cut(&old), cut(&new));

    // Taken apart, the shapes stay where they showed and keep their ids.
    let pair = named(&p, 3, "Pair");
    let want: Vec<Transform> = pair
        .flattened()
        .iter()
        .map(|s| s.transform.unwrap())
        .collect();
    let op = p.ungroup_shape(id, pair.id).unwrap();
    apply(&mut p, op);
    let (q, saved) = reopen(&file, &p);
    let xml = text_of(&saved, SLIDE4);
    assert!(!xml.contains(r#"name="Pair""#));
    assert!(xml.contains(r#"<p:cNvPr id="22" name="Left"/>"#));
    assert!(xml.contains(r#"<p:cNvPr id="24" name="Right"/>"#));
    assert_eq!(named(&q, 3, "Left").transform, Some(want[0]));
    assert_eq!(
        named(&q, 3, "Inner").flattened()[0].transform,
        Some(want[1])
    );

    // A new group of an old shape, the old inner group and a new shape.
    let new = p.new_shape_id();
    let index = p.slide(id).unwrap().shapes.len();
    let mut circle = Shape::geometry(new, Transform::new(9, 9, 9, 9), Geometry::Ellipse);
    circle.name = "New".into();
    apply(
        &mut p,
        SlideOp::InsertShape {
            slide: id,
            index,
            shape: Box::new(circle),
        },
    );
    let inner = named(&p, 3, "Inner").id;
    let op = p.group_shapes(id, &[left, inner, new]).unwrap();
    apply(&mut p, op);
    let (q, saved) = reopen(&file, &p);
    let made = q.slide(id).unwrap().shapes.last().unwrap();
    let names: Vec<String> = made.flattened().iter().map(|s| s.name.clone()).collect();
    assert_eq!(names, ["Left", "Right", "New"]);
    let flat: Vec<Transform> = made
        .flattened()
        .iter()
        .map(|s| s.transform.unwrap())
        .collect();
    assert_eq!(flat, [want[0], want[1], Transform::new(9, 9, 9, 9)]);
    // Every shape on the slide has its own number.
    let mut numbers = crate::shapes::all_file_ids(&text_of(&saved, SLIDE4));
    let n = numbers.len();
    numbers.sort();
    numbers.dedup();
    assert_eq!(numbers.len(), n);
}

#[test]
fn transitions_are_written_and_animations_stay() {
    let bytes = rich_file();
    let (p, file) = open(&bytes).unwrap();
    let id = p.slide_ids()[3];
    let timing = |x: &str| {
        let at = x.find("<p:timing>").unwrap();
        x[at..].to_string()
    };
    let old = timing(&text_of(&bytes, SLIDE4));
    let base = p.slide(id).unwrap().transition.clone().unwrap();
    let mut cases = vec![
        (None, None),
        (
            Some(Transition {
                duration: 500,
                ..Transition::new(TransitionKind::Wipe(MoveDirection::Right))
            }),
            Some(r#"</p:clrMapOvr><p:transition spd="fast"><p:wipe dir="r"/></p:transition>"#),
        ),
        (
            Some(Transition {
                duration: 1000,
                on_click: false,
                after: Some(5000),
                ..Transition::new(TransitionKind::None)
            }),
            Some(r#"<p:transition spd="slow" advClick="0" advTm="5000"></p:transition>"#),
        ),
        (
            Some(Transition {
                duration: 1250,
                ..Transition::new(TransitionKind::Push(MoveDirection::Up))
            }),
            Some(r#"<p:transition spd="slow" p14:dur="1250"><p:push dir="u"/></p:transition>"#),
        ),
        // An effect we do not know keeps its markup with a new time.
        (
            Some(Transition {
                after: Some(7000),
                ..base.clone()
            }),
            Some(r#"<p159:morph option="byObject"/>"#),
        ),
    ];
    for through_black in [false, true] {
        let t = Transition::new(TransitionKind::Fade { through_black });
        cases.push((Some(t), Some(r#"p14:dur="700"><p:fade"#)));
    }
    for (transition, want) in cases {
        let mut p = p.clone();
        apply(
            &mut p,
            SlideOp::SetTransition {
                slide: id,
                transition: transition.clone(),
            },
        );
        let (q, saved) = reopen(&file, &p);
        let got = q.slide(id).unwrap().transition.clone();
        let plain = |t: Option<Transition>| {
            t.map(|mut t| {
                if let TransitionKind::Other { raw, .. } = &mut t.kind {
                    *raw = "".into();
                }
                t
            })
        };
        assert_eq!(plain(got), plain(transition));
        let xml = text_of(&saved, SLIDE4);
        match want {
            Some(w) => assert!(xml.contains(w), "{w} not in {xml}"),
            None => assert!(!xml.contains("<p:transition")),
        }
        assert_eq!(timing(&xml), old);
        assert_eq!(changed(&bytes, &saved), [SLIDE4]);
    }
    // A slide that had none.
    let mut p = p;
    let second = p.slide_ids()[1];
    let t = Transition::new(TransitionKind::Fade {
        through_black: false,
    });
    apply(
        &mut p,
        SlideOp::SetTransition {
            slide: second,
            transition: Some(t.clone()),
        },
    );
    assert_eq!(
        reopen(&file, &p).0.slide(second).unwrap().transition,
        Some(t)
    );
}

#[test]
fn links_on_shapes_and_text() {
    let bytes = rich_file();
    let (mut p, file) = open(&bytes).unwrap();
    let ids = p.slide_ids().to_vec();
    let url = "https://example.com/?a=1&b=नेपाल";
    let still = named(&p, 2, "Still").id;
    let pair = named(&p, 3, "Pair").id;
    let table = named(&p, 2, "Table 5").id;
    let body = p.slide(ids[1]).unwrap().shapes[1].id;
    // A slide added later in the show, linked to from earlier ones.
    let layout = p.slide(ids[1]).unwrap().layout;
    let op = p.add_slide(layout, 4).unwrap();
    apply(&mut p, op);
    let added = p.slide_ids()[4];
    let shape_links = [
        (ids[2], still, LinkTarget::Url(url.into())),
        (ids[2], table, LinkTarget::Slide(added)),
        (ids[3], pair, LinkTarget::LastSlide),
    ];
    for (slide, shape, target) in shape_links.clone() {
        apply(
            &mut p,
            SlideOp::SetLink {
                slide,
                shape,
                link: Some(ShapeLink {
                    target,
                    tooltip: Some("सुझाव \"tip\"".into()),
                }),
            },
        );
    }
    for (para, target) in [LinkTarget::Url(url.into()), LinkTarget::Slide(added)]
        .iter()
        .enumerate()
    {
        apply(
            &mut p,
            SlideOp::FormatText {
                at: TextLoc::shape(ids[1], body).at(para, 0),
                len: 5,
                props: vec![CharProp::Link(target.text_link())],
            },
        );
    }
    let (q, saved) = reopen(&file, &p);
    let to = q.slide_ids()[4];
    let link = |slide: usize, name: &str| named(&q, slide, name).link.clone().unwrap();
    assert_eq!(link(2, "Still").target, LinkTarget::Url(url.into()));
    assert_eq!(link(2, "Table 5").target, LinkTarget::Slide(to));
    assert_eq!(link(3, "Pair").target, LinkTarget::LastSlide);
    assert_eq!(link(3, "Pair").tooltip.as_deref(), Some("सुझाव \"tip\""));
    let text_link = |para| {
        let id = q.slide(q.slide_ids()[1]).unwrap().shapes[1].id;
        let at = TextLoc::shape(q.slide_ids()[1], id).at(para, 0);
        LinkTarget::of_text(&q.char_format(at).unwrap().link.unwrap())
    };
    assert_eq!(text_link(0), Some(LinkTarget::Url(url.into())));
    assert_eq!(text_link(1), Some(LinkTarget::Slide(to)));
    let xml = text_of(&saved, "/ppt/slides/slide2.xml");
    assert!(xml.contains(r#"action="ppaction://hlinksldjump""#));

    // Links follow their slide when it moves, and go when it is deleted.
    let (mut p, file) = open(&saved).unwrap();
    let op = p.move_slide_op(to, 0).unwrap();
    apply(&mut p, op);
    let (r, _) = reopen(&file, &p);
    assert_eq!(
        named(&r, 3, "Table 5").link.clone().unwrap().target,
        LinkTarget::Slide(r.slide_ids()[0])
    );
    apply(&mut p, SlideOp::DeleteSlide { id: to });
    let (r, saved) = reopen(&file, &p);
    assert_eq!(named(&r, 2, "Table 5").link, None);
    assert!(named(&r, 2, "Still").link.is_some());
    assert!(!part_map(&saved).contains_key("/ppt/slides/slide5.xml"));
    assert!(
        !text_of(&saved, "/ppt/slides/slide2.xml").contains("hlinksldjump"),
        "a dead link stays"
    );
}

fn edit(p: &mut Presentation, k: usize, j: usize, v: u8) -> Option<SlideOp> {
    let slide = *p.slide_ids().get(k % p.slide_ids().len().max(1))?;
    let shapes: Vec<ShapeId> = p.slide(slide)?.shapes.iter().map(|s| s.id).collect();
    let shape = *shapes.get(j % shapes.len().max(1))?;
    let n = u32::from(v);
    let detail = FillDetail::gradient(
        Color::Rgb(n),
        Color::Rgb(0xFFFFFF),
        GradientShape::Linear { angle: 0 },
    );
    Some(match v % 9 {
        0 => SlideOp::SetNotes {
            slide,
            notes: (v > 60).then(|| format!("नोट {v}\n<&>")),
        },
        1 => SlideOp::fill_background(slide, detail),
        2 => SlideOp::fill_shape(slide, shape, detail),
        3 => SlideOp::SetShadow {
            slide,
            shape,
            shadow: Some(ShadowSetting::On(Shadow::default())),
        },
        4 => SlideOp::SetTransition {
            slide,
            transition: Some(Transition {
                duration: n * 10,
                ..Transition::new(TransitionKind::Push(MoveDirection::Down))
            }),
        },
        5 => SlideOp::SetLink {
            slide,
            shape,
            link: Some(ShapeLink::new(LinkTarget::Slide(p.slide_ids()[0]))),
        },
        6 => p.ungroup_shape(slide, shape).ok()?,
        7 => {
            let other = shapes[usize::from(v) % shapes.len()];
            p.group_shapes(slide, &[shape, other]).ok()?
        }
        _ if v > 200 => SlideOp::DeleteSlide { id: slide },
        _ => p.duplicate_slide(slide).ok()?,
    })
}

/// What a slide shows, without the ids and the markup.
fn shown(p: &Presentation) -> Vec<String> {
    p.slide_ids()
        .iter()
        .map(|id| {
            let s = p.slide(*id).unwrap();
            let mut out = format!("{:?} {:?} {:?}", s.notes, s.transition, s.background_detail);
            for x in s.shapes.iter().flat_map(Shape::flattened) {
                let link = x.link.as_ref().map(|l| match &l.target {
                    LinkTarget::Slide(id) => format!("{:?}", p.slide_index(*id)),
                    t => format!("{t:?}"),
                });
                let link = link.filter(|l| l != "None");
                out.push_str(&format!(
                    "\n{:?} {:?} {:?} {:?} {link:?}",
                    x.name, x.transform, x.fill_detail, x.shadow
                ));
            }
            out
        })
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// Whatever is edited, the saved file is sound and shows the same.
    #[test]
    fn edited_files_read_back(edits in proptest::collection::vec((any::<usize>(), any::<usize>(), any::<u8>()), 1..10)) {
        let (mut p, file) = open(&rich_file()).unwrap();
        for (k, j, v) in edits {
            if let Some(op) = edit(&mut p, k, j, v) {
                let _ = p.apply(&op);
            }
        }
        let (q, _) = reopen(&file, &p);
        prop_assert_eq!(shown(&q), shown(&p));
    }

    /// Damage to the slide with everything on it, or to a notes page, opens
    /// or fails cleanly, and what opens can be edited and saved.
    #[test]
    fn damaged_looks_never_panic(notes in any::<bool>(), at in any::<usize>(), junk in proptest::collection::vec(any::<u8>(), 1..8), cut in 0usize..40, v in any::<u8>()) {
        let mut pkg = Package::open(&rich_file()).unwrap();
        let name = if notes { "/ppt/notesSlides/notesSlide1.xml" } else { SLIDE4 };
        let mut data = pkg.part(name).unwrap().to_vec();
        // Half of the damage is digits, which leaves the XML sound.
        let junk: Vec<u8> = if v % 2 == 0 { junk.iter().map(|b| b'0' + b % 10).collect() } else { junk };
        let i = at % data.len();
        let end = (i + cut.min(junk.len())).min(data.len());
        data.splice(i..end, junk);
        let ct = pkg.content_type(name).unwrap().to_string();
        pkg.set_part(name, &ct, data).unwrap();
        if let Ok((mut p, file)) = open(&pkg.save().unwrap()) {
            let _ = file.save(&p);
            for (k, j) in [(3, 1), (3, 2), (0, 0)] {
                if let Some(op) = edit(&mut p, k, j, v) {
                    let _ = p.apply(&op);
                }
            }
            for s in &p.slide(p.slide_ids()[0]).unwrap().shapes {
                s.flattened();
            }
            let _ = file.save(&p);
        }
    }
}

/// Writes `looks.pptx` for `tests/powerpoint_looks.ps1` when
/// `ED_PPTX_SAMPLES` names a folder.
#[test]
fn write_looks_for_powerpoint() {
    let Ok(dir) = std::env::var("ED_PPTX_SAMPLES") else {
        return;
    };
    let dir = std::path::Path::new(&dir);
    let (mut p, file) = crate::blank().unwrap();
    let layout = *p.layouts.iter().find(|(_, l)| l.name == "Blank").unwrap().0;
    for i in 1..3 {
        let op = p.add_slide(layout, i).unwrap();
        p.apply(&op).unwrap();
    }
    let ids = p.slide_ids().to_vec();
    let (_, source) = {
        let bytes = data_file("powerpoint.pptx");
        let map = part_map(&bytes);
        map.into_iter()
            .find(|(k, _)| k.starts_with("/ppt/media/"))
            .unwrap()
    };
    p.media.insert(
        "/ppt/media/looks.png".into(),
        Media {
            content_type: "image/png".into(),
            bytes: source.into(),
        },
    );
    let theme = |color| Color::Theme {
        color,
        tint: None,
        shade: None,
    };
    let accent = theme(ThemeColor::Accent2);
    let shape = |p: &mut Presentation, x: i64, name: &str, text: &str| {
        let id = p.new_shape_id();
        let t = Transform::new(x, 1_270_000, 1_270_000, 635_000);
        let mut s = Shape::geometry(id, t, Geometry::RoundRect);
        s.name = name.into();
        s.fill = Some(Fill::Solid(theme(ThemeColor::Accent1)));
        if let ShapeKind::Auto(a) = &mut s.kind {
            a.text = Some(TextBody::plain(text));
        }
        let index = p.slide(ids[1]).unwrap().shapes.len();
        let shape = Box::new(s);
        p.apply(&SlideOp::InsertShape {
            slide: ids[1],
            index,
            shape,
        })
        .unwrap();
        id
    };
    let styled = shape(&mut p, 1_270_000, "Styled", "लिङ्क link");
    let web = shape(&mut p, 3_810_000, "Web", "वेब");
    let a = shape(&mut p, 6_350_000, "A", "क");
    let b = shape(&mut p, 8_890_000, "B", "ख");
    let c = shape(&mut p, 1_270_000, "C", "ग");
    let mut ops = vec![
        SlideOp::SetNotes {
            slide: ids[0],
            notes: Some("Say hello\nनमस्ते भन्नुहोस्".into()),
        },
        SlideOp::SetNotes {
            slide: ids[1],
            notes: Some("दोस्रो".into()),
        },
        SlideOp::fill_background(
            ids[0],
            FillDetail::gradient(
                Color::Rgb(0xFF0000),
                accent.clone(),
                GradientShape::Linear { angle: 5_400_000 },
            ),
        ),
        SlideOp::fill_background(ids[1], FillDetail::picture("/ppt/media/looks.png")),
        SlideOp::SetBackground {
            slide: ids[2],
            background: Background::Solid(Color::Rgb(0x336699)),
        },
        SlideOp::fill_shape(
            ids[1],
            styled,
            FillDetail::gradient(accent.clone(), Color::Rgb(0xFFFFFF), GradientShape::Circle),
        ),
        SlideOp::SetOutline {
            slide: ids[1],
            shape: styled,
            outline: Some(Outline {
                width: Some(38_100),
                fill: Some(Fill::Solid(accent)),
                dash: Some("dash".into()),
                ..Outline::default()
            }),
        },
        SlideOp::SetShadow {
            slide: ids[1],
            shape: styled,
            shadow: Some(ShadowSetting::On(Shadow::default())),
        },
        SlideOp::SetLink {
            slide: ids[1],
            shape: styled,
            link: Some(ShapeLink::new(LinkTarget::Slide(ids[2]))),
        },
        SlideOp::SetLink {
            slide: ids[1],
            shape: web,
            link: Some(ShapeLink {
                target: LinkTarget::Url("https://example.com/a".into()),
                tooltip: Some("सुझाव".into()),
            }),
        },
        SlideOp::FormatText {
            at: TextLoc::shape(ids[1], styled).at(0, "लिङ्क ".len()),
            len: 4,
            props: vec![CharProp::Link(LinkTarget::Slide(ids[0]).text_link())],
        },
        SlideOp::FormatText {
            at: TextLoc::shape(ids[1], web).at(0, 0),
            len: "वेब".len(),
            props: vec![CharProp::Link(
                LinkTarget::Url("https://example.com/b".into()).text_link(),
            )],
        },
    ];
    for (slide, kind, duration, after) in [
        (ids[0], TransitionKind::Push(MoveDirection::Up), 1250, None),
        (
            ids[1],
            TransitionKind::Fade {
                through_black: false,
            },
            700,
            Some(2500),
        ),
        (
            ids[2],
            TransitionKind::Wipe(MoveDirection::Right),
            1000,
            None,
        ),
    ] {
        ops.push(SlideOp::SetTransition {
            slide,
            transition: Some(Transition {
                kind,
                duration,
                on_click: after.is_none(),
                after,
                sound: None,
            }),
        });
    }
    for op in &ops {
        p.apply(op).unwrap();
    }
    let op = p.group_shapes(ids[1], &[a, b]).unwrap();
    p.apply(&op).unwrap();
    // A turned, stretched group taken apart: C and D as PowerPoint shows
    // the same group, kept whole as "Whole".
    let d = shape(&mut p, 3_810_000, "D", "घ");
    let op = p.group_shapes(ids[1], &[c, d]).unwrap();
    p.apply(&op).unwrap();
    let mut whole = p.slide(ids[1]).unwrap().shapes.last().unwrap().clone();
    whole.name = "Whole".into();
    whole.transform = Some(Transform {
        rotation: 1_800_000,
        flip_h: true,
        ..Transform::new(2_540_000, 3_810_000, 5_080_000, 1_270_000)
    });
    if let Some(g) = &mut whole.group {
        g.shapes[1].transform.as_mut().unwrap().rotation = 1_200_000;
    }
    let mut apart = whole.clone();
    p.renew_shape_ids(&mut apart);
    let apart_id = apart.id;
    let old = p.slide(ids[1]).unwrap().shapes.last().unwrap().id;
    let n = p.slide(ids[1]).unwrap().shapes.len();
    p.apply(&SlideOp::ReplaceShapes {
        slide: ids[1],
        remove: vec![old],
        insert: vec![(n - 1, whole), (n, apart)],
    })
    .unwrap();
    let op = p.ungroup_shape(ids[1], apart_id).unwrap();
    p.apply(&op).unwrap();
    let (q, saved) = reopen(&file, &p);
    assert_eq!(shown(&q), shown(&p));
    std::fs::write(dir.join("looks.pptx"), saved).unwrap();

    // The file with everything, edited.
    let (mut p, file) = open(&rich_file()).unwrap();
    let id = p.slide_ids()[3];
    let left = named(&p, 3, "Left").id;
    p.apply(&SlideOp::SetNotes {
        slide: id,
        notes: Some("नयाँ नोट".into()),
    })
    .unwrap();
    p.apply(&SlideOp::SetText {
        loc: TextLoc::shape(id, left),
        body: Some(Box::new(TextBody::plain("समूहमा"))),
    })
    .unwrap();
    std::fs::write(dir.join("rich.pptx"), file.save(&p).unwrap()).unwrap();

    // An animated shape put into a group.
    let (mut p, file) = open(&data_file("powerpoint.pptx")).unwrap();
    let slide = p.slide_ids()[2];
    let members = [named(&p, 2, "Animated").id, named(&p, 2, "Still").id];
    let op = p.group_shapes(slide, &members).unwrap();
    p.apply(&op).unwrap();
    std::fs::write(dir.join("grouped.pptx"), file.save(&p).unwrap()).unwrap();
}

#[test]
fn a_new_theme_changes_only_the_theme_part() {
    let bytes = data_file("powerpoint.pptx");
    let (mut p, file) = open(&bytes).unwrap();
    let (&id, master) = p.masters.iter().next().unwrap();
    let mut theme = master.theme.clone();
    theme.colors[4] = 0x0F766E;
    theme.minor.latin = "Georgia".into();
    theme.color_name = "हिमाल & Co".into();
    theme.font_name = "Georgia".into();
    let op = SlideOp::SetTheme {
        master: id,
        theme: Box::new(theme.clone()),
    };
    p.apply(&op).unwrap();
    let (q, saved) = reopen(&file, &p);
    assert_eq!(q.masters[&id].theme, theme);
    let changed = changed(&bytes, &saved);
    assert_eq!(changed.len(), 1, "{changed:?}");
    let text = text_of(&saved, &changed[0]);
    assert!(changed[0].contains("/theme/"));
    assert!(text.contains(r#"<a:accent1><a:srgbClr val="0F766E"/></a:accent1>"#));
    assert!(text.contains(r#"<a:clrScheme name="हिमाल &amp; Co">"#));
    assert!(text.contains(r#"<a:fontScheme name="Georgia">"#));
}

#[test]
fn a_table_with_another_grid_is_written() {
    let (mut p, file) = open(&data_file("powerpoint.pptx")).unwrap();
    let mut found = None;
    for &id in p.slide_ids() {
        for s in &p.slide(id).unwrap().shapes {
            if let Some(t) = s.table() {
                found = Some((id, s.id, t.clone()));
            }
        }
    }
    let (slide, shape, mut table) = found.expect("the file has a table");
    let mut row = table.rows[0].clone();
    for c in &mut row.cells {
        *c = SlideCell::new("नयाँ");
    }
    table.rows.push(row);
    p.apply(&SlideOp::SetTable {
        slide,
        shape,
        table: Box::new(table.clone()),
    })
    .unwrap();
    let (q, _) = reopen(&file, &p);
    let back = q
        .slide(slide)
        .unwrap()
        .shapes
        .iter()
        .find_map(Shape::table)
        .unwrap()
        .clone();
    assert_eq!((&back.columns, &back.style), (&table.columns, &table.style));
    let text = |t: &SlideTable| -> Vec<String> {
        let cells = t.rows.iter().flat_map(|r| &r.cells);
        cells.map(|c| c.text.to_plain()).collect()
    };
    assert_eq!(text(&back), text(&table));
}

#[test]
fn a_table_with_another_style_is_written() {
    let bytes = data_file("powerpoint.pptx");
    let (mut p, file) = open(&bytes).unwrap();
    let tables = |p: &Presentation| {
        let mut all = Vec::new();
        for &id in p.slide_ids() {
            for s in &p.slide(id).unwrap().shapes {
                all.extend(s.table().map(|t| (id, s.id, t.clone())));
            }
        }
        all
    };
    let (slide, shape, mut table) = tables(&p).swap_remove(0);
    assert_eq!(table.options, ["firstRow", "bandRow"]);
    // "No Style, No Grid" without the header row, with a last column: what
    // PowerPoint writes for that, but for the order of the attributes.
    table.style = Some("{2D5ABB26-0587-4C30-8999-92F81FD0307C}".into());
    table.options = vec!["bandRow".into(), "lastCol".into()];
    let set = |table: &SlideTable| SlideOp::SetTable {
        slide,
        shape,
        table: Box::new(table.clone()),
    };
    apply(&mut p, set(&table));
    let (q, saved) = reopen(&file, &p);
    let (_, _, back) = tables(&q).swap_remove(0);
    assert_eq!((&back.style, &back.options), (&table.style, &table.options));
    let changed = changed(&bytes, &saved);
    assert_eq!(changed.len(), 1, "{changed:?}");
    let text = text_of(&saved, &changed[0]);
    let want = r#"<a:tblPr bandRow="1" lastCol="1"><a:tableStyleId>{2D5ABB26-0587-4C30-8999-92F81FD0307C}</a:tableStyleId></a:tblPr>"#;
    assert!(text.contains(want), "{text}");

    // None of it, and a row more.
    table.style = None;
    table.options.clear();
    table.rows.push(table.rows[0].clone());
    apply(&mut p, set(&table));
    let (q, _) = reopen(&file, &p);
    let (_, _, back) = tables(&q).swap_remove(0);
    assert_eq!((&back.style, back.options.len()), (&None, 0));
    assert_eq!(back.rows.len(), table.rows.len());
}

/// "Transparent, Colored Outline - Accent 1" as PowerPoint 16 writes it.
const NO_FILL_STYLE: &str = r#"<p:style><a:lnRef idx="0"><a:scrgbClr r="0" g="0" b="0"/></a:lnRef><a:fillRef idx="0"><a:scrgbClr r="0" g="0" b="0"/></a:fillRef><a:effectRef idx="0"><a:scrgbClr r="0" g="0" b="0"/></a:effectRef><a:fontRef idx="minor"><a:schemeClr val="accent1"/></a:fontRef></p:style>"#;

#[test]
fn looks_are_those_powerpoint_writes() {
    let (mut p, file) = open(&data_file("powerpoint.pptx")).unwrap();
    let is_plain = |s: &&Shape| matches!(s.kind, ShapeKind::Auto(_)) && s.placeholder.is_none();
    let mut ids = p.slide_ids().iter();
    let found = ids.find_map(|id| {
        let s = p.slide(*id).unwrap().shapes.iter().find(is_plain)?;
        Some((*id, s.id))
    });
    let (slide, shape) = found.expect("a shape");
    let written = |p: &Presentation| {
        let (q, saved) = reopen(&file, p);
        let i = p.slide_ids().iter().position(|id| *id == slide).unwrap();
        let back = q.slide(q.slide_ids()[i]).unwrap();
        let mut styles = back.shapes.iter().filter(is_plain);
        let style = styles.find_map(|s| s.style.clone());
        (
            style,
            text_of(&saved, &format!("/ppt/slides/slide{}.xml", i + 1)),
        )
    };
    // Row and column 1: "Colored Fill - Accent 1".
    for (row, line) in [
        (
            1,
            r#"<a:lnRef idx="2"><a:schemeClr val="accent1"><a:shade val="15000"/></a:schemeClr></a:lnRef>"#,
        ),
        (7, NO_FILL_STYLE),
    ] {
        let style = quick_style(row, 1).unwrap().style;
        apply(
            &mut p,
            SlideOp::SetStyle {
                slide,
                shape,
                style: Some(Box::new(style.clone())),
            },
        );
        let (back, text) = written(&p);
        assert_eq!(back, Some(style));
        assert!(text.contains(line), "{row}: {text}");
    }
}
