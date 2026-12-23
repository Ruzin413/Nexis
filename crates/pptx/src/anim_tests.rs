//! Animations in files.

use ed_model::history::Document;
use ed_model::slide_ops::SlideOp;
use ed_model::slides::*;
use proptest::prelude::*;

use crate::look_tests::check_package;
use crate::tests::data_file;
use crate::{PptxFile, open};

/// A new presentation with three shapes on its slide.
fn deck() -> (Presentation, PptxFile, SlideId, Vec<ShapeId>) {
    let (mut p, file) = crate::blank().unwrap();
    let slide = p.slide_ids()[0];
    let mut ids = Vec::new();
    for i in 0..3 {
        let id = p.new_shape_id();
        let t = Transform::new(1_270_000 * (1 + 2 * i), 1_270_000, 1_270_000, 635_000);
        let mut s = Shape::geometry(id, t, Geometry::Rect);
        s.name = format!("S{i}");
        let index = p.slide(slide).unwrap().shapes.len();
        p.apply(&SlideOp::InsertShape {
            slide,
            index,
            shape: Box::new(s),
        })
        .unwrap();
        ids.push(id);
    }
    (p, file, slide, ids)
}

/// Each effect with its shape's name in place of its id.
fn listed(p: &Presentation) -> Vec<(String, Animation)> {
    let slide = p.slide(p.slide_ids()[0]).unwrap();
    let name = |a: &Animation| slide.find_shape(a.shape).unwrap().name.clone();
    let plain = |a: &Animation| Animation {
        shape: ShapeId(0),
        trigger: None,
        ..a.clone()
    };
    slide
        .animations
        .iter()
        .map(|a| (name(a), plain(a)))
        .collect()
}

fn sample(ids: &[ShapeId]) -> Vec<Animation> {
    use AnimationEffect as E;
    use AnimationKind as K;
    use AnimationStart as S;
    let make = |shape: usize, effect, kind, start, duration, delay| Animation {
        repeat: 1000,
        back: false,
        trigger: None,
        shape: ids[shape],
        effect,
        kind,
        start,
        duration,
        delay,
    };
    vec![
        make(0, E::Fade, K::Entrance, S::AfterPrevious, 700, 0),
        make(1, E::Fly(Edge::Left), K::Entrance, S::OnClick, 500, 250),
        make(2, E::Appear, K::Entrance, S::WithPrevious, 0, 0),
        make(0, E::Fly(Edge::Top), K::Exit, S::AfterPrevious, 1000, 0),
        make(1, E::Fade, K::Exit, S::OnClick, 500, 0),
        make(2, E::Appear, K::Exit, S::AfterPrevious, 0, 100),
    ]
}

