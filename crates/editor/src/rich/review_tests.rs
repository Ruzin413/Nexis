//! Tracked changes, comments and notes as the editor makes them.

use ed_model::doc::{Block, Container, Doc, OBJECT, ParaFormat, Paragraph, Pos};
use ed_model::history::Document;
use ed_render::{Color, Item};
use ed_text::FakeShaper;
use proptest::prelude::*;

use super::header_tests::editor;
use super::*;

type Ed = DocEditor<FakeShaper>;

fn with(texts: &[&str]) -> Ed {
    let mut doc = Doc::new();
    let blank = doc.body()[0];
    for t in texts {
        let p = Paragraph::new(t, ParaFormat::default());
        doc.append(Container::Body, Block::Paragraph(p)).unwrap();
    }
    let gone = DocOp::DeleteBlocks {
        first: blank,
        count: 1,
    };
    doc.apply(&gone).unwrap();
    let mut e = editor(doc);
    e.set_author("Asha");
    e
}

fn at(e: &Ed, para: usize, offset: usize) -> Pos {
    Pos::new(e.doc().body()[para], offset)
}

fn whole(e: &Ed) {
    for b in e.doc().body() {
        let p = e.doc().paragraph(*b).unwrap();
        assert_eq!(p.text.check(), Ok(()));
    }
}

fn choose(e: &mut Ed, a: (usize, usize), b: (usize, usize)) {
    let (a, b) = (at(e, a.0, a.1), at(e, b.0, b.1));
    e.select_range(a, b);
}

/// Every paragraph, with `[+..]` around inserted text, `[-..]` around
/// deleted, and `+` or `-` at the end of one whose mark is.
fn show(e: &Ed) -> Vec<String> {
    let sign = |f: &CharFormat| match (&f.inserted, &f.deleted) {
        (_, Some(_)) => "-",
        (Some(_), _) => "+",
        _ => "",
    };
    let para = |b: &ed_model::doc::BlockId| {
        let p = e.doc().paragraph(*b).unwrap();
        let mut out = String::new();
        let mut at = 0;
        for s in &p.text.spans {
            let text = &p.text.text[at..at + s.len];
            at += s.len;
            match sign(&s.format) {
                "" => out.push_str(text),
                sign => out.push_str(&format!("[{sign}{text}]")),
            }
        }
        out + p.format.mark.as_deref().map_or("", sign)
    };
    e.doc().body().iter().map(para).collect()
}

#[test]
fn typing_and_deleting_are_tracked_and_undone() {
    let mut e = with(&["one two three"]);
    e.set_tracking(true);
    choose(&mut e, (0, 4), (0, 7));
    e.type_text("2");
    e.type_text("!");
    assert_eq!(show(&e), ["one [-two][+2!] three"]);
    assert_eq!(e.selection().head, at(&e, 0, 9));
    // What was just inserted goes away for good, the rest gets a mark.
    e.backspace();
    e.backspace();
    assert_eq!(show(&e), ["one [-two] three"]);
    e.delete_forward();
    e.delete_forward();
    assert_eq!(show(&e), ["one [-two t]hree"]);
    assert_eq!(e.selection().head, at(&e, 0, 9));
    e.type_text("T");
    assert_eq!(show(&e), ["one [-two t][+T]hree"]);
    while e.undo() {}
    assert_eq!(show(&e), ["one two three"]);
}

#[test]
fn paragraphs_split_and_joined_are_tracked() {
    let mut e = with(&["one two", "three"]);
    e.set_tracking(true);
    choose(&mut e, (0, 3), (0, 3));
    e.newline();
    e.type_text("x");
    assert_eq!(show(&e), ["one+", "[+x] two", "three"]);
    choose(&mut e, (2, 0), (2, 0));
    e.backspace();
    assert_eq!(show(&e), ["one+", "[+x] two-", "three"]);
    assert_eq!(e.selection().head, at(&e, 1, 5));
    e.settle_all(true);
    assert_eq!(show(&e), ["one", "x twothree"]);
    e.undo();
    e.settle_all(false);
    assert_eq!(show(&e), ["one two", "three"]);
}

#[test]
fn changes_are_visited_and_settled_one_by_one() {
    let mut e = with(&["one two three", "four five"]);
    e.set_tracking(true);
    choose(&mut e, (0, 0), (0, 3));
    e.type_text("1");
    choose(&mut e, (1, 0), (1, 4));
    e.backspace();
    choose(&mut e, (1, 5), (1, 9));
    e.toggle_bold();
    assert_eq!(show(&e), ["[-one][+1] two three", "[-four] five"]);
    e.move_cursor(Motion::DocStart, false);
    assert!(e.next_change(true));
    assert_eq!(e.selected_text(), "one");
    assert!(e.next_change(true));
    assert_eq!(e.selected_text(), "1");
    assert!(e.next_change(false));
    assert_eq!(e.selected_text(), "one");
    // Accepting goes on to the next one.
    assert!(e.settle_here(true));
    assert_eq!(e.selected_text(), "1");
    assert!(e.settle_here(true));
    assert_eq!(e.selected_text(), "four");
    assert!(e.settle_here(false));
    assert_eq!(show(&e), ["1 two three", "four five"]);
    assert_eq!(e.selected_text(), "five");
    assert!(e.settle_here(false) && !e.next_change(true) && !e.change_here());
    assert_eq!(e.doc().changes().len(), 0);
}

