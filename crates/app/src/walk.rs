//! Presses every button of the ribbon, in the real window but unseen, with a
//! document of each kind and each thing in it selected. Whatever a button
//! does must be one undo step or none, come back the same with undo and
//! redo, and be the same in the file.
//!
//! What every button did is written to `nexis-walk-word.txt` and so on in the
//! folder for temporary files. To look at one, set
//! `NEXIS_WALK=Insert`: only steps with that in their names are done.

use std::collections::{BTreeMap, HashMap};
use std::fmt::{Debug, Write};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ed_model::doc::Doc as WordDoc;
use ed_model::sheet::{CellRef, Workbook};
use ed_model::slides::Presentation;
use ed_ui::actions::SlideViewCommand;
use ed_ui::shell::ribbon::Step;
use ed_ui::{ShellEvent, SlideCommand};
use gpui::{AnyWindowHandle, AsyncApp, Keystroke, Window};

use super::*;
use crate::files::sheet_file::{SheetFile, read_xlsx};
use crate::files::slides_file::{SlidesFile, blank as blank_slides, read_pptx};
use crate::files::word_file::{WordFile, read_docx};

const HINDI: &str = "नेपाली पाठ क्षेत्र र स्त्री";

/// Buttons that ask Windows for a file.
const ASK_FOR_FILES: [&str; 4] = [
    "pictures",
    "picture-file",
    "picture-replace",
    "sheet-background",
];

/// Pressed only with `NEXIS_WALK_CLIPBOARD=1` set.
const CLIPBOARD: [&str; 3] = ["paste", "cut", "copy"];

/// No step takes longer, so a window of the system must have opened.
const STUCK: Duration = Duration::from_secs(20);

#[derive(Clone)]
enum Sample {
    Word(Box<WordDoc>),
    Sheet(Box<Workbook>),
    /// With the file it is from, which has the layouts it names.
    Slides(Box<Presentation>, Rc<SlidesFile>),
}

impl PartialEq for Sample {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Sample::Word(a), Sample::Word(b)) => a == b,
            (Sample::Sheet(a), Sample::Sheet(b)) => a == b,
            (Sample::Slides(a, _), Sample::Slides(b, _)) => a == b,
            _ => false,
        }
    }
}

impl Sample {
    fn kind(&self) -> Kind {
        match self {
            Sample::Word(_) => Kind::Word,
            Sample::Sheet(_) => Kind::Excel,
            Sample::Slides(..) => Kind::Presentation,
        }
    }

    /// As it is after it was written to a file and read again.
    fn through_a_file(&self) -> Result<Sample, String> {
        Ok(match self {
            Sample::Word(doc) => {
                let bytes = WordFile::new().snapshot(doc).encode()?;
                Sample::Word(Box::new(read_docx(&bytes)?.0))
            }
            Sample::Sheet(wb) => {
                let mut book = ed_grid::Book::from_workbook((**wb).clone());
                let bytes = SheetFile::new(&book).snapshot(&book)?.encode()?;
                book = read_xlsx(&bytes)?.0;
                Sample::Sheet(Box::new(book.workbook().clone()))
            }
            Sample::Slides(pres, file) => {
                let bytes = file.snapshot(pres).encode()?;
                let (pres, file) = read_pptx(&bytes)?;
                Sample::Slides(Box::new(pres), Rc::new(file))
            }
        })
    }

    /// The content in its order, without the numbers that are only names
    /// inside the app and are given anew when a file is read.
    fn told(&self) -> Vec<String> {
        let mut names = HashMap::new();
        let mut tell = |x: &dyn Debug| renumbered(&format!("{x:?}"), &mut names);
        match self {
            Sample::Word(doc) => doc
                .blocks_in_order()
                .into_iter()
                .map(|id| match doc.paragraph(id) {
                    Some(p) => without_markup(&tell(p)),
                    None => tell(&doc.block(id)),
                })
                .collect(),
            Sample::Sheet(wb) => wb.sheets.iter().map(|s| tell(s)).collect(),
            Sample::Slides(pres, _) => pres
                .slide_ids()
                .iter()
                .map(|id| tell(&pres.slide(*id)))
                .collect(),
        }
    }
}