/// As PowerPoint writes it: a second effect of a shape is in a second build.
#[test]
fn effects_of_one_shape_are_builds_of_their_own() {
    let list = crate::anim::read(TIMING, &shapes());
    let target = |id| crate::anim::Target {
        id,
        text: true,
        group: 0,
    };
    let (part, fade) = (&list[0], &list[1]);
    // The part of the text of shape 7 stays in its own.
    let of = [
        (fade, target(8)),
        (part, target(7)),
        (fade, target(7)),
        (fade, target(8)),
    ];
    let out = crate::anim::write(None, &of, &file_ids()).unwrap();
    let builds = &out[out.find("<p:bldLst>").unwrap()..out.find("</p:bldLst>").unwrap()];
    assert_eq!(
        builds,
        concat!(
            "<p:bldLst>",
            r#"<p:bldP spid="7" grpId="0" build="p"/>"#,
            r#"<p:bldP spid="7" grpId="1" animBg="1"/>"#,
            r#"<p:bldP spid="8" grpId="0" animBg="1"/>"#,
            r#"<p:bldP spid="8" grpId="1" animBg="1"/>"#,
        )
    );
    assert_eq!(out.matches(r#"grpId="1" nodeType"#).count(), 2);
}

#[test]
fn animations_are_written_and_read_back() {
    let (mut p, file, slide, ids) = deck();
    let animations = sample(&ids);
    p.apply(&SlideOp::SetAnimations { slide, animations })
        .unwrap();
    let bytes = file.save(&p).unwrap();
    check_package(&bytes);
    let (mut q, again) = open(&bytes).unwrap();
    assert_eq!(listed(&q), listed(&p));
    // An unchanged list leaves the file as it is.
    assert_eq!(again.save(&q).unwrap(), bytes);
    // Another order, and a shape that goes.
    let slide = q.slide_ids()[0];
    let mut list = q.slide(slide).unwrap().animations.clone();
    list.swap(1, 4);
    let gone = list[2].shape;
    q.apply(&SlideOp::SetAnimations {
        slide,
        animations: list,
    })
    .unwrap();
    q.apply(&SlideOp::DeleteShape { slide, shape: gone })
        .unwrap();
    let bytes = again.save(&q).unwrap();
    check_package(&bytes);
    let (r, again) = open(&bytes).unwrap();
    let names: Vec<_> = listed(&r).into_iter().map(|a| a.0).collect();
    assert_eq!(names, ["S0", "S1", "S0", "S1"]);
    // None left: no timing at all.
    let mut r = r;
    let slide = r.slide_ids()[0];
    r.apply(&SlideOp::SetAnimations {
        slide,
        animations: Vec::new(),
    })
    .unwrap();
    let bytes = again.save(&r).unwrap();
    let pkg = ed_opc::Package::open(&bytes).unwrap();
    let xml = std::str::from_utf8(pkg.part("/ppt/slides/slide1.xml").unwrap()).unwrap();
    assert!(!xml.contains("timing"), "{xml}");
}

#[test]
fn a_duplicate_slide_animates_its_own_shapes() {
    let (mut p, file, slide, ids) = deck();
    let animations = sample(&ids);
    p.apply(&SlideOp::SetAnimations { slide, animations })
        .unwrap();
    let op = p.duplicate_slide(slide).unwrap();
    p.apply(&op).unwrap();
    let copy = p.slide_ids()[1];
    let steps = |p: &Presentation, s| p.slide(s).unwrap().animation_steps();
    assert_eq!(steps(&p, copy).len(), 3);
    assert_eq!(steps(&p, copy), steps(&p, slide));
    let (q, _) = open(&file.save(&p).unwrap()).unwrap();
    assert_eq!(steps(&q, q.slide_ids()[1]), steps(&p, slide));
}

/// Written the way PowerPoint writes it: a wipe by paragraph, then a fade.
const TIMING: &str = r#"<p:timing><p:tnLst><p:par><p:cTn id="1" dur="indefinite" restart="never" nodeType="tmRoot"><p:childTnLst><p:seq concurrent="1" nextAc="seek"><p:cTn id="2" dur="indefinite" nodeType="mainSeq"><p:childTnLst><p:par><p:cTn id="3" fill="hold"><p:stCondLst><p:cond delay="indefinite"/></p:stCondLst><p:childTnLst><p:par><p:cTn id="4" fill="hold"><p:stCondLst><p:cond delay="0"/></p:stCondLst><p:childTnLst><p:par><p:cTn id="5" presetID="22" presetClass="entr" presetSubtype="4" fill="hold" nodeType="clickEffect"><p:stCondLst><p:cond delay="0"/></p:stCondLst><p:childTnLst><p:set><p:cBhvr><p:cTn id="6" dur="1" fill="hold"><p:stCondLst><p:cond delay="0"/></p:stCondLst></p:cTn><p:tgtEl><p:spTgt spid="7"><p:txEl><p:pRg st="0" end="0"/></p:txEl></p:spTgt></p:tgtEl><p:attrNameLst><p:attrName>style.visibility</p:attrName></p:attrNameLst></p:cBhvr><p:to><p:strVal val="visible"/></p:to></p:set><p:animEffect transition="in" filter="wipe(down)"><p:cBhvr><p:cTn id="7" dur="750"/><p:tgtEl><p:spTgt spid="7"><p:txEl><p:pRg st="0" end="0"/></p:txEl></p:spTgt></p:tgtEl></p:cBhvr></p:animEffect></p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par><p:par><p:cTn id="8" fill="hold"><p:stCondLst><p:cond delay="750"/></p:stCondLst><p:childTnLst><p:par><p:cTn id="9" presetID="10" presetClass="entr" presetSubtype="0" fill="hold" nodeType="afterEffect"><p:stCondLst><p:cond delay="200"/></p:stCondLst><p:childTnLst><p:set><p:cBhvr><p:cTn id="10" dur="1" fill="hold"><p:stCondLst><p:cond delay="0"/></p:stCondLst></p:cTn><p:tgtEl><p:spTgt spid="8"/></p:tgtEl><p:attrNameLst><p:attrName>style.visibility</p:attrName></p:attrNameLst></p:cBhvr><p:to><p:strVal val="visible"/></p:to></p:set><p:animEffect transition="in" filter="fade"><p:cBhvr><p:cTn id="11" dur="500"/><p:tgtEl><p:spTgt spid="8"/></p:tgtEl></p:cBhvr></p:animEffect></p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:seq></p:childTnLst></p:cTn></p:par></p:tnLst><p:bldLst><p:bldP spid="7" grpId="0" build="p"/></p:bldLst></p:timing>"#;

fn shapes() -> std::collections::HashMap<u32, ShapeId> {
    [(7, ShapeId(70)), (8, ShapeId(80))].into()
}

fn file_ids() -> std::collections::HashMap<ShapeId, u32> {
    shapes()
        .into_iter()
        .map(|(id, shape)| (shape, id))
        .collect()
}

/// Between `from` and the next `to`.
fn between<'a>(text: &'a str, from: &str, to: &str) -> &'a str {
    let text = &text[text.find(from).unwrap()..];
    &text[..text.find(to).unwrap()]
}

