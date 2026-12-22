//! Times on 10,000 paragraphs with the real shaper. Run with
//! `cargo test -p ed-editor speed -- --ignored --nocapture`.

use std::time::{Duration, Instant};

use ed_model::doc::Pos;
use ed_model::history::Document;
use ed_text::TextShaper;

use super::*;

const PARAGRAPHS: usize = 10_000;

fn long_document() -> Doc {
    let mut doc = ed_docx::blank();
    for i in 0..PARAGRAPHS {
        let text = format!(
            "Paragraph {i} with some words in it, long enough to need a second line \
             on the page, and नेपाली अक्षरहरू पनि छन् so that both scripts are shaped."
        );
        let p = Paragraph::new(&text, Default::default());
        doc.append(Container::Body, ed_model::doc::Block::Paragraph(p))
            .unwrap();
    }
    doc
}

fn report(name: &str, mut times: Vec<Duration>) {
    times.sort();
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    eprintln!(
        "{name}: best {:.2} ms, median {:.2} ms, worst {:.2} ms",
        ms(times[0]),
        ms(times[times.len() / 2]),
        ms(times[times.len() - 1])
    );
}

fn timed(n: usize, mut f: impl FnMut(usize)) -> Vec<Duration> {
    (0..n)
        .map(|i| {
            let t = Instant::now();
            f(i);
            t.elapsed()
        })
        .collect()
}

#[test]
#[ignore = "takes a while; for measuring"]
fn speed_on_ten_thousand_paragraphs() {
    let doc = long_document();
    let t = Instant::now();
    let mut e = DocEditor::new(TextShaper::bundled().unwrap(), doc);
    e.set_viewport(900.0);
    e.display_list();
    eprintln!("open: {:?}", t.elapsed());
    let middle = e.doc().body()[PARAGRAPHS / 2];
    e.select_range(Pos::new(middle, 10), Pos::new(middle, 10));
    e.display_list();
    let frame = |e: &mut DocEditor<TextShaper>| {
        e.display_list();
        e.page_info();
        e.char_state();
        e.para_state();
    };
    report(
        "typing",
        timed(100, |_| {
            e.type_text("a");
            frame(&mut e);
        }),
    );
    report(
        "enter",
        timed(20, |_| {
            e.newline();
            frame(&mut e);
        }),
    );
    let t = Instant::now();
    e.set_find("shaped", FindOptions::default());
    eprintln!("find: {:?}, {:?}", t.elapsed(), e.find_state());
    report(
        "find next",
        timed(50, |_| {
            e.find_next(true);
            e.find_state();
            frame(&mut e);
        }),
    );
    report(
        "typing while finding",
        timed(50, |_| {
            e.type_text("a");
            e.find_state();
            frame(&mut e);
        }),
    );
    let t = Instant::now();
    e.replace_all("formed");
    eprintln!("replace all: {:?}", t.elapsed());
    let t = Instant::now();
    e.undo();
    eprintln!("undo: {:?}", t.elapsed());
    e.set_find("", FindOptions::default());
    report(
        "scrolling",
        timed(200, |_| {
            e.scroll_by(97.0);
            frame(&mut e);
        }),
    );
}

/// The long document with tracked changes and a footnote in every tenth
/// paragraph and a comment on every hundredth.
fn reviewed_document(notes: bool, tracked: bool) -> Doc {
    let mut doc = long_document();
    let blocks = doc.body().to_vec();
    let by = std::sync::Arc::new(ed_model::doc::Revision {
        author: "Asha".into(),
        date: Some("2026-12-22T10:00:00Z".into()),
        ..Default::default()
    });
    for (i, block) in blocks.into_iter().enumerate().skip(1) {
        let mut ops = Vec::new();
        if tracked && i % 10 == 3 {
            let at = Pos::new(block, 10);
            let text = ed_model::doc::RichText::plain("new words ", Default::default());
            ops.extend(
                doc.tracked_replace(at, Pos::new(block, 14), text, &by)
                    .unwrap(),
            );
        }
        for op in std::mem::take(&mut ops) {
            doc.apply(&op).unwrap();
        }
        if notes && i % 10 == 7 {
            let at = Pos::new(block, 9);
            let text = "A footnote with enough words in it to take two lines at the bottom \
                        of the page, as footnotes in long reports often do, and more than that.";
            let kind = ed_model::doc::NoteKind::Footnote;
            ops = doc.add_note(kind, at, text).unwrap().1;
        }
        if tracked && i % 100 == 9 {
            let (a, b) = (Pos::new(block, 0), Pos::new(block, 9));
            ops = doc.add_comment(a, b, Default::default(), "Why?").unwrap().1;
        }
        for op in ops {
            doc.apply(&op).unwrap();
        }
    }
    doc
}

/// What the app asks for after every change, as well as drawing.
fn app_frame(e: &mut DocEditor<TextShaper>) {
    e.display_list();
    e.page_info();
    e.char_state();
    e.para_state();
    e.word_count();
    e.page_here();
    e.table_state();
    e.has_comments();
    e.comment_cards();
    e.comment_here();
}

