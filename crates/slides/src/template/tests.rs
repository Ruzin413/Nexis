use ed_model::history::Document;
use ed_model::slides::{Presentation, ShapeKind, SlideId};
use ed_text::FakeShaper;
use proptest::prelude::*;

use super::*;
use crate::{Renderer, SlideEditor};

fn texts(pres: &Presentation, slide: SlideId) -> String {
    let mut out = String::new();
    for s in &pres.slide(slide).unwrap().shapes {
        s.visit(&mut |s| {
            if let Some(t) = s.text() {
                out += &t.to_plain();
                out.push('\n');
            }
            if let ShapeKind::Table(t) = &s.kind {
                for c in t.rows.iter().flat_map(|r| &r.cells) {
                    out += &c.text.to_plain();
                    out.push('\n');
                }
            }
        });
    }
    out
}

#[test]
fn all_recipes_can_be_read_and_made() {
    assert_eq!(ours::all().len(), 20);
    // With this folder set the files stay there, for the real PowerPoint.
    let folder = std::env::var_os("NEXIS_TEMPLATES").map(std::path::PathBuf::from);
    for o in ours::all() {
        let made = make(&o.recipe).unwrap_or_else(|e| panic!("{}: {e}", o.id));
        assert!(made.notes.is_empty(), "{}: {:?}", o.id, made.notes);
        assert_eq!(
            made.pres.slide_ids().len(),
            o.recipe.slides.len(),
            "{}",
            o.id
        );
        assert!((6..=20).contains(&o.recipe.slides.len()), "{}", o.id);
        assert_eq!(color_sets(&o.recipe).len(), 4, "{}", o.id);
        let about = About::of_file(&made.file, "");
        assert_eq!(about, o.recipe.about(), "{}", o.id);
        assert!(!about.description.is_empty() && !about.good_for.is_empty());
        for (id, s) in made.pres.slide_ids().iter().zip(&o.recipe.slides) {
            let there = texts(&made.pres, *id);
            for line in s.title.split('\u{b}') {
                assert!(there.contains(line), "{}: {line} in {there}", o.id);
            }
        }
        // Every ornament has a kind that is drawn.
        for d in &o.recipe.decor {
            assert!(is_decoration(&d.kind), "{}: {}", o.id, d.kind);
        }
        let bytes = made.file.save(&made.pres).unwrap();
        assert!(bytes.len() < 150_000, "{}: {}", o.id, bytes.len());
        if let Some(folder) = &folder {
            std::fs::create_dir_all(folder).unwrap();
            std::fs::write(folder.join(format!("{}.pptx", o.id)), &bytes).unwrap();
        }
        let (back, _) = ed_pptx::open(&bytes).unwrap();
        for (a, b) in made.pres.slide_ids().iter().zip(back.slide_ids()) {
            assert_eq!(texts(&made.pres, *a), texts(&back, *b), "{}", o.id);
        }
    }
}

#[test]
fn slides_can_be_laid_out() {
    for o in ours::all() {
        let made = make(&o.recipe).unwrap();
        let mut renderer = Renderer::new(FakeShaper);
        for id in made.pres.slide_ids() {
            let scene = renderer.scene(&made.pres, *id).unwrap();
            assert!(scene.items.len() > 1, "{}", o.id);
        }
    }
}

#[test]
fn an_empty_recipe_makes_a_presentation() {
    let made = make(&Recipe::default()).unwrap();
    assert_eq!(made.pres.slide_ids().len(), 1);
    assert_eq!(made.pres.masters.len(), 1);
    assert!(made.pres.layouts.len() >= 9);
    let read = Recipe::read("{}").unwrap();
    assert_eq!(read, Recipe::default());
}

#[test]
fn a_recipe_stays_the_same_when_written() {
    for o in ours::all() {
        let json = serde_json::to_string(&o.recipe).unwrap();
        assert_eq!(Recipe::read(&json).unwrap(), o.recipe, "{}", o.id);
    }
}

