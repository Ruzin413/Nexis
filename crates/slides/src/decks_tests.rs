//! Decks with everything that is offered, to open in the real PowerPoint:
//! `ED_DECKS=folder python tools/check.py test ed-slides -- --include-ignored in_a_file`

use ed_model::slide_ops::SlideOp;
use ed_model::slides::Transition;
use ed_render::Rect;
use ed_text::FakeShaper;

use crate::SlideEditor;
use crate::effects_list::{animation, offered};
use crate::shapes::NewShape;
use crate::transitions_list::{OFFERED, kind_of};

fn save(e: &SlideEditor<FakeShaper>, file: &ed_pptx::PptxFile, name: &str) {
    let folder = std::env::var("ED_DECKS").expect("the folder to write to");
    let path = std::path::Path::new(&folder).join(name);
    std::fs::write(path, file.save(e.presentation()).unwrap()).unwrap();
}

#[test]
#[ignore]
fn every_transition_in_a_file() {
    let (pres, file) = ed_pptx::blank().unwrap();
    let mut e = SlideEditor::new(FakeShaper, pres);
    let keys: Vec<&str> = OFFERED
        .iter()
        .flat_map(|o| o.options)
        .map(|o| o.1)
        .collect();
    for _ in 1..keys.len() {
        e.duplicate_slide().unwrap();
    }
    let ids = e.presentation().slide_ids().to_vec();
    let ops = ids
        .iter()
        .zip(&keys)
        .map(|(slide, key)| SlideOp::SetTransition {
            slide: *slide,
            transition: Some(Transition::new(kind_of(key))),
        });
    let ops = ops.collect();
    e.change("All", ops).unwrap();
    println!("transitions: {}", keys.join("\n"));
    save(&e, &file, "transitions.pptx");
}

#[test]
#[ignore]
fn every_effect_in_a_file() {
    let (pres, file) = ed_pptx::blank().unwrap();
    let mut e = SlideEditor::new(FakeShaper, pres);
    let all: Vec<_> = offered()
        .iter()
        .flat_map(|o| {
            o.options()
                .map(move |(option, preset)| (o.name, option, preset))
        })
        .collect();
    // One slide for each effect.
    for (_, _, preset) in &all {
        e.duplicate_slide().unwrap();
        let slide = *e.presentation().slide_ids().last().unwrap();
        e.go_to(e.presentation().slide_ids().len() - 1);
        let kind = NewShape::Rect;
        let shape = e
            .insert_shape(kind, Rect::new(300.0, 200.0, 200.0, 100.0))
            .unwrap();
        let animations = vec![animation(shape, *preset).unwrap()];
        let op = SlideOp::SetAnimations { slide, animations };
        e.change("All", vec![op]).unwrap();
    }
    for (name, option, preset) in &all {
        println!("effect {preset:?} {name} {option}");
    }
    save(&e, &file, "effects.pptx");
}
