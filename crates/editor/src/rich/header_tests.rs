//! Headers, footers and page numbers on the page.

use ed_model::doc::{
    Block, Container, Doc, HeaderKind, HeaderPages, HeaderPlace, PageField, ParaFormat, Paragraph,
    Section,
};
use ed_render::{Item, Point};
use ed_text::FakeShaper;

use super::*;

/// A4 is 1122.5 px high; with 96 px margins at top and bottom.
pub(super) fn doc(paragraphs: usize) -> Doc {
    let mut doc = ed_docx::blank();
    for i in 0..paragraphs {
        let p = Paragraph::new(&format!("Body {i}"), ParaFormat::default());
        doc.append(Container::Body, Block::Paragraph(p)).unwrap();
    }
    doc
}

fn place(kind: HeaderKind, pages: HeaderPages) -> HeaderPlace {
    HeaderPlace::new(Section::Last, kind, pages)
}

fn add(doc: &mut Doc, at: HeaderPlace, text: &str) {
    let p = Paragraph::new(text, ParaFormat::default());
    doc.append(Container::Header(at), Block::Paragraph(p))
        .unwrap();
}

pub(super) fn editor(doc: Doc) -> DocEditor<FakeShaper> {
    let mut e = DocEditor::new(FakeShaper, doc);
    e.set_viewport(1000.0);
    e.lay_out_all();
    e
}

/// The text printed on each page; the fake shaper's glyph ids are chars.
pub(super) fn printed(e: &mut DocEditor<FakeShaper>) -> Vec<Vec<(i32, String)>> {
    let pages = e.page_list();
    pages
        .iter()
        .map(|p| {
            let list = e.print_page(p);
            let mut lines: Vec<(i32, String)> = Vec::new();
            for item in &list.items {
                if let Item::Glyphs { origin, glyphs, .. } = item {
                    let text: String = glyphs.iter().filter_map(|g| char::from_u32(g.id)).collect();
                    match lines.iter_mut().find(|l| l.0 == origin.y.round() as i32) {
                        Some(l) => l.1.push_str(&text),
                        None => lines.push((origin.y.round() as i32, text)),
                    }
                }
            }
            lines
        })
        .collect()
}

pub(super) fn has(page: &[(i32, String)], text: &str) -> bool {
    page.iter().any(|l| l.1 == text)
}

#[test]
fn first_even_and_other_pages_show_their_own_headers() {
    let mut d = doc(120);
    d.page.first_page = true;
    d.page.even_and_odd = true;
    add(&mut d, place(HeaderKind::Header, HeaderPages::First), "one");
    add(&mut d, place(HeaderKind::Header, HeaderPages::Even), "even");
    add(
        &mut d,
        place(HeaderKind::Header, HeaderPages::Default),
        "odd",
    );
    let mut e = editor(d);
    let pages = printed(&mut e);
    assert!(pages.len() >= 4, "{}", pages.len());
    for (i, page) in pages.iter().enumerate() {
        let want = match i {
            0 => "one",
            i if i % 2 == 1 => "even",
            _ => "odd",
        };
        for text in ["one", "even", "odd"] {
            assert_eq!(has(page, text), text == want, "page {}: {text}", i + 1);
        }
    }
    // Every body line is printed once.
    for i in 0..120 {
        let text = format!("Body {i}");
        assert_eq!(pages.iter().filter(|p| has(p, &text)).count(), 1, "{text}");
    }
}

#[test]
fn page_numbers_are_live_and_in_place() {
    let mut e = editor(doc(120));
    e.open_header(HeaderKind::Footer);
    assert_eq!(e.header_open(), Some(HeaderKind::Footer));
    e.type_text("Page ");
    e.insert_page_field(PageField::Page);
    e.type_text(" of ");
    e.insert_page_field(PageField::PageCount);
    e.close_header();
    e.lay_out_all();
    let pages = printed(&mut e);
    let total = pages.len();
    for (i, page) in pages.iter().enumerate() {
        let chars = |s: &str| {
            let mut v: Vec<char> = s.chars().collect();
            v.sort_unstable();
            v
        };
        let want = format!("Page {} of {total}", i + 1);
        let line = page.iter().find(|l| l.1.contains("Page")).unwrap();
        assert_eq!(chars(&line.1), chars(&want));
        // The footer ends 708 twips = 47.2 px above the bottom of the paper.
        assert!(line.0 < 1122 - 47 && line.0 > 1122 - 96, "{}", line.0);
    }
}