#[test]
#[ignore = "takes a while; for measuring"]
fn speed_with_notes_and_tracked_changes() {
    for (name, notes, tracked) in [
        ("plain", false, false),
        ("footnotes", true, false),
        ("tracked", false, true),
        ("both", true, true),
    ] {
        let t = Instant::now();
        let doc = reviewed_document(notes, tracked);
        eprintln!("-- {name} (made in {:?})", t.elapsed());
        let t = Instant::now();
        let mut e = DocEditor::new(TextShaper::bundled().unwrap(), doc);
        e.set_author("Bina");
        e.set_viewport(900.0);
        app_frame(&mut e);
        eprintln!("open: {:?}", t.elapsed());
        let middle = e.doc().body()[PARAGRAPHS / 2 + 5];
        e.select_range(Pos::new(middle, 20), Pos::new(middle, 20));
        app_frame(&mut e);
        report(
            "typing",
            timed(100, |_| {
                e.type_text("a");
                app_frame(&mut e);
            }),
        );
        e.set_tracking(true);
        report(
            "typing tracked",
            timed(100, |_| {
                e.type_text("a");
                app_frame(&mut e);
            }),
        );
        report(
            "enter",
            timed(20, |_| {
                e.newline();
                app_frame(&mut e);
            }),
        );
        e.set_tracking(false);
        report(
            "scrolling",
            timed(200, |_| {
                e.scroll_by(97.0);
                app_frame(&mut e);
            }),
        );
        if tracked {
            e.next_change(true);
            report(
                "accept a change",
                timed(40, |_| {
                    assert!(e.settle_here(true));
                    app_frame(&mut e);
                }),
            );
        }
    }
}

#[test]
#[ignore = "takes a while; for measuring"]
fn speed_in_a_large_table() {
    let mut e = DocEditor::new(TextShaper::bundled().unwrap(), ed_docx::blank());
    e.set_viewport(900.0);
    assert!(e.insert_table(2_000, 5));
    app_frame(&mut e);
    let table = e.doc().body().iter().find_map(|b| e.doc().table(*b));
    let cell = table.unwrap().rows[1_000].cells[2].blocks[0];
    e.select_range(Pos::new(cell, 0), Pos::new(cell, 0));
    app_frame(&mut e);
    report(
        "typing in a table of 2,000 rows",
        timed(50, |_| {
            e.type_text("a");
            app_frame(&mut e);
        }),
    );
    report(
        "scrolling in it",
        timed(100, |_| {
            e.scroll_by(97.0);
            app_frame(&mut e);
        }),
    );
}

/// Divides after every third letter.
fn threes(word: &str) -> Vec<usize> {
    let at = word.char_indices().map(|c| c.0).enumerate();
    at.filter(|(n, _)| *n > 0 && n % 3 == 0)
        .map(|c| c.1)
        .collect()
}

#[test]
#[ignore = "takes a while; for measuring"]
fn speed_with_columns_hyphens_and_line_numbers() {
    use ed_model::doc::{Align, Columns, Hyphenation, LineNumbers, LineRestart, ParaProp};
    let kinds = ["plain", "justified", "hyphens", "columns", "numbers", "all"];
    for kind in kinds {
        let on = |k: &str| kind == k || kind == "all";
        let mut doc = long_document();
        for (i, block) in doc.body().to_vec().into_iter().enumerate() {
            let mut props = Vec::new();
            if on("justified") {
                props.push(ParaProp::Align(Some(Align::Justify)));
            }
            if kind == "all" && i % 10 == 0 {
                props.push(ParaProp::KeepNext(Some(true)));
            }
            doc.apply(&DocOp::FormatParagraph { block, props }).unwrap();
        }
        let mut e = DocEditor::new(TextShaper::bundled().unwrap(), doc);
        e.set_divider(std::sync::Arc::new(threes));
        if on("hyphens") {
            e.set_hyphenation(Hyphenation {
                auto: true,
                ..Hyphenation::default()
            });
        }
        if on("columns") {
            e.set_columns(SetupScope::WholeDocument, Columns::equal(2, 720));
        }
        if on("numbers") {
            let numbers = LineNumbers {
                every: 1,
                restart: LineRestart::Never,
                ..LineNumbers::default()
            };
            e.set_line_numbers(SetupScope::WholeDocument, Some(numbers));
        }
        let t = Instant::now();
        e.set_viewport(900.0);
        e.display_list();
        eprintln!("== {kind}: first page {:?}", t.elapsed());
        let frame = |e: &mut DocEditor<TextShaper>| {
            e.display_list();
            e.page_info();
        };
        let middle = e.doc().body()[PARAGRAPHS / 2];
        let t = Instant::now();
        e.select_range(Pos::new(middle, 10), Pos::new(middle, 10));
        frame(&mut e);
        eprintln!("to the middle {:?}", t.elapsed());
        report(
            "typing",
            timed(100, |_| {
                e.type_text("a");
                frame(&mut e);
            }),
        );
        report(
            "enter",
            timed(20, |_| {
                e.newline();
                frame(&mut e);
            }),
        );
        report(
            "scrolling",
            timed(200, |_| {
                e.scroll_by(97.0);
                frame(&mut e);
            }),
        );
        let t = Instant::now();
        e.lay_out_all();
        eprintln!("everything laid out {:?}", t.elapsed());
        report(
            "typing after that",
            timed(50, |_| {
                e.type_text("a");
                frame(&mut e);
            }),
        );
    }
}