/// `BlockId(17)` becomes `BlockId(#0)` for the first one met, and so on.
fn renumbered(text: &str, names: &mut HashMap<String, usize>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find("Id(") {
        let start = i + 3;
        let digits = rest[start..].bytes().take_while(u8::is_ascii_digit).count();
        out.push_str(&rest[..start]);
        if digits > 0 {
            let word = rest[..i].bytes().rev();
            let word = word.take_while(u8::is_ascii_alphabetic).count();
            let name = rest[i - word..start + digits].to_owned();
            let next = names.len();
            let _ = write!(out, "#{}", names.entry(name).or_insert(next));
        }
        rest = &rest[start + digits..];
    }
    out.push_str(rest);
    out
}

/// Without the stored XML of fields and bookmarks, which is written anew in
/// other words; the names in it stay.
fn without_markup(text: &str) -> String {
    const RAW: &str = "raw: \"";
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find(RAW) {
        let (before, raw) = rest.split_at(i + RAW.len());
        out.push_str(before);
        let mut escaped = false;
        let end = raw.find(|c| {
            let ends = c == '"' && !escaped;
            escaped = c == '\\' && !escaped;
            ends
        });
        let (raw, after) = raw.split_at(end.unwrap_or(raw.len()));
        for name in raw.split("name=\\\"").skip(1) {
            out.push_str(name.split('\\').next().unwrap_or_default());
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

#[test]
fn stored_xml_is_compared_by_its_names() {
    let told =
        |raw: &str| without_markup(&format!("{:?}", [("raw", raw)]).replace("(\"raw\", ", "raw: "));
    assert_eq!(told(r#"start id="1" name="A_b""#), r#"[raw: "A_b")]"#);
    assert_eq!(
        told(r#"<w:x w:name="A_b" w:id="0"/>"#),
        told(r#"start id="1" name="A_b""#)
    );
    assert_ne!(told(r#"name="A_c""#), told(r#"name="A_b""#));
    assert_eq!(told(""), r#"[raw: "")]"#);
}

/// Where two descriptions differ first, with a little around it.
fn first_difference(a: &[String], b: &[String]) -> Option<String> {
    if a.len() != b.len() {
        return Some(format!("{} parts, not {}", b.len(), a.len()));
    }
    let (a, b) = a.iter().zip(b).find(|(a, b)| a != b)?;
    let same = a.chars().zip(b.chars()).take_while(|(a, b)| a == b).count();
    let near = |s: &str| -> String { s.chars().skip(same.saturating_sub(50)).take(130).collect() };
    Some(format!("was …{}…, is …{}…", near(a), near(b)))
}

/// What is selected when a button is pressed.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Chosen {
    Nothing,
    Text,
    Table,
    Object,
}

const EVERY: [Chosen; 4] = [Chosen::Nothing, Chosen::Text, Chosen::Table, Chosen::Object];

impl Parts {
    fn put(&self, sample: &Sample, chosen: Chosen, window: &mut Window, cx: &mut App) {
        match sample {
            Sample::Word(doc) => self.document.update(cx, |view, cx| {
                view.set_document((**doc).clone(), cx);
                let Some(e) = view.word_mut() else { return };
                choose_in_word(e, chosen);
                cx.notify();
            }),
            Sample::Sheet(wb) => {
                let view = self.sheet.read(cx).view();
                view.update(cx, |view, cx| {
                    view.set_book(ed_grid::Book::from_workbook((**wb).clone()), cx);
                    let (top, left, bottom, right) = match chosen {
                        Chosen::Nothing => (20, 8, 20, 8),
                        Chosen::Text => (0, 0, 0, 0),
                        Chosen::Table | Chosen::Object => (0, 0, 4, 2),
                    };
                    let cells = ed_grid::Rect {
                        top,
                        left,
                        bottom,
                        right,
                    };
                    view.select(cells, cx);
                    if chosen == Chosen::Object {
                        view.insert_chart(ed_grid::ChartKind::Column, cx);
                    }
                });
            }
            Sample::Slides(pres, _) => self.slides.update(cx, |view, cx| {
                view.set_presentation((**pres).clone(), cx);
                choose_on_slide(view.editor_mut(), chosen);
                cx.notify();
            }),
        }
        self.shell
            .update(cx, |s, cx| s.show_editor(sample.kind(), window, cx));
    }

    /// What the window has now, of the kind of `sample`.
    fn now(&self, sample: &Sample, cx: &App) -> Sample {
        match sample {
            Sample::Sheet(_) => {
                let view = self.sheet.read(cx).view();
                Sample::Sheet(Box::new(view.read(cx).book().workbook().clone()))
            }
            Sample::Slides(_, file) => {
                let pres = self.slides.read(cx).editor().presentation();
                Sample::Slides(Box::new(pres.clone()), file.clone())
            }
            Sample::Word(_) => {
                let doc = self.document.read(cx).word().map(|e| e.doc().clone());
                Sample::Word(Box::new(doc.unwrap_or_default()))
            }
        }
    }

    /// One step back or forward, and whether another one could follow.
    fn step(&self, kind: Kind, back: bool, cx: &mut App) -> (bool, bool) {
        match kind {
            Kind::Excel => {
                let view = self.sheet.read(cx).view();
                view.update(cx, |view, cx| {
                    view.update_book(cx, |b| match back {
                        true => (b.undo(), b.can_undo()),
                        false => (b.redo(), b.can_redo()),
                    })
                })
            }
            Kind::Presentation => self.slides.update(cx, |view, _| {
                let e = view.editor_mut();
                match back {
                    true => (e.undo(), e.can_undo()),
                    false => (e.redo(), e.can_redo()),
                }
            }),
            _ => self.document.update(cx, |view, _| {
                view.word_mut().map_or((false, false), |e| match back {
                    true => (e.undo(), e.can_undo()),
                    false => (e.redo(), e.can_redo()),
                })
            }),
        }
    }
}

fn choose_in_word(e: &mut DocEditor<AppShaper>, chosen: Chosen) {
    use ed_editor::rich::Selection;
    use ed_model::doc::{Container, Pos};
    let blocks = e.doc().blocks_in_order();
    let texts = |in_table: bool| {
        let doc = e.doc();
        blocks
            .iter()
            .copied()
            .find(|b| {
                let cell = matches!(doc.parent(*b), Some(Container::Cell(_)));
                cell == in_table && doc.paragraph(*b).is_some_and(|p| p.text.len() > 3)
            })
            .expect("the sample has such a paragraph")
    };
    match chosen {
        Chosen::Nothing => {
            let at = Pos::new(texts(false), 0);
            e.select(Selection {
                anchor: at,
                head: at,
            });
        }
        Chosen::Text => {
            let block = texts(false);
            let len = e.doc().paragraph(block).map_or(0, |p| p.text.len());
            e.select_range(Pos::new(block, 0), Pos::new(block, len));
        }
        Chosen::Table => {
            let at = Pos::new(texts(true), 0);
            e.select(Selection {
                anchor: at,
                head: at,
            });
        }
        Chosen::Object => {
            let object = blocks.iter().find_map(|b| {
                let p = e.doc().paragraph(*b)?;
                let at = (0..p.text.len()).find(|i| p.text.object_at(*i).is_some())?;
                Some(Pos::new(*b, at))
            });
            e.select_object(object.expect("the sample has a shape"));
        }
    }
}

fn choose_on_slide(e: &mut ed_slides::SlideEditor<AppShaper>, chosen: Chosen) {
    use ed_model::slides::{ShapeKind, TextLoc, TextPos};
    e.go_to(0);
    let slide = e.presentation().slide_ids()[0];
    let find = |table: bool| {
        let shapes = &e.presentation().slide(slide).expect("a slide").shapes;
        let found = shapes.iter().rev().find(|s| match &s.kind {
            ShapeKind::Table(_) => table,
            ShapeKind::Auto(_) => !table && s.placeholder.is_none(),
            _ => false,
        });
        found.expect("the sample has it").id
    };
    let text = |shape, cell| TextPos {
        loc: TextLoc { slide, shape, cell },
        para: 0,
        offset: 0,
    };
    match chosen {
        Chosen::Nothing => e.select_shapes(Vec::new()),
        Chosen::Object => e.select_shapes(vec![find(false)]),
        Chosen::Text => {
            e.edit_text_at(text(find(false), None));
            e.select_all_text();
        }
        Chosen::Table => e.edit_text_at(text(find(true), Some((0, 0)))),
    }
}

/// The three files, as they are after they were read, so that writing them
/// again changes nothing by itself.
fn samples() -> Vec<Sample> {
    use ed_slides::NewShape;
    let mut word = DocEditor::new(shaper(), ed_docx::blank());
    word.type_text("A first line of English text\n");
    word.type_text(HINDI);
    word.type_text("\nThe last line\n");
    assert!(word.insert_table(3, 3));
    word.type_text("Cell नेपाली");
    choose_in_word(&mut word, Chosen::Nothing);
    word.insert_shape(
        Default::default(),
        Some(Rect::new(300.0, 300.0, 200.0, 80.0)),
        Some("Box"),
    );

    let mut book = ed_grid::Book::new();
    let rows = [
        ["Name", "Amount", "Date"],
        ["Kathmandu", "1200.5", "2026-01-02"],
        ["पोखरा", "300", "2026-02-03"],
        ["Biratnagar", "=B2+B3", "2026-03-04"],
        ["काठमाडौँ", "42", "2026-04-05"],
    ];
    for (row, cells) in rows.iter().enumerate() {
        for (col, text) in cells.iter().enumerate() {
            let at = CellRef {
                row: row as u32,
                col: col as u32,
            };
            book.enter(0, at, text).expect("a value of the sample");
        }
    }

    let (pres, file) = blank_slides();
    let mut slides = ed_slides::SlideEditor::new(shaper(), pres);
    let layout = slides.layouts()[1].0;
    slides.add_slide(layout).expect("a second slide");
    slides.go_to(0);
    slides.insert_table(2, 3).expect("a table");
    slides
        .insert_shape(NewShape::Rect, Rect::new(100.0, 100.0, 200.0, 90.0))
        .expect("a shape");
    choose_on_slide(&mut slides, Chosen::Text);
    slides.type_text("Shape रु ५००").expect("text in the shape");

    [
        Sample::Word(Box::new(word.doc().clone())),
        Sample::Sheet(Box::new(book.workbook().clone())),
        Sample::Slides(Box::new(slides.presentation().clone()), Rc::new(file)),
    ]
    .into_iter()
    .map(|s| s.through_a_file().expect("the sample can be written"))
    .collect()
}

/// Why a button is not pressed here, if it is not: it leaves the window.
fn goes_outside(step: &Step) -> Option<&'static str> {
    if ASK_FOR_FILES.contains(&step.button.as_ref()) {
        return Some("asks Windows for a file");
    }
    if CLIPBOARD.contains(&step.button.as_ref())
        && std::env::var_os("NEXIS_WALK_CLIPBOARD").is_none()
    {
        return Some("uses the clipboard of this PC, which may hold something of the user's");
    }
    match step.event()? {
        ShellEvent::File(_) => Some("a command for files"),
        ShellEvent::Slides(
            SlideCommand::Picture
            | SlideCommand::FillPicture
            | SlideCommand::BackgroundPicture { .. },
        ) => Some("asks Windows for a file"),
        ShellEvent::Slides(
            SlideCommand::Show { .. } | SlideCommand::View(SlideViewCommand::Reading),
        ) => Some("opens the slide show"),
        ShellEvent::Word(ed_ui::WordCommand::Review(ed_ui::actions::ReviewCommand::ReadAloud)) => {
            Some("speaks aloud")
        }
        _ => None,
    }
}

/// What the watching thread looks at: the step under way and since when.
type Under = Arc<Mutex<Option<(String, Instant)>>>;

/// Does the steps from number `from` on, and prints each: see [`press_all`].
async fn walk(
    kind: Kind,
    from: usize,
    parts: Parts,
    window: AnyWindowHandle,
    under: Under,
    cx: &mut AsyncApp,
) {
    // The test program has written the name of the test and no end of the line.
    println!();
    let only = std::env::var("NEXIS_WALK").unwrap_or_default();
    let mut number = 0;
    for sample in samples().into_iter().filter(|s| s.kind() == kind) {
        for chosen in EVERY {
            let ready = window.update(cx, |_, window, cx| {
                parts.put(&sample, chosen, window, cx);
            });
            ready.expect("the window is there");
            settle(window, cx).await;
            let steps = parts.shell.update(cx, |s, cx| s.steps(cx));
            for step in steps {
                let name = format!("{chosen:?}: {}", step.name);
                if !name.contains(&only) {
                    continue;
                }
                if let Some(why) = goes_outside(&step) {
                    if from == 0 {
                        println!("{SKIP}{name}: {why}");
                    }
                    continue;
                }
                number += 1;
                if number <= from {
                    continue;
                }
                println!("{STEP}{number} {name}");
                *under.lock().unwrap() = Some((name.clone(), Instant::now()));
                match press(&parts, window, &sample, chosen, &step, cx).await {
                    Ok(Did::Changed) => println!("{RIGHT}{name}"),
                    Ok(Did::Opened) => println!("{OPENED}{name}"),
                    Ok(Did::Nothing) => println!("{QUIET}{name}"),
                    Err(why) => println!("{WRONG}{name}: {}", why.replace('\n', " ")),
                }
            }
        }
    }
    *under.lock().unwrap() = None;
    println!("{DONE}{number}");
}

/// Lets what was begun come to its end, and draws the window.
async fn settle(window: AnyWindowHandle, cx: &mut AsyncApp) {
    for _ in 0..2 {
        cx.background_executor().spawn(async {}).await;
        let drawn = window.update(cx, |_, window, cx| window.draw(cx).clear(cx));
        drawn.expect("the window is there");
    }
}

/// Whether a dialog or a list of the ribbon is open.
fn is_open(parts: &Parts, window: &mut Window, cx: &mut App) -> bool {
    !ed_ui::dialog::layer(window, cx).read(cx).is_empty() || parts.shell.read(cx).drop_is_open()
}

/// Presses the keys, unless what they are for has closed.
async fn keys(parts: &Parts, window: AnyWindowHandle, keys: &[&'static str], cx: &mut AsyncApp) {
    for key in keys {
        let open = window.update(cx, |_, window, cx| {
            let open = is_open(parts, window, cx);
            if open {
                window.dispatch_keystroke(Keystroke::parse(key).expect("a key"), cx);
            }
            open
        });
        if !open.expect("the window is there") {
            return;
        }
        settle(window, cx).await;
    }
}

/// What a button did that is right.
enum Did {
    /// The document is another one, and undo, redo and the file agree.
    Changed,
    /// A dialog or list opened, and closing it left the document as it was.
    Opened,
    /// Nothing that can be seen in the document: a view, a pane, copying.
    Nothing,
}

async fn press(
    parts: &Parts,
    window: AnyWindowHandle,
    sample: &Sample,
    chosen: Chosen,
    step: &Step,
    cx: &mut AsyncApp,
) -> Result<Did, String> {
    let kind = sample.kind();
    let put = window.update(cx, |_, window, cx| {
        parts.put(sample, chosen, window, cx);
    });
    put.expect("the window is there");
    settle(window, cx).await;
    let before = cx.update(|cx| parts.now(sample, cx));
    let pressed = window.update(cx, |_, window, cx| {
        parts.shell.update(cx, |s, cx| s.do_step(step, window, cx));
    });
    pressed.expect("the window is there");
    settle(window, cx).await;
    let opened = window.update(cx, |_, window, cx| is_open(parts, window, cx));
    let opened = opened.expect("the window is there");
    // A dialog is answered with what it offers; a list with its first entry.
    // Once that has done something, a list that stays open is not used again.
    for key in ["down", "enter", "enter"] {
        keys(parts, window, &[key], cx).await;
        if key == "enter" && cx.update(|cx| parts.now(sample, cx)) != before {
            break;
        }
    }
    keys(parts, window, &["escape", "escape"], cx).await;

    let after = cx.update(|cx| parts.now(sample, cx));
    if after == before {
        return Ok(if opened { Did::Opened } else { Did::Nothing });
    }
    let mut told = Vec::new();
    cx.update(|cx| parts.step(kind, true, cx));
    settle(window, cx).await;
    let undone = cx.update(|cx| parts.now(sample, cx));
    if undone != before {
        let what = first_difference(&before.told(), &undone.told());
        told.push(format!("undo does not bring it back ({})", or_else(what)));
    }
    cx.update(|cx| parts.step(kind, false, cx));
    settle(window, cx).await;
    let redone = cx.update(|cx| parts.now(sample, cx));
    if redone != after {
        let what = first_difference(&after.told(), &redone.told());
        told.push(format!("redo does not do it again ({})", or_else(what)));
    }
    match after.through_a_file() {
        Err(why) => told.push(format!("the file cannot be written or read: {why}")),
        Ok(read) => {
            if let Some(what) = first_difference(&after.told(), &read.told()) {
                told.push(format!("the file has something else ({what})"));
            }
        }
    }
    if told.is_empty() {
        Ok(Did::Changed)
    } else {
        Err(told.join("; "))
    }
}

fn or_else(what: Option<String>) -> String {
    what.unwrap_or_else(|| "outside of the text".into())
}

// What the child process prints, for the test to read.
const STEP: &str = "step ";
const WRONG: &str = "wrong ";
const DONE: &str = "done ";
const RIGHT: &str = "right ";
const OPENED: &str = "opened ";
const QUIET: &str = "quiet ";
const SKIP: &str = "skipped ";
const PANIC: &str = "panic ";

const KINDS: [(Kind, &str); 3] = [
    (Kind::Word, "word"),
    (Kind::Excel, "excel"),
    (Kind::Presentation, "powerpoint"),
];

#[test]
fn the_samples_have_all_that_is_selected() {
    for sample in samples() {
        for chosen in EVERY {
            match &sample {
                Sample::Word(doc) => {
                    choose_in_word(&mut DocEditor::new(shaper(), (**doc).clone()), chosen);
                }
                Sample::Slides(pres, _) => {
                    let mut slides = ed_slides::SlideEditor::new(shaper(), (**pres).clone());
                    choose_on_slide(&mut slides, chosen);
                }
                Sample::Sheet(wb) => assert!(!wb.sheets.is_empty()),
            }
        }
    }
}

#[test]
fn every_button_of_word_can_be_pressed_undone_and_saved() {
    press_all("word");
}

#[test]
fn every_button_of_excel_can_be_pressed_undone_and_saved() {
    press_all("excel");
}

#[test]
fn every_button_of_powerpoint_can_be_pressed_undone_and_saved() {
    press_all("powerpoint");
}

/// The wrong ones by cause, the most frequent first: how many, which buttons,
/// and one of them whole. What differs from button to button (numbers, and
/// what is in brackets) does not make another cause.
fn by_cause(wrong: &[String]) -> String {
    let mut causes: BTreeMap<String, Vec<(&str, &str)>> = BTreeMap::new();
    for line in wrong {
        let mut parts = line.splitn(3, ": ");
        let (_, button) = (parts.next(), parts.next().unwrap_or(line));
        let mut depth = 0;
        let cause: String = parts
            .next()
            .unwrap_or_default()
            .chars()
            .filter(|c| {
                depth += i32::from(*c == '(');
                let keep = depth == 0 && !c.is_ascii_digit();
                depth -= i32::from(*c == ')' && depth > 0);
                keep
            })
            .take(120)
            .collect();
        causes.entry(cause).or_default().push((button, line));
    }
    let mut causes: Vec<_> = causes.into_values().collect();
    causes.sort_by_key(|c| std::cmp::Reverse(c.len()));
    let told = causes.iter().map(|all| {
        let mut buttons: Vec<_> = all.iter().map(|(button, _)| *button).collect();
        buttons.sort_unstable();
        buttons.dedup();
        let one: String = all[0].1.chars().take(600).collect();
        format!("{} times: {one}\n    {}", all.len(), buttons.join(" | "))
    });
    let told: Vec<_> = told.collect();
    format!("{} causes\n{}", told.len(), told.join("\n"))
}

#[test]
fn the_wrong_ones_are_told_by_cause() {
    let told = by_cause(&[
        "Text: Home › Bold: undo leaves 3 (a) lines".into(),
        "Table: Insert › Link: another".into(),
        "Object: Home › Italic: undo leaves 12 (b (c)) lines".into(),
    ]);
    assert_eq!(
        told,
        "2 causes\n2 times: Text: Home › Bold: undo leaves 3 (a) lines\n    \
         Home › Bold | Home › Italic\n1 times: Table: Insert › Link: another\n    \
         Insert › Link"
    );
}

/// In a process of its own, as a panic in a window ends it. Another one goes
/// on after the button that did it.
fn press_all(kind: &str) {
    let mut from = 0;
    let begun = Instant::now();
    let mut wrong = Vec::new();
    let mut others = Vec::new();
    let done = loop {
        let program = std::env::current_exe().expect("this program");
        let out = std::process::Command::new(program)
            .args(["--exact", "walk::in_a_process_of_its_own"])
            .args(["--ignored", "--nocapture", "--test-threads=1"])
            .env("NEXIS_WALK_KIND", kind)
            .env("NEXIS_WALK_FROM", from.to_string())
            .output()
            .expect("it starts");
        let text = String::from_utf8_lossy(&out.stdout);
        let (mut step, mut panic, mut done) = (None, String::new(), None);
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix(STEP) {
                step = rest.split_once(' ');
            } else if let Some(rest) = line.strip_prefix(WRONG) {
                wrong.push(rest.to_owned());
            } else if [RIGHT, OPENED, QUIET, SKIP]
                .iter()
                .any(|w| line.starts_with(w))
            {
                others.push(line.to_owned());
            } else if let Some(rest) = line.strip_prefix(DONE) {
                done = rest.parse::<usize>().ok();
            } else if let Some(rest) = line.strip_prefix(PANIC)
                && panic.is_empty()
            {
                panic = rest.to_owned();
            }
        }
        if let Some(done) = done {
            break done;
        }
        let errors = String::from_utf8_lossy(&out.stderr);
        let Some((number, name)) = step else {
            panic!("it did not begin ({}): {panic}\n{errors}", out.status);
        };
        wrong.push(format!(
            "{name}: ENDS THE PROGRAM ({}): {panic}",
            out.status
        ));
        from = number.parse().expect("a number");
        assert!(
            wrong.len() < 1000,
            "too much is wrong:\n{}",
            wrong.join("\n")
        );
    };
    let count = |word: &str| others.iter().filter(|l| l.starts_with(word)).count();
    let told = format!(
        "{done} pressed in {} s: {} changed the file rightly, {} opened something, {} changed \
         nothing in it, {} are wrong; {} not pressed",
        begun.elapsed().as_secs(),
        count(RIGHT),
        count(OPENED),
        count(QUIET),
        wrong.len(),
        count(SKIP),
    );
    println!("{told}");
    let list = format!(
        "{told}\n\nWRONG, {}\n\nEACH\n{}\n\n{}\n",
        by_cause(&wrong),
        wrong.join("\n"),
        others.join("\n")
    );
    let _ = std::fs::write(
        std::env::temp_dir().join(format!("nexis-walk-{kind}.txt")),
        list,
    );
    assert!(done > 100, "only {done} buttons were found");
    assert!(
        wrong.is_empty(),
        "{} of {done}, {}",
        wrong.len(),
        by_cause(&wrong)
    );
}

/// Without it the hidden window is minus two billion pixels high: dialogs fail
/// and nothing is drawn as the user sees it.
fn set_size() {
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command"])
        .arg(include_str!("walk_size.ps1"))
        .env("NEXIS_WALK_WINDOW", std::process::id().to_string())
        .output()
        .expect("PowerShell starts");
    assert!(
        out.status.success(),
        "the window has no size ({}): {}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
#[ignore = "press_all starts it"]
fn in_a_process_of_its_own() {
    let kind = std::env::var("NEXIS_WALK_KIND").unwrap_or_default();
    let Some((kind, _)) = KINDS.into_iter().find(|(_, name)| *name == kind) else {
        return;
    };
    let from = std::env::var("NEXIS_WALK_FROM")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(0);
    std::panic::set_hook(Box::new(|info| {
        let trace = std::backtrace::Backtrace::force_capture().to_string();
        let own = |l: &&str| l.contains(": ed_") || l.contains(": nexis");
        let own = |l: &&str| own(l) && !l.contains("walk::");
        let through: Vec<_> = trace.lines().filter(own).take(4).map(str::trim).collect();
        let what = info.to_string().replace('\n', " ");
        println!("{PANIC}{what}, in {}", through.join(" < "));
    }));
    let under = Under::default();
    let watched = under.clone();
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_secs(1));
            let now = watched.lock().map(|u| u.clone()).unwrap_or_default();
            if now.is_some_and(|(_, since)| since.elapsed() > STUCK) {
                println!("{PANIC}it does not come back; is a window of the system open?");
                std::process::exit(3);
            }
        }
    });
    gpui_platform::application()
        .with_assets(Icons)
        .run(move |cx: &mut App| {
            bind_all_keys(cx);
            let bounds = Bounds::centered(None, size(px(1280.0), px(800.0)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                show: false,
                focus: false,
                ..Default::default()
            };
            let ai = Setup {
                keys: Box::new(MemoryKeys::default()),
                store: ed_store::Store::in_memory().expect("a store"),
                store_problem: None,
                addresses: Vec::new(),
            };
            let files = files::Setup::open(None, false);
            let parts = Arc::new(Mutex::new(None));
            let made = parts.clone();
            let opened = cx.open_window(options, move |window, cx| {
                let doc = Doc::Word(Box::new(DocEditor::new(shaper(), ed_docx::blank())));
                let start = Options::default();
                let all = window_parts(doc, start, Some(Kind::Word), ai, files, window, cx);
                let shell = all.shell.clone();
                *made.lock().unwrap() = Some(all);
                shell
            });
            cx.spawn(async move |cx| {
                let window = opened.await.expect("a hidden window");
                let parts = parts.lock().unwrap().take().expect("the views");
                cx.background_executor().spawn(async { set_size() }).await;
                settle(window.into(), cx).await;
                let now = window.update(cx, |_, window, _| window.viewport_size());
                let now = now.expect("the window is there");
                assert!(now.width > px(1000.0) && now.height > px(600.0), "{now:?}");
                walk(kind, from, parts, window.into(), under, cx).await;
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
}