#[test]
fn a_tall_header_pushes_the_text_down() {
    let mut e = editor(doc(3));
    let first = e.doc().body()[1];
    let before = e.core.origin(first).1;
    e.open_header(HeaderKind::Header);
    for _ in 0..8 {
        e.type_text("line");
        e.newline();
    }
    e.close_header();
    let after = e.core.origin(first).1;
    assert!(after > before + 50.0, "{before} {after}");
    while e.undo() {}
    assert_eq!(e.core.origin(first).1, before);
}

#[test]
fn double_clicks_go_into_a_header_and_back() {
    let mut e = editor(doc(3));
    let clean = e.doc().clone();
    let caret = e.selection();
    let in_header = Point { x: 200.0, y: 40.0 };
    let in_text = Point { x: 200.0, y: 200.0 };
    // Looking at an empty header leaves no trace.
    e.double_click(in_header);
    assert_eq!(e.header_open(), Some(HeaderKind::Header));
    e.close_header();
    assert_eq!(*e.doc(), clean);
    assert!(!e.is_modified());
    assert_eq!(e.selection(), caret);

    e.double_click(in_header);
    e.type_text("नेपाल");
    e.double_click(in_text);
    assert_eq!(e.header_open(), None);
    e.type_text("!");
    let header = Container::Header(place(HeaderKind::Header, HeaderPages::Default));
    let text = |e: &DocEditor<FakeShaper>| {
        let id = e.doc().children(header)?[0];
        Some(e.doc().paragraph(id)?.text.text.clone())
    };
    assert_eq!(text(&e).as_deref(), Some("नेपाल"));
    // Undo goes back to where each change was made.
    e.undo();
    assert_eq!(e.header_open(), None);
    e.undo();
    assert_eq!(e.header_open(), Some(HeaderKind::Header));
    e.undo();
    assert_eq!(e.header_open(), None);
    assert_eq!(*e.doc(), clean);
    e.redo();
    e.redo();
    assert_eq!(text(&e).as_deref(), Some("नेपाल"));
}

#[test]
fn a_section_starts_a_page_with_its_own_paper_and_header() {
    let mut d = doc(6);
    let end = d.body()[2];
    let portrait = d.page;
    d.add_section_break(end, portrait).unwrap();
    d.page.width = portrait.height;
    d.page.height = portrait.width;
    let first = HeaderPlace::new(
        Section::EndedBy(end),
        HeaderKind::Header,
        HeaderPages::Default,
    );
    add(&mut d, first, "first part");
    add(
        &mut d,
        place(HeaderKind::Header, HeaderPages::Default),
        "second",
    );
    let mut e = editor(d);
    let pages = printed(&mut e);
    assert_eq!(pages.len(), 2);
    assert!(has(&pages[0], "first part") && has(&pages[0], "Body 1"));
    assert!(has(&pages[1], "second") && has(&pages[1], "Body 2"));
    let list = e.page_list();
    assert!((list[0].width - list[1].height).abs() < 0.01);
    assert_eq!(list[1].x, 0.0);
    assert!((list[0].x - (list[1].width - list[0].width) / 2.0).abs() < 0.01);
    // Enter in the first section moves the break along.
    let p = e.doc().body()[1];
    e.select_range(Pos::new(p, 0), Pos::new(p, 0));
    e.newline();
    assert_eq!(e.page_list().len(), 2);
}

#[test]
fn a_long_paste_is_quick_and_undone_in_one_step() {
    let mut e = editor(doc(1));
    let before = e.doc().clone();
    let text: Vec<String> = (0..3000).map(|i| format!("पङ्क्ति {i}")).collect();
    let t = std::time::Instant::now();
    e.insert_text(&text.join("\n"), "Paste");
    let took = t.elapsed();
    assert_eq!(e.text(), format!("{}\nBody 0", text.join("\n")));
    assert!(took.as_secs() < 5, "{took:?}");
    e.undo();
    assert_eq!(*e.doc(), before);
}

#[test]
fn a_page_break_moves_the_rest_to_the_next_page() {
    let mut e = editor(doc(2));
    let before = e.doc().clone();
    let id = e.doc().body()[1];
    e.select_range(Pos::new(id, 5), Pos::new(id, 5));
    e.page_break();
    let pages = printed(&mut e);
    assert_eq!(pages.len(), 2);
    assert!(has(&pages[0], "Body ") && has(&pages[1], "0") && has(&pages[1], "Body 1"));
    assert_eq!(e.page_info(), (2, 2));
    e.undo();
    assert_eq!(*e.doc(), before);
}