/// What an AI may write: numbers as text, other names, too much.
const LOOSE: &str = r#"[
    {"kind": "cards", "items": [{"title": "One", "description": ["a", "b"]}, {"name": 2, "text": 3.5}]},
    {"kind": "columns", "items": [{"head": "Left"}, {"head": "Right"}], "columns": 99},
    {"kind": "steps", "items": [{"head": "Ask"}, {"head": "Build", "text": "now"}], "style": "nonsense"},
    {"kind": "numbers", "items": [{"value": 42, "label": "answers"}, {"number": "7 %"}]},
    {"kind": "time_line", "items": [{"when": 2024, "head": "Start"}, {"date": "2026", "head": "End"}]},
    {"kind": "gantt", "periods": [1, 2, 3], "rows": [{"name": "Work", "bars": [{"text": "All", "from": -5, "to": 99}]}]},
    {"kind": "agenda", "items": [{"sign": "9:00", "head": "Welcome"}, {"icon": "coffee", "head": "Break"}]},
    {"kind": "cycle", "middle": "Water", "items": [{"head": "Rain"}, {"head": "River"}, {"head": "Sea"}]},
    {"kind": "table", "rows": [["Name", "Sum"], ["A", 12], ["B"]], "total": true},
    {"kind": "chart", "type": "pie", "names": ["A", "B"], "series": [{"name": "Share", "data": ["40", 60, 7]}]},
    {"kind": "chart", "names": [2024, 2025], "series": [{"values": [1]}, {"values": [2, 3]}], "source": "Own numbers"},
    {"kind": "dashboard", "items": [{"value": 12, "label": "orders", "strong": true}, {"head": "Income", "wide": 2, "high": 2, "chart": {"type": "line", "names": ["A", "B"], "series": [{"name": "x", "values": [1, 2]}]}}, {"head": "Next", "text": "Something", "wide": 9}]},
    {"kind": "quote", "text": "Less is more.", "author": "Somebody"},
    {"kind": "picture", "caption": "The new house"},
    {"kind": "cards"}, {"kind": "chart"}, {"kind": "table"}, {"kind": "plan"}
]"#;

#[test]
fn blocks_go_on_slides_of_any_design() {
    let blocks: Vec<Block> = serde_json::from_str(LOOSE).unwrap();
    let foreign = include_bytes!("../../../pptx/tests/data/powerpoint.pptx");
    let own = make(&ours::all()[0].recipe).unwrap().pres;
    let decks = [
        ed_pptx::blank().unwrap().0,
        ed_pptx::open(foreign).unwrap().0,
        own,
    ];
    for pres in decks {
        let mut e = SlideEditor::new(FakeShaper, pres);
        for block in &blocks {
            let before = e.presentation().clone();
            let at = e.current();
            e.add_block_slide("A title", block.clone()).unwrap();
            assert_eq!(e.current(), at + 1);
            let slide = e.current_slide().unwrap();
            let there = texts(e.presentation(), slide);
            assert!(there.contains("A title"), "{block:?}: {there}");
            // Nothing is left empty and nothing lies outside.
            let size = e.presentation().size;
            for s in &e.presentation().slide(slide).unwrap().shapes {
                let Some(t) = e.presentation().shape_transform(slide, s.id) else {
                    continue;
                };
                let b = t.bounds();
                assert!(
                    b.x >= -20_000 && b.x + b.width <= size.width + 20_000,
                    "{block:?} {b:?}"
                );
                assert!(
                    b.y >= -20_000 && b.y + b.height <= size.height + 20_000,
                    "{block:?} {b:?}"
                );
            }
            assert!(e.undo());
            assert_eq!(e.presentation().slide_ids(), before.slide_ids());
            assert!(e.redo());
        }
        let ids = e.presentation().slide_ids().len();
        assert!(ids >= blocks.len());
    }
}

