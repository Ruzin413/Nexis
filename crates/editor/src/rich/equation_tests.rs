use std::sync::OnceLock;

use ed_model::doc::{Block, CharFormat, Container, Doc, Inline, Paragraph, Pos, RichText};
use ed_model::history::Document;
use ed_render::{Item, Point};
use ed_text::{Catalogue, FakeShaper, FontStore, Shaper, TextShaper};

use super::math::{from_linear, read, to_linear};
use super::{DocEditor, Motion, PageView};

fn doc(texts: &[&str]) -> Doc {
    let mut doc = Doc::new();
    for text in texts {
        let text = RichText::plain(text, CharFormat::default());
        let p = Paragraph {
            text,
            ..Paragraph::default()
        };
        doc.append(Container::Body, Block::Paragraph(p)).unwrap();
    }
    let first = doc.body()[0];
    doc.apply(&ed_model::doc_ops::DocOp::DeleteBlocks { first, count: 1 })
        .unwrap();
    doc
}

fn editor(texts: &[&str]) -> DocEditor<FakeShaper> {
    DocEditor::new(FakeShaper, doc(texts))
}

/// With Cambria Math, where Windows is.
fn with_fonts(doc: Doc) -> Option<DocEditor<TextShaper>> {
    static INSTALLED: OnceLock<Catalogue> = OnceLock::new();
    let folder = || Catalogue::scan(&["C:/Windows/Fonts".into()], &Catalogue::default());
    let fonts = FontStore::bundled().unwrap();
    fonts.set_installed(INSTALLED.get_or_init(folder).clone());
    if fonts.match_font("Cambria Math").substituted {
        return None;
    }
    let mut e = DocEditor::new(TextShaper::new(fonts), doc);
    e.set_viewport(900.0);
    Some(e)
}

fn at<S: Shaper>(e: &mut DocEditor<S>, paragraph: usize, offset: usize) {
    let p = Pos::new(e.doc().body()[paragraph], offset);
    e.select_range(p, p);
}

/// The equations of a document in the linear form, with `=` before those on
/// a line of their own.
fn equations<S: Shaper>(e: &DocEditor<S>) -> Vec<String> {
    let doc = e.doc();
    let paras = doc.body().iter().filter_map(|b| doc.paragraph(*b));
    let all = paras.flat_map(|p| &p.text.objects);
    all.filter_map(Inline::equation)
        .map(|o| match read(&o.raw) {
            Ok(row) => to_linear(&row),
            Err(_) => {
                let d = super::math::read_display(&o.raw).unwrap();
                format!("={}", to_linear(&d.equations[0]))
            }
        })
        .collect()
}

fn text<S: Shaper>(e: &DocEditor<S>) -> Vec<String> {
    let doc = e.doc();
    let paras = doc.body().iter().filter_map(|b| doc.paragraph(*b));
    paras.map(|p| p.text.text.clone()).collect()
}

#[test]
fn typing_builds_and_each_build_is_a_step_of_undo() {
    let mut e = editor(&["The area is ."]);
    at(&mut e, 0, 12);
    assert!(e.insert_equation(None));
    assert!(e.in_equation());
    for c in "a/b".chars() {
        e.type_text(&c.to_string());
    }
    // Not a fraction yet: `\/` is a stroke as a letter in the linear form.
    assert_eq!(equations(&e), ["a\\/b"]);
    e.type_text(" ");
    let built = read(&raw(&e)).unwrap();
    assert!(matches!(built[0].kind, super::math::Kind::Fraction { .. }));
    e.undo();
    assert!(e.in_equation());
    let typed = read(&raw(&e)).unwrap();
    assert_eq!(typed[0].as_text().unwrap().text, "a/b");
    e.type_text("c");
    assert_eq!(equations(&e), ["a\\/bc"]);
    e.undo();
    e.undo();
    assert_eq!(equations(&e), [""]);
    e.undo();
    assert_eq!(equations(&e), Vec::<String>::new());
    assert_eq!(text(&e), ["The area is ."]);
    e.redo();
    e.redo();
    e.redo();
    assert!(matches!(
        read(&raw(&e)).unwrap()[0].kind,
        super::math::Kind::Text(_)
    ));
}

fn raw<S: Shaper>(e: &DocEditor<S>) -> String {
    let doc = e.doc();
    let mut paras = doc.body().iter().filter_map(|b| doc.paragraph(*b));
    let found = paras.find_map(|p| p.text.objects.iter().find_map(Inline::equation));
    found.unwrap().raw.to_string()
}

