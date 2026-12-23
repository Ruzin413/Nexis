use ed_model::history::Document;
use ed_model::slides::{Presentation, ShapeKind, SlideSize};
use proptest::prelude::*;

use super::*;
use crate::look_tests::check_package;
use crate::open;
use crate::tests::data_file;

/// Puts the slides at the end of the presentation. Returns the operations
/// that take them out again.
fn put(p: &mut Presentation, r: &Reused) -> Vec<SlideOp> {
    p.media.extend(r.media.clone());
    let mut undo = Vec::new();
    if let Some(pages) = &r.pages {
        let op = SlideOp::SetPages(Box::new(pages.clone()));
        undo.push(p.apply(&op).unwrap());
    }
    for (id, slide) in &r.slides {
        let index = p.slide_ids().len();
        let op = SlideOp::InsertSlide {
            index,
            // `None` only where there are no sections, and this file has two.
            section: p.section_for_insert(index),
            id: *id,
            slide: Box::new(slide.clone()),
        };
        undo.push(p.apply(&op).unwrap());
    }
    undo.reverse();
    undo
}

fn reopened(file: &PptxFile, p: &Presentation) -> (Presentation, Vec<String>) {
    let bytes = file.save(p).unwrap();
    check_package(&bytes);
    let package = Package::open(&bytes).unwrap();
    let parts = package.part_names().into_iter().map(str::to_string);
    let parts = parts.collect();
    (open(&bytes).unwrap().0, parts)
}

fn words(s: &Slide) -> Vec<String> {
    let text = |s: &ed_model::slides::Shape| Some(s.text()?.to_plain());
    s.shapes.iter().filter_map(text).collect()
}

fn count(parts: &[String], start: &str) -> usize {
    let own = parts.iter().filter(|p| p.starts_with(start));
    own.filter(|p| !p.contains("_rels")).count()
}

#[test]
fn slides_take_the_design_they_come_to() {
    let theirs = data_file("python-pptx.pptx");
    let (their, _) = open(&theirs).unwrap();
    let (mut p, file) = open(&data_file("powerpoint.pptx")).unwrap();
    let (masters, slides) = (p.masters.len(), p.slide_ids().len());
    let r = file.reuse(&p, &theirs, &[0, 1, 2, 3], false, None).unwrap();
    assert!(r.pages.is_none());
    put(&mut p, &r);
    let (back, parts) = reopened(&r.file, &p);
    assert_eq!(back.masters.len(), masters);
    assert_eq!(count(&parts, "/ppt/slideMasters/"), 1);
    assert_eq!(count(&parts, "/ppt/slides/"), slides + 4);
    let ids = &back.slide_ids()[slides..];
    let mut charts = 0;
    for (id, old) in ids.iter().zip(their.slide_ids()) {
        let (now, old) = (back.slide(*id).unwrap(), their.slide(*old).unwrap());
        let filled =
            |s: &Slide| -> Vec<String> { words(s).into_iter().filter(|w| !w.is_empty()).collect() };
        assert_eq!(filled(now), filled(old));
        assert_eq!(now.notes, old.notes);
        let (a, b) = (&back.layouts[&now.layout], &their.layouts[&old.layout]);
        assert_eq!(a.name, b.name);
        charts += now.shapes.iter().filter(|s| s.chart.is_some()).count();
        for s in &now.shapes {
            if let ShapeKind::Picture(p) = &s.kind {
                assert!(back.media.contains_key(&p.media));
            }
        }
    }
    assert_eq!(charts, 1);
    assert_eq!(count(&parts, "/ppt/charts/chart"), 1);
}

#[test]
fn slides_bring_their_own_design() {
    let theirs = data_file("python-pptx.pptx");
    let (mut their, their_file) = open(&theirs).unwrap();
    for m in their.masters.values_mut() {
        m.theme.colors[4] = 0x12_34_56;
    }
    let theirs = their_file.save(&their).unwrap();
    let (mut p, file) = open(&data_file("powerpoint.pptx")).unwrap();
    let start = p.clone();
    let layouts = p.layouts.len();
    let r = file.reuse(&p, &theirs, &[1], true, None).unwrap();
    let undo = put(&mut p, &r);
    let (back, parts) = reopened(&r.file, &p);
    assert_eq!(back.masters.len(), 2);
    assert_eq!(count(&parts, "/ppt/slideMasters/"), 2);
    assert_eq!(back.layouts.len(), layouts + their.layouts.len());
    let last = back.slide(*back.slide_ids().last().unwrap()).unwrap();
    let master = &back.masters[&back.layouts[&last.layout].master];
    assert_eq!(master.theme.colors[4], 0x12_34_56);
    let first = back.masters.values().next().unwrap();
    assert_ne!(first.theme.colors[4], 0x12_34_56);

    // Undone, nothing of them is in the file.
    for op in &undo {
        p.apply(op).unwrap();
    }
    assert!(p.masters == start.masters && p.layouts == start.layouts);
    let (back, parts) = reopened(&r.file, &p);
    assert_eq!(back.masters.len(), 1);
    assert_eq!(count(&parts, "/ppt/slideMasters/"), 1);
    assert_eq!(count(&parts, "/ppt/slides/"), start.slide_ids().len());
    assert_eq!(count(&parts, "/ppt/slideLayouts/"), layouts);
}

#[test]
fn slides_follow_the_size_and_can_be_taken_twice() {
    let theirs = data_file("python-pptx.pptx");
    let (mut p, file) = open(&data_file("powerpoint.pptx")).unwrap();
    let narrow = SlideSize {
        width: 9_144_000,
        height: 6_858_000,
    };
    let op = p.resize_op(narrow, false).unwrap();
    p.apply(&op).unwrap();
    let slides = p.slide_ids().len();
    let one = file.reuse(&p, &theirs, &[2, 0], true, None).unwrap();
    put(&mut p, &one);
    let two = one.file.reuse(&p, &theirs, &[0], true, None).unwrap();
    put(&mut p, &two);
    let (back, _) = reopened(&two.file, &p);
    assert_eq!(back.slide_ids().len(), slides + 3);
    assert_eq!(back.masters.len(), 3);
    assert_eq!(back.size, narrow);
    for m in back.masters.values() {
        for t in m.shapes.iter().filter_map(|s| s.transform) {
            assert!(t.x >= 0 && t.x + t.width <= narrow.width, "{t:?}");
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]
    #[test]
    fn broken_files_are_refused(at in 0usize..40_000, with in any::<[u8; 8]>()) {
        let mut theirs = data_file("python-pptx.pptx");
        let at = at.min(theirs.len() - 8);
        theirs[at..at + 8].copy_from_slice(&with);
        let (p, file) = open(&data_file("powerpoint.pptx")).unwrap();
        let _ = file.reuse(&p, &theirs, &[0, 2, 9], true, None);
    }
}