#[test]
fn a_chart_on_a_new_slide_is_saved_with_its_numbers() {
    let (pres, file) = ed_pptx::blank().unwrap();
    let mut e = SlideEditor::new(FakeShaper, pres);
    let chart = Block::Chart(Chart {
        kind: "bar".into(),
        names: vec!["North".into(), "South".into()],
        series: vec![Series {
            name: "Sales".into(),
            values: vec![12.5, 40.0],
        }],
        ..Chart::default()
    });
    let notes = e.add_block_slide("Sales", chart).unwrap();
    assert!(notes.is_empty(), "{notes:?}");
    let bytes = file.save(e.presentation()).unwrap();
    let (back, _) = ed_pptx::open(&bytes).unwrap();
    let slide = back.slide(back.slide_ids()[1]).unwrap();
    let shape = slide.shapes.iter().find(|s| s.chart.is_some()).unwrap();
    let xml = String::from_utf8(shape.chart.as_ref().unwrap().0.to_vec()).unwrap();
    assert!(xml.contains("<c:v>12.5</c:v>") && xml.contains("North"));
    let book = shape.chart_data.as_ref().unwrap();
    let book = ed_opc::Package::open(&book.0).unwrap();
    let sheet = book.part("/xl/worksheets/sheet1.xml").unwrap();
    assert!(String::from_utf8_lossy(sheet).contains("<v>40</v>"));
}

#[test]
fn too_much_is_told() {
    let long = "Many words that say little about nothing in particular. ".repeat(60);
    let items = (0..12).map(|n| Item {
        head: format!("Card {n}"),
        text: long.clone(),
        ..Item::default()
    });
    let block = Block::Cards(Items {
        items: items.collect(),
        ..Items::default()
    });
    let mut e = SlideEditor::new(FakeShaper, ed_pptx::blank().unwrap().0);
    let notes = e.add_block_slide("Too much", block).unwrap().join("\n");
    assert!(notes.contains("Only the first 8 of 12"), "{notes}");
    assert!(notes.contains("does not fit"), "{notes}");
}