#[test]
fn alone_in_a_paragraph_it_gets_a_line_of_its_own() {
    let mut e = editor(&["", "so"]);
    at(&mut e, 0, 0);
    e.insert_equation(Some(from_linear("a^2+b^2=c^2")));
    assert_eq!(equations(&e), ["=a^2+b^2=c^2"]);
    assert!(e.equation_state().unwrap().display);
    assert!(e.set_equation_display(false));
    assert_eq!(equations(&e), ["a^2+b^2=c^2"]);
    assert!(e.set_equation_display(true));
    // Beside words it stands in the line.
    at(&mut e, 1, 2);
    e.insert_equation(Some(from_linear("x")));
    assert_eq!(equations(&e)[1], "x");
    assert!(!e.set_equation_display(true));
}

#[test]
fn selected_text_becomes_an_equation() {
    let mut e = editor(&["If √(x^2+1) is"]);
    let block = e.doc().body()[0];
    e.select_range(Pos::new(block, 3), Pos::new(block, 13));
    e.insert_equation(None);
    assert_eq!(text(&e), ["If \u{FFFC} is"]);
    assert_eq!(equations(&e), ["√(x^2+1)"]);
    e.undo();
    assert_eq!(text(&e), ["If √(x^2+1) is"]);
}

#[test]
fn arrows_go_into_an_equation_through_it_and_out() {
    let mut e = editor(&["ab"]);
    at(&mut e, 0, 1);
    e.insert_equation(Some(from_linear("x/2")));
    at(&mut e, 0, 1);
    assert!(!e.in_equation());
    // Before the fraction, in x, behind x, in 2, behind 2, behind it, out.
    let mut inside = 0;
    e.move_cursor(Motion::Right, false);
    while e.in_equation() {
        inside += 1;
        assert!(inside < 20);
        e.move_cursor(Motion::Right, false);
    }
    assert_eq!(inside, 6);
    assert_eq!(e.selection().head.offset, 4);
    e.move_cursor(Motion::Left, false);
    assert!(e.in_equation());
    e.move_cursor(Motion::LineStart, false);
    e.move_cursor(Motion::Left, false);
    assert!(!e.in_equation());
    assert_eq!(e.selection().head.offset, 1);
    // What is typed there is text again.
    e.type_text("क");
    assert_eq!(text(&e), ["aक\u{FFFC}b"]);
}

#[test]
fn what_is_deleted_in_it_and_with_it() {
    let mut e = editor(&["ab"]);
    at(&mut e, 0, 1);
    e.insert_equation(Some(from_linear("xy")));
    e.backspace();
    assert_eq!(equations(&e), ["x"]);
    e.backspace();
    assert_eq!(equations(&e), [""]);
    e.backspace();
    assert_eq!(text(&e), ["ab"]);
    e.undo();
    assert_eq!(text(&e), ["a\u{FFFC}b"]);
}

#[test]
fn enter_goes_on_with_the_text() {
    let mut e = editor(&["a"]);
    at(&mut e, 0, 1);
    e.insert_equation(None);
    e.type_text("x^2");
    e.newline();
    e.type_text("b");
    assert_eq!(text(&e), ["a\u{FFFC}", "b"]);
    let row = read(&raw(&e)).unwrap();
    assert!(matches!(row[0].kind, super::math::Kind::Script { .. }));
}

