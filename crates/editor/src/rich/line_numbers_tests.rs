//! Numbers beside the lines.

use ed_model::doc::{Columns, LineNumbers, LineRestart, Pos, SectionStart};
use ed_render::Item;

use super::*;

type Ed = DocEditor<ed_text::FakeShaper>;

/// Three empty lines come before "Body 0" in none of the counts: the new
/// document's empty paragraph is line 1.
fn with(n: usize, restart: LineRestart, every: u32) -> Ed {
    let mut e = super::header_tests::editor(super::header_tests::doc(n));
    let numbers = LineNumbers {
        restart,
        every,
        ..LineNumbers::default()
    };
    assert!(e.set_line_numbers(SetupScope::WholeDocument, Some(numbers)));
    e
}

/// By page: the numbers left of the text and what is beside them.
fn numbers(e: &mut Ed) -> Vec<Vec<(u32, String)>> {
    e.lay_out_all();
    let pages = e.page_list();
    let mut out = Vec::new();
    for page in &pages {
        let mut texts: Vec<(i32, f32, String)> = Vec::new();
        for item in e.print_page(page).items {
            if let Item::Glyphs { origin, glyphs, .. } = item {
                let text = glyphs.iter().filter_map(|g| char::from_u32(g.id));
                texts.push((origin.y.round() as i32, origin.x, text.collect()));
            }
        }
        let mut lines = Vec::new();
        for (y, x, text) in &texts {
            let Ok(n) = text.parse() else { continue };
            let beside = |t: &&(i32, f32, String)| t.0 == *y && t.1 > *x;
            let near = |a: &&(i32, f32, String), b: &&(i32, f32, String)| a.1.total_cmp(&b.1);
            let beside = texts.iter().filter(beside).min_by(near);
            lines.push((n, beside.map_or(String::new(), |t| t.2.clone())));
        }
        out.push(lines);
    }
    out
}

#[test]
fn lines_are_numbered_from_the_top_of_every_page() {
    let mut e = with(120, LineRestart::Page, 1);
    let pages = numbers(&mut e);
    assert!(pages.len() > 2);
    for page in &pages {
        let own: Vec<u32> = page.iter().map(|l| l.0).collect();
        assert_eq!(own, (1..=own.len() as u32).collect::<Vec<_>>());
    }
    assert_eq!(pages[0][1], (2, "Body 0".into()));
    let all: usize = pages.iter().map(Vec::len).sum();
    assert_eq!(all, 121);
}

#[test]
fn numbers_go_on_over_pages_and_every_fifth_can_show() {
    let mut e = with(120, LineRestart::Never, 5);
    let all: Vec<(u32, String)> = numbers(&mut e).concat();
    let want: Vec<(u32, String)> = (1..=24)
        .map(|k| (k * 5, format!("Body {}", k * 5 - 2)))
        .collect();
    assert_eq!(all, want);
    // A line more moves the numbers after it; a paragraph can do without.
    let b = e.doc().body()[11];
    e.select_range(Pos::new(b, 0), Pos::new(b, 0));
    e.newline();
    assert_eq!(numbers(&mut e).concat()[23], (120, "Body 117".into()));
    e.undo();
    e.leave_out_line_numbers(true);
    let all = numbers(&mut e).concat();
    assert_eq!(
        (&all[1], &all[2]),
        (&(10, "Body 8".into()), &(15, "Body 14".into()))
    );
}

#[test]
fn numbers_begin_again_with_a_section_and_stand_beside_columns() {
    let mut e = with(100, LineRestart::Section, 1);
    let b = e.doc().body()[31];
    e.select_range(Pos::new(b, 0), Pos::new(b, 0));
    assert!(e.insert_section_break(SectionStart::Continuous));
    let all = numbers(&mut e).concat();
    let at = |all: &[(u32, String)], text: &str| all.iter().find(|l| l.1 == text).unwrap().0;
    assert_eq!(
        (
            at(&all, "Body 29"),
            at(&all, "Body 30"),
            at(&all, "Body 99")
        ),
        (31, 1, 70)
    );
    assert!(e.set_columns(SetupScope::ThisSection, Columns::equal(2, 720)));
    let all = numbers(&mut e).concat();
    assert_eq!(all.len(), 101);
    assert_eq!((at(&all, "Body 30"), at(&all, "Body 99")), (1, 70));
}

/// In view, the numbers are those of the printed page.
#[test]
fn numbers_in_the_middle_of_a_long_text_are_right() {
    for restart in [LineRestart::Page, LineRestart::Never] {
        let mut e = with(2000, restart, 1);
        let all = numbers(&mut e);
        let b = e.doc().body()[1501];
        e.set_viewport(200.0);
        e.select_range(Pos::new(b, 0), Pos::new(b, 0));
        e.core.reveal();
        e.display_list();
        while e.is_counting_lines() {
            e.display_list();
        }
        let mut seen = 0;
        let texts: Vec<(i32, String)> = e
            .display_list()
            .items
            .into_iter()
            .filter_map(|i| match i {
                Item::Glyphs { origin, glyphs, .. } => {
                    let text = glyphs.iter().filter_map(|g| char::from_u32(g.id));
                    Some((origin.y.round() as i32, text.collect()))
                }
                _ => None,
            })
            .collect();
        for (y, text) in &texts {
            if let Ok(n) = text.parse::<u32>() {
                let beside = texts.iter().find(|t| t.0 == *y && t.1.starts_with("Body"));
                let want = all.iter().flatten().find(|l| l.1 == beside.unwrap().1);
                assert_eq!(want.unwrap().0, n);
                seen += 1;
            }
        }
        assert!(seen >= 3, "{seen} {texts:?}");
    }
}