#[test]
fn replacing_all_is_tracked_as_one_step() {
    let mut e = with(&["cat and cat", "a cat"]);
    e.set_tracking(true);
    e.set_find("cat", FindOptions::default());
    assert_eq!(e.replace_all("dog"), 3);
    assert_eq!(
        show(&e),
        ["[-cat][+dog] and [-cat][+dog]", "a [-cat][+dog]"]
    );
    e.undo();
    assert_eq!(show(&e), ["cat and cat", "a cat"]);
}

#[test]
fn changes_have_the_colour_of_their_author() {
    let mut e = with(&["one two"]);
    e.set_tracking(true);
    choose(&mut e, (0, 0), (0, 3));
    e.type_text("1");
    let color = Color(author_color("Asha") << 8 | 0xFF);
    let list = e.display_list();
    let lines = |c: Color| {
        let of = |i: &&Item| matches!(i, Item::Line { color, .. } if *color == c);
        list.items.iter().filter(of).count()
    };
    // Struck out, underlined, and the bar beside the line.
    assert_eq!((lines(color), lines(Color(0x8A8A8AFF))), (2, 1));
    let colored = |i: &&Item| matches!(i, Item::Glyphs { color: c, .. } if *c == color);
    assert_eq!(list.items.iter().filter(colored).count(), 2);
}

#[test]
fn comments_take_no_room_and_follow_the_text() {
    let mut e = with(&["one two three", "four"]);
    let plain = e.display_list().items.len();
    choose(&mut e, (0, 4), (0, 7));
    let id = e.add_comment("Why two?").unwrap();
    let text = e
        .doc()
        .paragraph(e.doc().body()[0])
        .unwrap()
        .text
        .text
        .clone();
    assert_eq!(text, format!("one {OBJECT}two{OBJECT}{OBJECT} three"));
    // An answer is anchored at the same words, with places of its own.
    assert!(e.reply_to_comment(id, "Because."));
    let cards = e.comment_cards();
    assert_eq!(cards.len(), 1);
    let said: Vec<&str> = cards[0].notes.iter().map(|n| n.text.as_str()).collect();
    assert_eq!(said, ["Why two?", "Because."]);
    assert_eq!(cards[0].notes[0].author, "Asha");
    // One mark behind the text; the words are where they were.
    assert_eq!(e.display_list().items.len(), plain + 1 + 2);
    // Right from the start stops once per letter, not at the markers.
    e.move_cursor(Motion::DocStart, false);
    for _ in 0..13 {
        e.move_cursor(Motion::Right, false);
    }
    let len = |e: &Ed| e.doc().paragraph(e.doc().body()[0]).unwrap().text.len();
    assert_eq!(e.selection().head, at(&e, 0, len(&e)));
    // Found although there is a marker in the words.
    e.set_find("two three", FindOptions::default());
    assert_eq!(e.find_state().count, 1);
    e.set_find("", FindOptions::default());
    assert_eq!(e.counts().words, 4);
    // Text typed before it moves the comment.
    e.move_cursor(Motion::DocStart, false);
    e.type_text("zero ");
    assert_eq!(e.next_comment(true), Some(id));
    assert_eq!(e.selected_text().replace(OBJECT, ""), "two");
    assert!(e.comment_cards()[0].active);
    assert!(e.resolve_comment(id, true) && e.comment_cards()[0].resolved);
    assert!(e.set_comment_text(id, "Why?"));
    assert_eq!(e.comment_cards()[0].notes[0].text, "Why?");
    // Deleting all of the text deletes the comment, undo brings it back.
    let end = len(&e);
    choose(&mut e, (0, 0), (0, end));
    e.backspace();
    assert!(e.comment_cards().is_empty() && e.doc().comments().next().is_none());
    e.undo();
    assert_eq!(e.comment_cards()[0].notes.len(), 2);
    assert!(e.delete_comment(id) && !e.has_comments());
    assert_eq!(show(&e)[0], "zero one two three");
}