#[test]
fn a_slide_with_text_beside_a_block() {
    let mut pres = make(&ours::all()[1].recipe).unwrap().pres;
    let before = pres.clone();
    let slide = Slide {
        title: "Why".into(),
        text: "First\n\tdeeper\nSecond".into(),
        show: Some(serde_json::from_str(r#"{"kind":"quote","text":"Yes."}"#).unwrap()),
        notes: "Speak slowly.".into(),
        ..Slide::default()
    };
    let first = pres.slide_ids()[0];
    let (op, notes) = new_slide(&mut pres, Some(first), &slide).unwrap();
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(pres.slide_ids(), before.slide_ids());
    pres.apply(&op).unwrap();
    let id = pres.slide_ids()[1];
    let there = texts(&pres, id);
    for t in ["Why", "First\ndeeper\nSecond", "Yes."] {
        assert!(there.contains(t), "{there}");
    }
    assert_eq!(
        pres.slide(id).unwrap().notes.as_deref(),
        Some("Speak slowly.")
    );
}

#[test]
fn colors_of_a_template_are_its_variants() {
    let recipe = &ours::all()[0].recipe;
    let sets = color_sets(recipe);
    let mut e = SlideEditor::new(FakeShaper, make(recipe).unwrap().pres);
    let shown = e.variants().unwrap();
    // Whichever it was made in, it has the same ones.
    for (set, (_, colors)) in sets.iter().enumerate() {
        let made = make_with(recipe, set, None).unwrap();
        let e = SlideEditor::new(FakeShaper, made.pres);
        assert_eq!(e.variants().unwrap(), shown);
        let slide = e.current_slide().unwrap();
        let now = e.presentation().colors(slide).unwrap().0.colors;
        assert_eq!(now, *colors);
    }
    assert_eq!(shown.to_vec(), sets.iter().map(|s| s.1).collect::<Vec<_>>());
    e.set_variant(3).unwrap();
    let slide = e.current_slide().unwrap();
    assert_eq!(e.presentation().colors(slide).unwrap().0.colors, sets[3].1);
    assert_eq!(e.variants().unwrap(), shown);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]
    /// Whatever a recipe says, there is a presentation.
    #[test]
    fn nonsense_still_makes_slides(
        name in ".{0,30}",
        color in "[0-9a-zA-Z#~!@]{0,9}",
        word in ".{0,200}",
        v in proptest::array::uniform4(proptest::num::f64::ANY),
        page in "(title|content|two|picture|quote|only|blank|own|\\*|)",
        which in 0..18usize,
    ) {
        let blocks: Vec<Block> = serde_json::from_str(LOOSE).unwrap();
        let place = Place {
            at: Some(v),
            size: Some(v[0]),
            color: Some(color.clone()),
            align: Some(word.clone()),
            ..Place::default()
        };
        let recipe = Recipe {
            name: name.clone(),
            size: Some([v[0], v[1]]),
            colors: vec![ColorSet { text: color.clone(), back: color.clone(), ..Default::default() }; 6],
            fonts: Fonts { head: word.clone(), body: name.clone() },
            back: [(page.clone(), Back::One(color.clone()))].into(),
            look: Look {
                title: v[0], text: v[1], corner: v[2], line: v[3], spacing: v[0],
                number: v, fill: color.clone(), accent: color.clone(), bullet: word.clone(),
                ..Look::default()
            },
            pages: [(page.clone(), Page {
                title: Some(place.clone()),
                texts: Some(vec![place]),
                frames: Some(vec![Frame { at: Some(v), turn: Some(v[0]), border: Some(v[1]), ..Default::default() }]),
                area: Some(v),
                ..Page::default()
            })].into(),
            slides: vec![
                Slide { page: page.clone(), title: word.clone(), text: word.clone(), ..Slide::default() },
                Slide { page, title: word.clone(), show: Some(blocks[which].clone()), ..Slide::default() },
                Slide { title: name, text: word, show: Some(blocks[which].clone()), ..Slide::default() },
            ],
            ..Recipe::default()
        };
        let made = make(&recipe).unwrap();
        prop_assert_eq!(made.pres.slide_ids().len(), 3);
    }

    #[test]
    fn broken_recipes_are_errors_not_panics(cut in 0..6000usize) {
        let text = include_str!("recipes/pitch.json");
        let cut: String = text.chars().take(cut).collect();
        let _ = Recipe::read(&cut);
    }
}

#[test]
fn a_logo_is_on_the_pages() {
    let logo = Logo {
        bytes: include_bytes!("../../../../assets/brand/nexis-192.png").to_vec(),
        kind: "png",
        width: 192,
        height: 192,
    };
    let made = make_with(&ours::all()[0].recipe, 0, Some(&logo)).unwrap();
    let bytes = made.file.save(&made.pres).unwrap();
    let (back, _) = ed_pptx::open(&bytes).unwrap();
    let layouts = back.layouts.values();
    let has = |l: &ed_model::slides::Layout| {
        let mut all = l.shapes.iter();
        all.any(|s| matches!(&s.kind, ShapeKind::Picture(p) if back.media.contains_key(&p.media)))
    };
    // All but the empty page.
    assert_eq!(
        layouts.clone().filter(|l| has(l)).count() + 1,
        layouts.count()
    );
    if let Some(folder) = std::env::var_os("NEXIS_TEMPLATES") {
        std::fs::create_dir_all(&folder).unwrap();
        let file = std::path::Path::new(&folder).join("with-logo.pptx");
        std::fs::write(file, bytes).unwrap();
    }
}

#[test]
fn ornaments_behind_text_are_told() {
    // Ours have none.
    for o in super::ours::all() {
        assert_eq!(super::covered_text(&o.recipe), [], "{}", o.id);
    }
    let mut recipe = super::ours::all()[0].recipe.clone();
    recipe.decor.push(super::Decor {
        kind: "tiles".into(),
        on: vec!["closing".into()],
        at: Some([0.0, 0.0, 1280.0, 720.0]),
        colors: vec!["accent1".into(), "back".into(), "text".into()],
        size: Some(60.0),
        ..Default::default()
    });
    let told = super::covered_text(&recipe);
    assert!(
        !told.is_empty() && told.iter().all(|t| t.0 == "closing"),
        "{told:?}"
    );
}