#[test]
fn size_is_of_the_whole_and_bold_of_letters() {
    let mut e = editor(&["a"]);
    at(&mut e, 0, 1);
    e.insert_equation(Some(from_linear("x+y")));
    e.set_size(20.0);
    assert!(e.in_equation());
    assert_eq!(e.char_state().size, Some(20.0));
    let p = e.doc().paragraph(e.doc().body()[0]).unwrap();
    assert_eq!(p.text.format_at(1).unwrap().size, Some(40));
    assert_eq!(p.text.format_at(0).unwrap().size, None);
    e.toggle_bold();
    assert!(e.char_state().bold);
    assert!(raw(&e).contains(r#"<m:sty m:val="bi"/>"#));
    e.toggle_bold();
    assert!(!raw(&e).contains(r#"<m:sty m:val="bi"/>"#));
    // Selected letters get their colour in the markup.
    e.move_cursor(Motion::Left, true);
    e.set_color(Some(0xFF0000));
    assert_eq!(raw(&e).matches("FF0000").count(), 1);
    e.undo();
    assert!(!raw(&e).contains("FF0000"));
}

#[test]
fn it_is_drawn_and_answers_the_mouse() {
    let Some(mut e) = with_fonts(doc(&["Then ", "next"])) else {
        return;
    };
    at(&mut e, 0, 5);
    e.insert_equation(Some(from_linear("a/b")));
    let list = e.display_list();
    let bar = list.items.iter().find_map(|i| match i {
        Item::Rect { rect, color } if rect.h < 2.0 && rect.w > 3.0 && color.0 == 0xFF => {
            Some(*rect)
        }
        _ => None,
    });
    let bar = bar.expect("the line of the fraction");
    // Above the line is a, below it b.
    let x = bar.x + bar.w - 0.5;
    e.click(Point::new(x, bar.y - 5.0), false);
    assert!(e.in_equation());
    e.type_text("1");
    // The line is longer now, and b in the middle below it.
    let list = e.display_list();
    let below = list.items.iter().find_map(|i| match i {
        Item::Rect { rect, color } if rect.h < 2.0 && rect.w > 3.0 && color.0 == 0xFF => {
            Some(*rect)
        }
        _ => None,
    });
    let below = below.expect("the longer line");
    assert!(below.w > bar.w);
    // On the right half of b.
    let far = below.x + below.w / 2.0 + bar.w * 0.3;
    e.click(Point::new(far, below.y + 6.0), false);
    e.type_text("2");
    assert_eq!(equations(&e), ["(a1)/(b2)"]);
    // Up and down go between them, and then out.
    e.move_cursor(Motion::Up, false);
    e.type_text("3");
    assert_eq!(equations(&e), ["(a13)/(b2)"]);
    e.click(Point::new(bar.x - 60.0, bar.y), false);
    assert!(!e.in_equation());
    // On paper no box and no caret is drawn, on the page they are.
    e.click(Point::new(x, bar.y - 5.0), false);
    let page = e.page_list()[0];
    let paths = |items: &[Item]| {
        let path = |i: &&Item| matches!(i, Item::Path { .. });
        items.iter().filter(path).count()
    };
    assert_eq!(paths(&e.display_list().items), 1);
    assert_eq!(paths(&e.print_page(&page).items), 0);
}

#[test]
fn a_drag_out_of_it_takes_all_of_it() {
    let Some(mut e) = with_fonts(doc(&["Then ", "next"])) else {
        return;
    };
    at(&mut e, 0, 5);
    e.insert_equation(Some(from_linear("x+y+z")));
    let caret = e.caret_box();
    let y = caret.y + caret.h / 2.0;
    e.click(Point::new(caret.x - 4.0, y), false);
    assert!(e.in_equation());
    e.click(Point::new(caret.x - 14.0, y), true);
    assert!(e.in_equation() && e.has_selection());
    let part = e.selected_text();
    assert!("x+y+z".contains(&part) && !part.is_empty(), "{part:?}");
    e.click(Point::new(caret.x - 90.0, y), true);
    assert!(!e.in_equation() && e.has_selection());
    assert_eq!(e.selection_range().1.offset, 8);
}

#[test]
fn undo_from_the_text_goes_back_into_the_equation() {
    let mut e = editor(&["a"]);
    at(&mut e, 0, 1);
    e.insert_equation(Some(from_linear("x/2")));
    // From behind the fraction to the end of what is below its line.
    e.move_cursor(Motion::Left, false);
    e.type_text("y");
    assert_eq!(equations(&e), ["x/(2y)"]);
    e.newline();
    e.type_text("b");
    e.undo();
    e.undo();
    // Only the text was changed until here.
    assert!(!e.in_equation());
    e.undo();
    assert!(e.in_equation());
    assert_eq!(equations(&e), ["x/2"]);
    e.redo();
    e.type_text("z");
    assert_eq!(equations(&e), ["x/(2yz)"]);
}

/// As when one writes नेपाली with an input method: every key gives the word so
/// far, and the last one the word.
#[test]
fn an_input_method_writes_in_it_as_one_step_of_undo() {
    let mut e = editor(&["a"]);
    at(&mut e, 0, 1);
    e.insert_equation(None);
    e.type_text("x=");
    for word in ["न", "ने", "नेपा", "नेपाली"] {
        e.compose_utf16(None, word, None);
        assert_eq!(equations(&e), [format!("x={word}")]);
    }
    e.replace_utf16(None, "नेपाली");
    e.end_composition();
    assert_eq!(equations(&e), ["x=नेपाली"]);
    e.compose_utf16(None, "क", None);
    // Given up.
    e.compose_utf16(None, "", None);
    assert_eq!(equations(&e), ["x=नेपाली"]);
    assert_eq!(text(&e), ["a\u{FFFC}"]);
    e.undo();
    assert!(!equations(&e)[0].contains('क'));
}

#[test]
fn other_programs_get_what_a_copied_equation_says() {
    let mut e = editor(&["If  is"]);
    at(&mut e, 0, 3);
    e.insert_equation(Some(from_linear("x/2")));
    let block = e.doc().body()[0];
    let end = e.doc().paragraph(block).unwrap().text.text.len();
    e.select_range(Pos::new(block, 0), Pos::new(block, end));
    let clip = e.copy().unwrap();
    assert_eq!(clip.text, "If x/2 is");
    e.select_range(Pos::new(block, end), Pos::new(block, end));
    e.paste_clip(&clip);
    assert_eq!(equations(&e), ["x/2", "x/2"]);
}

#[test]
fn reading_changes_nothing() {
    let mut e = editor(&["a"]);
    at(&mut e, 0, 1);
    e.insert_equation(Some(from_linear("x")));
    let was = raw(&e);
    e.set_page_view(PageView::Read);
    e.move_cursor(Motion::Left, false);
    e.type_text("y");
    assert_eq!(raw(&e), was);
}

/// On a PC without any font: no grey box, but letters of the font that comes
/// with the program, a root as high as what is in it, and the line below.
#[test]
fn without_cambria_math_it_is_drawn_with_the_own_font() {
    let store = std::sync::Arc::new(FontStore::bundled().unwrap());
    store.set_installed(Catalogue::default());
    let shaper = TextShaper::with(store.clone());
    let mut e = DocEditor::new(shaper, doc(&["Then "]));
    e.set_viewport(900.0);
    at(&mut e, 0, 5);
    e.insert_equation(Some(from_linear("x=(-b±√(b^2-4ac))/2a")));
    let list = e.display_list();
    let mut signs = 0;
    for item in &list.items {
        if let Item::Glyphs { glyphs, .. } = item {
            let math =
                |g: &&ed_render::Glyph| store.origin(g.font).unwrap().family == "STIX Two Math";
            signs += glyphs.iter().filter(math).count();
            assert!(glyphs.iter().all(|g| g.id != 0));
        }
    }
    // x = - b ± √ b 2 - 4 a c 2 a
    assert_eq!(signs, 14);
    let bars = list.items.iter().filter(|i| {
        matches!(i, Item::Rect { rect, color } if rect.h < 2.0 && rect.w > 3.0 && color.0 == 0xFF)
    });
    // That of the fraction and that of the root.
    assert_eq!(bars.count(), 2);
}

/// `python tools/check.py test ed-editor -- equation_tests::two_hundred --include-ignored --nocapture`
#[test]
#[ignore = "measures"]
fn two_hundred_on_a_page() {
    use std::time::Instant;
    let row = from_linear("x=(-b±√(b^2-4ac))/2a");
    for with in [false, true] {
        let line = "Some words of a line of text ".repeat(3);
        let Some(mut e) = with_fonts(doc(&vec![line.as_str(); 200])) else {
            return;
        };
        for p in 0..200 {
            at(&mut e, p, 10);
            match with {
                true => assert!(e.insert_equation(Some(row.clone()))),
                false => e.insert_text("x = b/2a", "Text"),
            }
        }
        e.lay_out_all();
        at(&mut e, 0, 10);
        if with {
            e.move_cursor(Motion::Right, false);
        }
        e.display_list();
        let start = Instant::now();
        for _ in 0..200 {
            e.type_text("y");
            e.display_list();
        }
        let key = start.elapsed().as_secs_f64() * 1e3 / 200.0;
        let start = Instant::now();
        for _ in 0..200 {
            e.scroll_by(40.0);
            e.display_list();
        }
        let scroll = start.elapsed().as_secs_f64() * 1e3 / 200.0;
        println!("equations {with}: key {key:.3} ms, scroll {scroll:.3} ms");
    }
}