#[test]
fn deleting_part_of_a_comment_keeps_the_rest() {
    let mut e = with(&["one two three"]);
    choose(&mut e, (0, 4), (0, 7));
    let id = e.add_comment("Why two?").unwrap();
    choose(&mut e, (0, 0), (0, 8));
    e.backspace();
    assert_eq!(e.comment_cards()[0].id, id);
    e.move_cursor(Motion::DocEnd, false);
    for _ in 0..8 {
        e.backspace();
    }
    assert_eq!(e.comment_cards()[0].id, id);
    whole(&e);
}

#[derive(Clone, Debug)]
enum Act {
    Select(usize, usize, usize, usize),
    Type(&'static str),
    Backspace,
    Delete,
    Enter,
    Bold,
    Bullets,
    Track(bool),
    Comment,
    Settle(bool),
    All(bool),
    Next(bool),
    CopyPaste,
    Undo,
    Redo,
}

fn act() -> impl Strategy<Value = Act> {
    let n = 0..40usize;
    prop_oneof![
        (0..6usize, n.clone(), 0..6usize, n).prop_map(|(a, b, c, d)| Act::Select(a, b, c, d)),
        prop::sample::select(vec!["a", "कि ", "x\ny\nz", " "]).prop_map(Act::Type),
        Just(Act::Backspace),
        Just(Act::Delete),
        Just(Act::Enter),
        Just(Act::Bold),
        Just(Act::Bullets),
        any::<bool>().prop_map(Act::Track),
        Just(Act::Comment),
        any::<bool>().prop_map(Act::Settle),
        any::<bool>().prop_map(Act::All),
        any::<bool>().prop_map(Act::Next),
        Just(Act::CopyPaste),
        Just(Act::Undo),
        Just(Act::Redo),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    /// Whatever is done, the document stays whole, is drawn the same as one
    /// opened afresh, and undoing everything gives the first one back.
    #[test]
    fn any_review_keeps_the_document_whole(acts in prop::collection::vec(act(), 1..40)) {
        let mut e = with(&["one two three", "चार पाँच", "", "six seven eight"]);
        let first = e.doc().clone();
        for a in acts {
            match a {
                Act::Select(a, i, b, j) => {
                    let place = |e: &Ed, p: usize, i: usize| {
                        let id = e.doc().body()[p % e.doc().body().len()];
                        let text = &e.doc().paragraph(id).unwrap().text.text;
                        let mut i = i.min(text.len());
                        while !text.is_char_boundary(i) {
                            i -= 1;
                        }
                        Pos::new(id, i)
                    };
                    let (a, b) = (place(&e, a, i), place(&e, b, j));
                    e.select_range(a, b);
                }
                Act::Type(t) => e.insert_text(t, "Type"),
                Act::Backspace => e.backspace(),
                Act::Delete => e.delete_forward(),
                Act::Enter => e.newline(),
                Act::Bold => e.toggle_bold(),
                Act::Bullets => e.toggle_bullets(),
                Act::Track(on) => e.set_tracking(on),
                Act::Comment => drop(e.add_comment("Said")),
                Act::Settle(yes) => drop(e.settle_here(yes)),
                Act::All(yes) => e.settle_all(yes),
                Act::Next(on) => drop(e.next_change(on)),
                Act::CopyPaste => {
                    if let Some(c) = e.copy() {
                        e.paste_clip(&c);
                    }
                }
                Act::Undo => drop(e.undo()),
                Act::Redo => drop(e.redo()),
            }
            whole(&e);
            e.comment_cards();
        }
        let anchors = e.doc().comment_ranges().len();
        prop_assert_eq!(anchors, e.doc().comments().count());
        let mut fresh = editor(e.doc().clone());
        e.set_find("", FindOptions::default());
        e.lay_out_all();
        let pages = |e: &mut Ed| {
            let list = e.page_list();
            list.iter().map(|p| e.print_page(p).items).collect::<Vec<_>>()
        };
        prop_assert_eq!(pages(&mut e), pages(&mut fresh));
        while e.undo() {}
        // Whether changes are tracked is a setting, which undo leaves alone.
        let mut last = e.doc().clone();
        last.tracking = first.tracking;
        prop_assert_eq!(&last, &first);
    }
}

#[test]
fn what_is_left_of_a_document_that_shrank_is_drawn() {
    let mut e = with(&["", "one two three", "four", "", "six seven"]);
    choose(&mut e, (3, 0), (0, 0));
    e.backspace();
    e.delete_forward();
    e.lay_out_all();
    e.delete_forward();
    assert_eq!(show(&e), ["ix seven"]);
    let list = e.display_list();
    let text = |i: &&Item| matches!(i, Item::Glyphs { .. });
    assert_eq!(list.items.iter().filter(text).count(), 1);
}

#[test]
fn the_list_has_every_change_and_comment_in_reading_order() {
    let mut e = with(&["one two three", "चार पाँच छ", "last"]);
    e.set_tracking(true);
    choose(&mut e, (0, 4), (0, 7));
    e.type_text("2");
    choose(&mut e, (1, 0), (1, "चार".len()));
    let id = e.add_comment("किन?").unwrap();
    assert!(e.reply_to_comment(id, "Because."));
    choose(&mut e, (2, 0), (2, 4));
    e.toggle_bold();
    e.set_author("Ravi");
    choose(&mut e, (2, 4), (2, 4));
    e.type_text(" word");
    let list = |e: &Ed| -> Vec<(String, String, String)> {
        let one = |r: ReviewEntry| (r.label().to_string(), r.author, r.text);
        e.review_entries().into_iter().map(one).collect()
    };
    let row = |a: &str, b: &str, c: &str| (a.to_string(), b.to_string(), c.to_string());
    let all = [
        row("Deleted", "Asha", "two"),
        row("Inserted", "Asha", "2"),
        row("Comment", "Asha", "किन?"),
        row("Formatted", "Asha", "last"),
        row("Inserted", "Ravi", "word"),
    ];
    assert_eq!(list(&e), all);
    assert_eq!(e.reviewers(), ["Asha", "Ravi"]);
    let entries = e.review_entries();
    assert!(matches!(
        entries[2].what,
        ReviewWhat::Comment { replies: 1, .. }
    ));
    assert!(e.go_to_entry(&entries[1]));
    assert_eq!(e.selected_text(), "2");
    // Without one person, only the others' can be settled at once.
    e.set_markup(Markup {
        without: ["Asha".to_string()].into(),
        ..Markup::default()
    });
    assert_eq!(list(&e), all[4..]);
    assert!(e.settle_shown(false));
    e.set_markup(Markup::default());
    assert_eq!(list(&e), all[..4]);
    let entries = e.review_entries();
    assert!(e.settle_entry(&entries[0], false));
    assert!(e.settle_entry(&entries[1], true));
    assert!(show(&e)[0] == "one two2 three", "{:?}", show(&e));
    assert_eq!(list(&e), all[2..4]);
}

#[test]
fn dates_are_in_local_time() {
    let mut e = with(&["one"]);
    e.set_local_offset(0);
    e.add_comment("a").unwrap();
    e.set_local_offset(3 * 86_400);
    let id = e.add_comment("b").unwrap();
    let dates: Vec<String> = e
        .review_entries()
        .into_iter()
        .filter_map(|r| r.date)
        .collect();
    let later = e.doc().comment(id).unwrap().date.unwrap();
    let other = dates.iter().find(|d| **d != later).unwrap();
    assert!(*other < later && later.ends_with('Z') && later.len() == 20);
}

#[test]
fn a_protected_document_allows_what_it_says() {
    use ed_model::doc::Allowed;
    let mut e = with(&["one two"]);
    e.type_text("x");
    let before = show(&e);
    e.protect(Allowed::Nothing, "गोप्य");
    assert!(e.is_modified() && !e.can_undo() && !e.can_edit());
    choose(&mut e, (0, 0), (0, 2));
    e.type_text("y");
    assert!(e.take_refused() && !e.take_refused());
    e.toggle_bold();
    e.newline();
    e.delete_selection("Cut");
    assert!(!e.undo() && e.add_comment("no").is_none());
    assert_eq!(show(&e), before);
    // A wrong password changes nothing.
    assert!(!e.unprotect("other") && !e.can_edit());
    assert!(e.unprotect("गोप्य") && e.can_edit());
    assert!(e.undo());
    assert_eq!(show(&e), ["one two"]);

    e.protect(Allowed::Comments, "");
    choose(&mut e, (0, 0), (0, 3));
    let id = e.add_comment("yes").unwrap();
    assert!(e.reply_to_comment(id, "and") && e.resolve_comment(id, true));
    e.type_text("y");
    assert!(e.take_refused());
    assert!(e.doc().body().len() == 1 && e.text().contains("one"));
    assert!(e.unprotect(""));

    let mut e = with(&["one two"]);
    e.protect(Allowed::Tracked, "");
    choose(&mut e, (0, 0), (0, 3));
    e.type_text("1");
    e.set_tracking(false);
    e.settle_all(true);
    assert!(e.take_refused() && e.is_tracking());
    assert_eq!(show(&e), ["[-one][+1] two"]);
    assert!(e.unprotect(""));
    e.settle_all(true);
    assert_eq!(show(&e), ["1 two"]);
}

#[test]
fn a_file_with_tracking_on_goes_on_tracking() {
    let mut e = with(&["one"]);
    let mut doc = e.doc().clone();
    doc.tracking = true;
    e.set_document(doc);
    assert!(e.is_tracking());
    e.type_text("a");
    assert_eq!(show(&e), ["[+a]one"]);
    e.set_document(with(&["one"]).doc().clone());
    assert!(!e.is_tracking());
}