/// The frame of the sequences is what real PowerPoint wrote for the same
/// effects, but for the ids.
#[test]
fn a_click_on_a_shape_plays_a_sequence_of_its_own() {
    use AnimationStart::{AfterPrevious, OnClick};
    let effect = |shape, start, trigger| Animation {
        start,
        trigger,
        ..Animation::new(
            ShapeId(shape),
            AnimationEffect::Fade,
            AnimationKind::Entrance,
        )
    };
    let button = Some(ShapeId(80));
    let list = [
        effect(70, OnClick, None),
        effect(70, OnClick, button),
        effect(80, AfterPrevious, button),
        effect(70, OnClick, button),
        // On itself.
        effect(70, OnClick, Some(ShapeId(70))),
    ];
    let target = |a: &Animation| crate::anim::Target {
        id: file_ids()[&a.shape],
        text: true,
        group: 0,
    };
    let all: Vec<_> = list.iter().map(|a| (a, target(a))).collect();
    let out = crate::anim::write(None, &all, &file_ids()).unwrap();
    assert_eq!(crate::anim::read(&out, &shapes()), list);
    let own = between(&out, "restart=\"whenNotActive\"", "<p:cTn id=\"11\"");
    assert_eq!(
        own,
        concat!(
            r#"restart="whenNotActive" fill="hold" evtFilter="cancelBubble" nodeType="interactiveSeq">"#,
            r#"<p:stCondLst><p:cond evt="onClick" delay="0"><p:tgtEl><p:spTgt spid="8"/></p:tgtEl></p:cond></p:stCondLst>"#,
            r#"<p:endSync evt="end" delay="0"><p:rtn val="all"/></p:endSync><p:childTnLst>"#,
            r#"<p:par><p:cTn id="9" fill="hold"><p:stCondLst><p:cond delay="0"/></p:stCondLst><p:childTnLst>"#,
            r#"<p:par><p:cTn id="10" fill="hold"><p:stCondLst><p:cond delay="0"/></p:stCondLst><p:childTnLst><p:par>"#,
        )
    );
    assert!(out.contains(concat!(
        r#"</p:cTn><p:nextCondLst><p:cond evt="onClick" delay="0"><p:tgtEl><p:spTgt spid="8"/>"#,
        r#"</p:tgtEl></p:cond></p:nextCondLst></p:seq>"#
    )));
    // One slide sequence, and four effects of the first shape with a number
    // each.
    assert_eq!(out.matches("mainSeq").count(), 1);
    assert_eq!(out.matches(r#"<p:bldP spid="7""#).count(), 4);
    // Written again over itself, without the slide's own.
    let again = crate::anim::write(Some(&out), &all[1..], &file_ids()).unwrap();
    assert_eq!(crate::anim::read(&again, &shapes()), list[1..]);
    assert_eq!(again.matches("<p:seq ").count(), 2);
    // Without the button its effects are the slide's.
    let some = [(ShapeId(70), 7)].into();
    let own = crate::anim::write(None, &all, &some).unwrap();
    let back = crate::anim::read(&own, &shapes());
    assert_eq!(back.iter().filter(|a| a.trigger.is_none()).count(), 4);
}

/// What begins with something else than a click on a shape stays.
#[test]
fn other_sequences_stay() {
    let button = Animation {
        trigger: Some(ShapeId(80)),
        ..Animation::new(ShapeId(70), AnimationEffect::Fade, AnimationKind::Entrance)
    };
    let target = crate::anim::Target {
        id: 7,
        text: true,
        group: 0,
    };
    let list = [(&button, target)];
    let old = crate::anim::write(None, &list, &file_ids()).unwrap();
    let old = old.replace("evt=\"onClick\"", "evt=\"onDblClick\"");
    assert!(crate::anim::read(&old, &shapes()).is_empty());
    let both = crate::anim::write(Some(&old), &list, &file_ids()).unwrap();
    assert!(both.contains(between(&old, "<p:seq ", "</p:seq>")));
    assert_eq!(crate::anim::read(&both, &shapes()), [button.clone()]);
    assert!(both.contains(r#"<p:bldP spid="7" grpId="1""#));
    let without = crate::anim::write(Some(&both), &[], &file_ids()).unwrap();
    assert!(without.contains(between(&old, "<p:seq ", "</p:seq>")));
    assert_eq!(without.matches("<p:seq ").count(), 1);
}

#[test]
fn a_trigger_that_goes_leaves_its_effects_to_the_slide() {
    let (mut p, file, slide, ids) = deck();
    let mut animations = sample(&ids);
    for a in &mut animations[3..] {
        a.trigger = Some(ids[2]);
    }
    p.apply(&SlideOp::SetAnimations { slide, animations })
        .unwrap();
    let bytes = file.save(&p).unwrap();
    check_package(&bytes);
    let (mut q, again) = open(&bytes).unwrap();
    let slide = q.slide_ids()[0];
    let all = &q.slide(slide).unwrap().animations;
    let third = all[2].shape;
    assert_eq!(all.iter().filter(|a| a.trigger == Some(third)).count(), 3);
    q.apply(&SlideOp::DeleteShape {
        slide,
        shape: third,
    })
    .unwrap();
    let bytes = again.save(&q).unwrap();
    check_package(&bytes);
    let (r, _) = open(&bytes).unwrap();
    let names: Vec<_> = listed(&r).into_iter().map(|a| a.0).collect();
    assert_eq!(names, ["S0", "S1", "S0", "S1"]);
    let left = &r.slide(r.slide_ids()[0]).unwrap().animations;
    assert!(left.iter().all(|a| a.trigger.is_none()));
}

#[test]
fn unknown_effects_keep_their_markup() {
    let list = crate::anim::read(TIMING, &shapes());
    let [wipe, fade] = &list[..] else {
        panic!("{list:?}");
    };
    let AnimationEffect::Other { name, .. } = &wipe.effect else {
        panic!("{wipe:?}");
    };
    assert_eq!(name, "Wipe, part of the text");
    assert_eq!((wipe.shape, wipe.duration), (ShapeId(70), 750));
    assert_eq!(fade.effect, AnimationEffect::Fade);
    assert_eq!((fade.duration, fade.delay), (500, 200));
    assert_eq!(fade.start, AnimationStart::AfterPrevious);
    // The fade first: the wipe goes on with all it had.
    let target = |id| crate::anim::Target {
        id,
        text: id == 7,
        group: 0,
    };
    let list = [(fade, target(8)), (wipe, target(7))];
    let out = crate::anim::write(Some(TIMING), &list, &file_ids()).unwrap();
    assert!(out.contains(r#"filter="wipe(down)""#) && out.contains("p:pRg"));
    assert!(out.contains(r#"build="p""#));
    let back = crate::anim::read(&out, &shapes());
    assert_eq!(back[0], *fade);
    assert_eq!((back[1].shape, back[1].start), (wipe.shape, wipe.start));
    // Every time node has an id of its own.
    let ids: Vec<&str> = out
        .split("<p:cTn id=\"")
        .skip(1)
        .map(|s| s.split('"').next().unwrap())
        .collect();
    let mut once = ids.clone();
    once.sort_unstable();
    once.dedup();
    assert_eq!(once.len(), ids.len());
}

#[test]
fn a_chart_on_a_slide_brings_its_part() {
    let (p, _) = open(&data_file("python-pptx.pptx")).unwrap();
    let slide = p.slide(p.slide_ids()[3]).unwrap();
    let chart = slide.shapes.iter().find_map(|s| s.chart.as_ref()).unwrap();
    let xml = std::str::from_utf8(&chart.0).unwrap();
    assert!(xml.contains("chartSpace"));
}

proptest! {
    #[test]
    fn damaged_timing_never_panics(at in any::<usize>(), junk in proptest::collection::vec(any::<char>(), 0..12), cut in 0usize..80) {
        let at = at % TIMING.len();
        let end = (at + cut).min(TIMING.len());
        let junk: String = junk.into_iter().collect();
        let text = format!("{}{junk}{}", &TIMING[..at], &TIMING[end..]);
        let list = crate::anim::read(&text, &shapes());
        let target = crate::anim::Target { id: 7, text: true, group: 0 };
        let list: Vec<_> = list.iter().map(|a| (a, target)).collect();
        let _ = crate::anim::write(Some(&text), &list, &file_ids());
    }

    #[test]
    fn random_bytes_as_timing_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..300)) {
        let text = String::from_utf8_lossy(&bytes);
        prop_assert!(crate::anim::read(&text, &shapes()).is_empty());
        let _ = crate::anim::write(Some(&text), &[], &file_ids());
    }
}
