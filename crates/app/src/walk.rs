//! Presses every button of the ribbon, in the real window but unseen, with a
//! document of each kind and each thing in it selected. Whatever a button
//! does must be one undo step or none, come back the same with undo and
//! redo, and be the same in the file.
//!
//! What every button did is written to `nexis-walk-word.txt` and so on in the
//! folder for temporary files. To look at one, set
//! `NEXIS_WALK=Insert`: only steps with that in their names are done.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ed_model::doc::{Doc as WordDoc, Inline, Paragraph};
use ed_model::sheet::{Border, CellRef, Style, Themed, Workbook, face_of};
use ed_model::slides::Presentation;
use ed_ui::actions::SlideViewCommand;
use ed_ui::shell::ribbon::Step;
use ed_ui::{ShellEvent, SlideCommand};
use gpui::{AnyWindowHandle, AsyncApp, FocusHandle, Keystroke, Window};

use super::*;
#[path = "walk_first.rs"]
mod first;
use first::{First, Only, Situation};
#[path = "walk_print.rs"]
mod print;
#[path = "walk_windows.rs"]
mod several;

use crate::files::sheet_file::{SheetFile, read_xlsx};
use crate::files::slides_file::{SlidesFile, blank as blank_slides, read_pptx};
use crate::files::word_file::{WordFile, read_docx};

const HINDI: &str = "नेपाली पाठ क्षेत्र र स्त्री";

const PICTURE: &[u8] = include_bytes!("../../../assets/brand/nexis-192.png");

/// Buttons that ask Windows for a file.
const ASK_FOR_FILES: [&str; 5] = [
    "pictures",
    "picture-file",
    "picture-replace",
    "sheet-background",
    "sheet-pictures",
];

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

    /// Whether this is `before` again. Undo may leave a style in a Word file
    /// that was added to its list, as Word does, and in a presentation the
    /// bytes of a sound or picture for doing it again. Those are in no file
    /// that is saved then: `a_sound_is_kept_with_its_file` in ed-pptx.
    fn is_back_at(&self, before: &Sample) -> bool {
        match (self, before) {
            (Sample::Word(now), Sample::Word(before)) if now != before => {
                let mut now = now.clone();
                let mut kept = before.styles.iter();
                if kept.all(|(id, style)| now.styles.get(id) == Some(style)) {
                    now.styles = before.styles.clone();
                }
                now == *before
            }
            (Sample::Slides(now, _), Sample::Slides(before, _)) if now != before => {
                let mut now = now.clone();
                let mut kept = before.media.iter();
                if kept.all(|(key, media)| now.media.get(key) == Some(media)) {
                    now.media = before.media.clone();
                }
                now == *before
            }
            _ => self == before,
        }
    }

    /// The content in its order, without the numbers that are only names
    /// inside the app and are given anew when a file is read.
    fn told(&self) -> Vec<String> {
        self.told_as(false)
    }

    /// The same without what a file cannot hold or puts in when it is
    /// written, and nobody sees.
    fn told_for_a_file(&self) -> Vec<String> {
        self.told_as(true)
    }

    fn told_as(&self, in_a_file: bool) -> Vec<String> {
        let mut names = HashMap::new();
        let mut tell = |text: String| {
            let text = renumbered(&content(&text), &mut names);
            match in_a_file {
                true => as_in_a_file(&text, self.kind()),
                false => text,
            }
        };
        match self {
            Sample::Word(doc) => doc
                .headers()
                .into_iter()
                .flat_map(|h| doc.blocks_within(ed_model::doc::Container::Header(h)))
                .chain(doc.blocks_in_order())
                .map(|id| match doc.paragraph(id) {
                    Some(p) if in_a_file => tell(format!("{:?}", without_formats_of_objects(p))),
                    Some(p) => tell(format!("{p:?}")),
                    None => tell(format!("{:?}", doc.block(id))),
                })
                .collect(),
            Sample::Sheet(wb) => wb
                .sheets
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    let spot = in_a_file.then(|| spot_in_a_file(wb, i));
                    let spot = spot.unwrap_or_else(|| s.spot.clone());
                    let s = ed_model::sheet::Sheet { spot, ..s.clone() };
                    let text = with_styles(&format!("{s:?}"), wb);
                    let text = text.replace("number_format: \"General\"", "number_format: \"\"");
                    tell(without_chance(&text))
                })
                .collect(),
            Sample::Slides(pres, _) => pres
                .slide_ids()
                .iter()
                .map(|id| format!("{:?}", pres.slide(*id)))
                .chain(pres.masters.values().map(|m| format!("{m:?}")))
                // In the order in which the masters show them.
                .chain(
                    pres.masters
                        .values()
                        .flat_map(|m| &m.layouts)
                        .map(|l| format!("{:?}", pres.layouts.get(l))),
                )
                .map(tell)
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

/// Without what only tells where something was stored: its XML, which is
/// written anew in other words (the names in `raw` stay), and the names of the
/// parts of the file. So what the app knows only as XML is not compared.
fn content(text: &str) -> String {
    const STORED: [&str; 5] = ["raw: ", "origin: ", "source: ", "media: ", "Other("];
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((i, key)) = STORED
        .iter()
        .filter_map(|key| Some((rest.find(key)?, *key)))
        .min_by_key(|(i, _)| *i)
    {
        let (before, value) = rest.split_at(i + key.len());
        out.push_str(before);
        let (some, inner) = match value.strip_prefix("Some(") {
            Some(inner) => (true, inner),
            None => (false, value),
        };
        let length = match inner.strip_prefix('"') {
            Some(quoted) => quoted_length(quoted).map(|n| n + 2),
            None if value.starts_with("None") => Some(4),
            None => Some(inner.bytes().take_while(u8::is_ascii_digit).count()),
        };
        rest = value;
        if let Some(length) = length.filter(|n| *n > 0) {
            if key == "raw: " {
                for name in inner[..length].split("name=\\\"").skip(1) {
                    out.push_str(name.split('\\').next().unwrap_or_default());
                }
            }
            out.push('_');
            let after = &inner[length..];
            rest = if some {
                after.strip_prefix(')').unwrap_or(after)
            } else {
                after
            };
        }
    }
    out.push_str(rest);
    out
}

/// Up to the quote that ends a string written by `Debug`.
fn quoted_length(text: &str) -> Option<usize> {
    let mut escaped = false;
    text.find(|c| {
        let ends = c == '"' && !escaped;
        escaped = c == '\\' && !escaped;
        ends
    })
}

/// Where the user was on a sheet, as a file says it: what shows first comes
/// after the frozen cells, and one sheet is open, the first one that shows
/// when none says so.
fn spot_in_a_file(wb: &Workbook, sheet: usize) -> ed_model::sheet::Spot {
    let s = &wb.sheets[sheet];
    let mut spot = s.spot.clone();
    spot.corner.row = spot.corner.row.max(s.frozen.rows);
    spot.corner.col = spot.corner.col.max(s.frozen.cols);
    let shown = |s: &ed_model::sheet::Sheet| s.tab.is_shown();
    let mut sheets = wb.sheets.iter();
    let open = sheets.position(|s| s.spot.open && shown(s));
    let open = open.or_else(|| wb.sheets.iter().position(shown));
    spot.open = open == Some(sheet);
    spot
}

#[test]
fn a_file_says_which_sheet_is_open() {
    let mut wb = ed_grid::Book::new().workbook().clone();
    let mut second = wb.sheets[0].clone();
    second.name = "Second".into();
    second.frozen.rows = 3;
    wb.sheets.push(second);
    let open = |wb: &Workbook| [0, 1].map(|i| spot_in_a_file(wb, i).open);
    assert_eq!(open(&wb), [true, false]);
    wb.sheets[1].spot.open = true;
    assert_eq!(open(&wb), [false, true]);
    wb.sheets[1].spot.open = false;
    wb.sheets[0].tab.state = ed_model::sheet::SheetState::Hidden;
    assert_eq!(open(&wb), [false, true]);
    // Scrolled away from what is frozen, the place counts.
    let row = |wb: &Workbook| spot_in_a_file(wb, 1).corner.row;
    assert_eq!(row(&wb), 3);
    wb.sheets[1].spot.corner.row = 40;
    assert_eq!(row(&wb), 40);
}

/// What a style takes from the theme counts only while it still has the
/// color or font that stands for (see `Themed`); a file has only that.
fn what_counts(s: &mut Style, wb: &Workbook) {
    let (theme, t, b) = (&wb.theme, s.themed, &s.borders);
    let line = |i: usize, b: Option<Border>| theme.stands(t.lines[i], b.and_then(|b| b.color));
    let design = wb.design();
    s.themed = Themed {
        font: theme.stands(t.font, s.font_color),
        fill: theme.stands(t.fill, s.fill_color),
        pattern: theme.stands(t.pattern, s.pattern.and_then(|p| p.color)),
        lines: [
            line(0, b.left),
            line(1, b.right),
            line(2, b.top),
            line(3, b.bottom),
        ],
        face: t
            .face
            .filter(|f| s.font_name.as_deref() == Some(face_of(&design, *f))),
    };
}

#[test]
fn a_font_of_the_theme_counts_while_it_is_there() {
    let wb = ed_grid::Book::new().workbook().clone();
    let mut s = Style {
        font_name: Some("Calibri".into()),
        ..Style::default()
    };
    s.themed.face = Some(ed_model::sheet::ThemeFace::Minor);
    what_counts(&mut s, &wb);
    assert!(s.themed.face.is_some());
    s.font_name = Some("Mangal".into());
    what_counts(&mut s, &wb);
    assert_eq!(s.themed.face, None);
}

/// The styles themselves in place of their numbers.
fn with_styles(text: &str, wb: &Workbook) -> String {
    const STYLE: &str = "StyleId(";
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find(STYLE) {
        out.push_str(&rest[..i]);
        rest = &rest[i + STYLE.len()..];
        let end = rest.find(')').unwrap_or(rest.len());
        let style = rest[..end]
            .parse()
            .ok()
            .and_then(|n: usize| wb.styles.get(n));
        // No font means that of the first style.
        let first = wb.styles.first();
        let style = style.cloned().map(|mut s| {
            if s.font_name.is_none() {
                s.font_name = first.and_then(|f| f.font_name.clone());
                s.themed.face = first.and_then(|f| f.themed.face);
            }
            s.font_size = s.font_size.or(first.and_then(|f| f.font_size));
            what_counts(&mut s, wb);
            s
        });
        let _ = write!(out, "{style:?}");
        rest = rest.get(end + 1..).unwrap_or_default();
    }
    out.push_str(rest);
    out
}

#[test]
fn only_the_content_is_compared() {
    let same = |a: &str, b: &str| assert_eq!(content(a), content(b));
    same(
        r#"{ origin: None, x: 1 }"#,
        r#"{ origin: Some("<a b=\"1\"/>)"), x: 1 }"#,
    );
    same(r#"{ source: Some(0) }"#, r#"{ source: None }"#);
    same(
        r#"fill: Some(Other("")), y: 2"#,
        r#"fill: Some(Other("<a/>")), y: 2"#,
    );
    same(
        r#"raw: "id=\"1\" name=\"A\"" }"#,
        r#"raw: "<w:x w:name=\"A\"/>" }"#,
    );
    assert_ne!(
        content(r#"raw: "name=\"A\"""#),
        content(r#"raw: "name=\"B\"""#)
    );
    assert_ne!(content("origin: None, x: 1"), content("origin: None, x: 2"));
    assert_eq!(content("source: Cells { a: 1 }"), "source: Cells { a: 1 }");
}

/// The field in which two descriptions differ first, and both there.
/// `text` with what stands between `begin` and `end` taken out everywhere.
fn without(text: &str, begin: &str, end: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find(begin) {
        let (before, value) = rest.split_at(i + begin.len());
        out.push_str(before);
        rest = value.find(end).map_or("", |n| &value[n..]);
    }
    out.push_str(rest);
    out
}

/// Values that are new at every calculation.
fn without_chance(text: &str) -> String {
    const VALUE: &str = "Cell { value: ";
    let mut out = String::with_capacity(text.len());
    for (i, cell) in text.split(VALUE).enumerate() {
        if i > 0 {
            out.push_str(VALUE);
        }
        let formula = cell.split_once(", formula: Some(\"");
        match formula.filter(|(_, f)| f.starts_with("RAND") || f.starts_with("NOW")) {
            Some((value, _)) => out.push_str(&cell[value.len()..]),
            None => out.push_str(cell),
        }
    }
    out
}

fn as_in_a_file(text: &str, kind: Kind) -> String {
    // Page numbers and what a note or diagram says are worked out anew.
    let mut out = String::with_capacity(text.len());
    for (i, part) in text.split("Opaque(Opaque { kind: ").enumerate() {
        if i > 0 {
            out.push_str("Opaque(Opaque { kind: ");
        }
        match part.split_once(", text: \"") {
            Some((kind, _)) if i > 0 => {
                let value = &part[kind.len() + 9..];
                let length = quoted_length(value).unwrap_or(0);
                out.push_str(kind);
                // A group is told by its parts, which are compared as well.
                match value[length..].split_once("_ }") {
                    Some((_, after)) if kind == "\"group\"" => out.push_str(after),
                    _ => out.push_str(&value[length..]),
                }
            }
            _ => out.push_str(part),
        }
    }
    // Every object needs a name in a file.
    let mut out = out;
    for name in ["Chart", "Text Box", "Picture"] {
        for number in 1..=3 {
            out = out.replace(&format!("name: \"{name} {number}\""), "name: \"\"");
        }
    }
    if kind == Kind::Excel {
        out = without_numbers_of_shapes(&out);
        // `refs` have the cells of a chart; those in its XML can be old.
        out = without(&out, "<c:f>", "</c:f>");
    }
    if kind == Kind::Presentation {
        // One size, bold and italic for all scripts.
        for field in ["size_cs: ", "bold_cs: ", "italic_cs: "] {
            out = without(&out, field, ", ");
        }
        out = without(&out, "ChartPart(", ")");
        out = out.replace("language: Some(\"en-US\")", "language: None");
    }
    out
}

/// The kept XML of a drawing has its old number and name; both are written
/// anew, the name as the drawing itself has it.
fn without_numbers_of_shapes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let tags = ["<xdr:cNvPr ", "<a:stCxn ", "<a:endCxn "];
    while let Some(i) = tags.iter().filter_map(|t| rest.find(t)).min() {
        let (before, tag) = rest.split_at(i);
        out.push_str(before);
        let (tag, after) = tag.split_at(tag.find('>').unwrap_or(tag.len()));
        let tag = without(tag, " id=\\\"", "\\\"");
        out.push_str(&without(&tag, " name=\\\"", "\\\""));
        rest = after;
    }
    out.push_str(rest);
    out
}

/// The letter that stands for a picture or shape can be bold; nobody sees it,
/// and it is not written.
fn without_formats_of_objects(p: &Paragraph) -> Paragraph {
    let mut p = p.clone();
    let mut at = 0;
    for i in 0..p.text.spans.len() {
        let len = p.text.spans[i].len;
        let object = p.text.object_at(at);
        if len == 3 && object.is_some_and(|o| !matches!(o, Inline::Opaque(_))) {
            p.text.spans[i].format = Default::default();
        }
        at += len;
    }
    p.text.normalize();
    p
}

#[test]
fn what_nobody_sees_is_left_out() {
    let same = |a: &str, b: &str, kind| assert_eq!(as_in_a_file(a, kind), as_in_a_file(b, kind));
    let page =
        |n: &str| format!(r#"[Opaque(Opaque {{ kind: "page number", text: "{n}", raw: _ }})]"#);
    same(&page(""), &page("1"), Kind::Word);
    same(
        "size: Some(16), size_cs: Some(16), color: None",
        "size: Some(16), size_cs: None, color: None",
        Kind::Presentation,
    );
    assert_ne!(
        as_in_a_file("size_cs: Some(16), color", Kind::Word),
        as_in_a_file("size_cs: None, color", Kind::Word)
    );
    let drawing = |id: u32, name: &str, own: &str| {
        let xml = format!(r#"<xdr:cNvPr id="{id}" name="{name}" descr="a"/><b/>"#);
        format!("name: {own:?}, xml: {xml:?}")
    };
    same(
        &drawing(2, "Old", "New"),
        &drawing(3, "New", "New"),
        Kind::Excel,
    );
    let chart = |cells: &str, refs: &str| format!("xml: <c:f>{cells}</c:f>, refs: {refs}");
    same(&chart("A1", "B1"), &chart("B1", "B1"), Kind::Excel);
    assert_ne!(
        as_in_a_file(&chart("A1", "A1"), Kind::Excel),
        as_in_a_file(&chart("A1", "B1"), Kind::Excel)
    );
    assert_ne!(
        as_in_a_file(&drawing(2, "Old", "New"), Kind::Excel),
        as_in_a_file(&drawing(2, "Old", "Old"), Kind::Excel)
    );
    let cell =
        |v: &str, f: &str| format!(r#"a Cell {{ value: {v}, formula: Some("{f}"), style: 1 }}"#);
    assert_eq!(
        without_chance(&cell("Number(0.5)", "RAND()")),
        without_chance(&cell("Number(0.7)", "RAND()"))
    );
    assert_eq!(
        without_chance(&cell("Number(5)", "A1")),
        cell("Number(5)", "A1")
    );
}

fn first_difference(a: &[String], b: &[String]) -> Option<(String, String)> {
    if a.len() != b.len() {
        let numbers = format!("{} parts, not {}", b.len(), a.len());
        return Some(("the number of parts".into(), numbers));
    }
    let (a, b) = a.iter().zip(b).find(|(a, b)| a != b)?;
    let same = a.chars().zip(b.chars()).take_while(|(a, b)| a == b).count();
    let near = |s: &str| -> String { s.chars().skip(same.saturating_sub(50)).take(130).collect() };
    let before: String = a.chars().take(same).collect();
    let field = before.rsplit_once(": ").map_or("", |(before, _)| before);
    let field = field
        .rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .next();
    let field = field.unwrap_or_default().to_owned();
    Some((field, format!("was …{}…, is …{}…", near(a), near(b))))
}

/// What is selected when a button is pressed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Chosen {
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
                    view.select(cells_of(chosen), cx);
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

    fn choose(&self, sample: &Sample, chosen: Chosen, cx: &mut App) {
        match sample {
            Sample::Word(_) => self.document.update(cx, |view, cx| {
                cx.notify();
                if let Some(e) = view.word_mut() {
                    choose_in_word(e, chosen);
                }
            }),
            Sample::Sheet(_) => {
                let view = self.sheet.read(cx).view();
                view.update(cx, |view, cx| view.select(cells_of(chosen), cx));
            }
            Sample::Slides(..) => self
                .slides
                .update(cx, |view, _| choose_on_slide(view.editor_mut(), chosen)),
        }
    }

    /// Does what no button does by itself.
    fn first(&self, first: First, cx: &mut App) {
        let kind = self.shell.read(cx).kind();
        if kind == Kind::Excel {
            let view = self.sheet.read(cx).view();
            return view.update(cx, |view, cx| match first {
                First::Enter(col, row, text) => {
                    let sheet = view.sheet_index();
                    view.update_book(cx, |b| b.enter(sheet, CellRef { row, col }, text))
                        .expect("a value");
                }
                First::Cells((left, top), (right, bottom)) => {
                    let cells = ed_grid::Rect {
                        top,
                        left,
                        bottom,
                        right,
                    };
                    view.select(cells, cx);
                }
                First::Object => view.insert_chart(ed_grid::ChartKind::Bar, cx),
                First::Picture => {
                    view.insert_pictures(vec![("A picture".into(), PICTURE.into())], cx);
                }
                First::Draw => {
                    let (preset, arrows) = ("rect", [false; 2]);
                    view.draw_next(ed_slides::NewShape::Form { preset, arrows }, cx);
                }
                First::Pivot => {
                    let at = CellRef { row: 7, col: 4 };
                    view.update_book(cx, |b| add_pivot(b, at));
                    view.select(ed_grid::Rect::cell(at), cx);
                }
                First::Sparks => {
                    let area = |top, left, bottom, right| ed_grid::Rect {
                        top,
                        left,
                        bottom,
                        right,
                    };
                    let (from, to) = (area(1, 1, 2, 2), area(1, 5, 2, 5));
                    let line = ed_model::sheet::SparkKind::Line;
                    let done = view.update_book(cx, |b| b.add_sparks(0, line, (0, from), to));
                    done.expect("cells can have small charts");
                    view.select(to, cx);
                }
                First::Note | First::Comment => {
                    let (sheet, at) = (view.sheet_index(), CellRef { row: 7, col: 3 });
                    let done = view.update_book(cx, |b| match first {
                        First::Note => b.set_note(sheet, at, "A note", "Nexis"),
                        _ => b.write_remark(sheet, at, "A comment", "Nexis", 1_790_000_000_000),
                    });
                    done.expect("a cell can have one");
                    let cells = ed_grid::Rect::cell(at);
                    view.select(cells, cx);
                }
                _ => {}
            });
        }
        if kind == Kind::Presentation {
            return self.slides.update(cx, |view, cx| {
                cx.notify();
                if first == First::Object {
                    let place = Rect::new(400.0, 250.0, 120.0, 60.0);
                    let _ = view
                        .editor_mut()
                        .insert_shape(ed_slides::NewShape::Rect, place);
                }
                if first == First::AllObjects {
                    select_all_shapes(view.editor_mut());
                }
                if first == First::Picture {
                    let made = view
                        .editor_mut()
                        .insert_picture(PICTURE.to_vec(), "A picture");
                    made.expect("a picture");
                }
                if first == First::Comment {
                    let _ = {
                        let by = ed_model::slides::CommentAuthor::new("Nexis");
                        view.editor_mut().add_comment(&Arc::new(by), "A note")
                    };
                }
            });
        }
        self.document.update(cx, |view, cx| {
            // The ribbon looks again at what is selected.
            cx.notify();
            let Some(e) = view.word_mut() else { return };
            match first {
                First::Type(text) => e.type_text(text),
                First::Object => {
                    let n = e.object_list().len() as f32;
                    let place = Rect::new(320.0 + 90.0 * n, 320.0 + 70.0 * n * n, 200.0, 80.0);
                    e.insert_shape(Default::default(), Some(place), Some("Box"));
                }
                First::AllObjects => {
                    let all = e.object_list();
                    e.select_object(all[0].at);
                    for object in &all[1..] {
                        e.toggle_object(object.at);
                    }
                }
                First::Comment => {
                    e.add_comment("A note");
                }
                First::Picture => {
                    let files = vec![(PICTURE.to_vec(), "A picture".to_owned())];
                    assert_eq!(e.insert_pictures(files), 1);
                }
                First::Header => {
                    e.open_header(ed_model::doc::HeaderKind::Header);
                    // An empty one goes away when it is left.
                    e.type_text("Header शीर्षक");
                }
                _ => {}
            }
        })
    }

    /// Whether something was put in beside `sample`, and is selected.
    fn has_new_thing(&self, sample: &Sample, cx: &App) -> bool {
        let selected = match sample {
            Sample::Sheet(_) => true,
            Sample::Slides(..) => {
                let slides = self.slides.read(cx);
                slides.editor().selected_shapes().len() == 1
            }
            Sample::Word(_) => {
                let word = self.document.read(cx).word();
                word.is_some_and(|e| e.selected_object().is_some())
            }
        };
        selected && self.now(sample, cx) != *sample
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

    /// One step back or forward.
    fn step(&self, kind: Kind, back: bool, cx: &mut App) {
        match kind {
            Kind::Excel => {
                let view = self.sheet.read(cx).view();
                view.update(cx, |view, cx| {
                    view.update_book(cx, |b| match back {
                        true => b.undo(),
                        false => b.redo(),
                    });
                });
            }
            Kind::Presentation => self.slides.update(cx, |view, cx| {
                view.step(back);
                cx.notify();
            }),
            _ => self.document.update(cx, |view, _| {
                view.word_mut().map(|e| match back {
                    true => e.undo(),
                    false => e.redo(),
                });
            }),
        }
    }
}

/// A pivot table with names down the side and the sums of the amounts.
fn add_pivot(b: &mut ed_grid::Book, at: CellRef) {
    use ed_model::sheet::{PivotAxis, PivotValue, ShowAs, Summary};
    let place = ed_grid::PivotPlace::At(0, at);
    let made = b.create_pivot("Sheet1!$A$1:$C$5", place);
    let (sheet, id) = made.expect("a pivot table");
    let mut pivot = b.pivot(sheet, id).expect("the one just made").clone();
    pivot.rows = vec![PivotAxis::Field(0)];
    pivot.values = vec![PivotValue {
        field: 1,
        name: "Sum of Amount".into(),
        summary: Summary::Sum,
        show: ShowAs::Value,
        number_format: None,
    }];
    let done = b.change_pivot("Fields", sheet, pivot, true);
    assert_eq!(done.expect("fields"), ed_grid::PivotDone::Done);
}

fn select_all_shapes(e: &mut ed_slides::SlideEditor<AppShaper>) {
    use ed_model::slides::ShapeKind;
    let slide = e.presentation().slide_ids()[0];
    let shapes = &e.presentation().slide(slide).expect("a slide").shapes;
    let own = shapes
        .iter()
        .filter(|s| s.placeholder.is_none() && matches!(s.kind, ShapeKind::Auto(_)));
    let own = own.map(|s| s.id).collect();
    e.select_shapes(own);
}

fn cells_of(chosen: Chosen) -> ed_grid::Rect {
    let (top, left, bottom, right) = match chosen {
        Chosen::Nothing => (20, 8, 20, 8),
        Chosen::Text => (0, 0, 0, 0),
        Chosen::Table | Chosen::Object => (0, 0, 4, 2),
    };
    ed_grid::Rect {
        top,
        left,
        bottom,
        right,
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
    use ed_ui::actions::{DesignCommand as D, PageCommand as P, WordObjectCommand as W};
    if let Some(why) = step.not() {
        return Some(why);
    }
    if ASK_FOR_FILES.contains(&step.button.as_ref()) {
        return Some("asks Windows for a file");
    }
    if let Some(ed_ui::SheetCommand::Page(P::BrowseTheme | P::SaveTheme | P::HeaderPicture)) =
        step.sheet()
    {
        return Some("asks Windows for a file");
    }
    match step.event()? {
        ShellEvent::File(_) => Some("a command for files"),
        ShellEvent::Word(
            ed_ui::WordCommand::Object(W::File | W::OpenFile)
            | ed_ui::WordCommand::Design(D::BrowseTheme | D::SaveTheme),
        ) => Some("asks Windows for a file"),
        ShellEvent::Word(ed_ui::WordCommand::Object(W::Screen)) => {
            Some("takes pictures of the windows of the user")
        }
        ShellEvent::Word(ed_ui::WordCommand::Design(D::AskDefault)) => {
            Some("changes every new document")
        }
        ShellEvent::Slides(
            SlideCommand::Picture
            | SlideCommand::FillPicture
            | SlideCommand::BackgroundPicture { .. },
        ) => Some("asks Windows for a file"),
        ShellEvent::Slides(
            SlideCommand::Show { .. }
            | SlideCommand::View(SlideViewCommand::Reading)
            | SlideCommand::SlideShow(
                ed_ui::actions::SlideShowCommand::Custom(_)
                | ed_ui::actions::SlideShowCommand::Rehearse,
            ),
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
    let everything = !only.is_empty() || std::env::var_os("NEXIS_WALK_ALL").is_some();
    let mut number = 0;
    for sample in samples().into_iter().filter(|s| s.kind() == kind) {
        // Those that could be pressed in a situation before.
        let mut could = BTreeSet::new();
        for (round, situation) in first::situations(kind).into_iter().enumerate() {
            ready(&parts, window, &sample, situation, cx).await;
            if matches!(situation.only, Only::Thing(_)) {
                let there = cx.update(|cx| parts.has_new_thing(&sample, cx));
                if from == 0 && !there {
                    let name = situation.name();
                    println!("{WRONG}{name}: (test): the thing is not there or not selected");
                }
            }
            let steps = parts.shell.update(cx, |s, cx| s.steps(cx));
            let mut entries = HashMap::new();
            let before = could.clone();
            for step in steps {
                let name = told_name(&step);
                if step.not().is_none() {
                    could.insert(name.clone());
                }
                let pressed = match situation.only {
                    Only::All => everything || is_turn(&name, round, &mut entries),
                    Only::Tab(tab) => tab == first::tab_of(&name),
                    Only::Group(group) => name.starts_with(group),
                    Only::Thing(_) => {
                        step.not().is_none()
                            && (first::is_for_things(&name) || !before.contains(&name))
                    }
                };
                if !pressed {
                    continue;
                }
                let name = format!("{}: {name}", situation.name());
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
                ready(&parts, window, &sample, situation, cx).await;
                match press(&parts, window, &sample, &step, cx).await {
                    Ok(Did::Changed) => println!("{RIGHT}{name}"),
                    Ok(Did::Opened) => println!("{OPENED}{name}"),
                    Ok(Did::View) => println!("{VIEW}{name}"),
                    Ok(Did::Nothing) => println!("{QUIET}{name}"),
                    Err(why) => println!("{WRONG}{name}: {}", why.replace('\n', " ")),
                }
            }
        }
    }
    *under.lock().unwrap() = None;
    println!("{DONE}{number}");
}

/// Long lists do much the same with every entry: the first three are pressed
/// in all of the usual situations, each other one in one of them.
fn is_turn(name: &str, round: usize, entries: &mut HashMap<String, usize>) -> bool {
    let Some((list, _)) = name
        .rsplit_once(" \u{203a} ")
        .filter(|(list, _)| list.matches('\u{203a}').count() >= 2)
    else {
        return true;
    };
    let count = entries.entry(list.to_owned()).or_default();
    *count += 1;
    *count <= 3 || *count % EVERY.len() == round
}

#[test]
fn every_entry_of_a_list_has_its_turn() {
    let turns = |name: &dyn Fn(usize) -> String| -> Vec<usize> {
        let mut pressed = vec![0; 9];
        for round in 0..EVERY.len() {
            let mut entries = HashMap::new();
            for (i, pressed) in pressed.iter_mut().enumerate() {
                *pressed += usize::from(is_turn(&name(i), round, &mut entries));
            }
        }
        pressed
    };
    let list = turns(&|i| format!("Home › Font › Size › {i}"));
    assert_eq!(list, [4, 4, 4, 1, 1, 1, 1, 1, 1]);
    let buttons = turns(&|i| format!("Home › Font › {i}"));
    assert_eq!(buttons, [4; 9]);
}

/// Presses the buttons `names` once more, each after what gives it something
/// to do: what [`first::of`] says, or another entry of the same list.
async fn walk_again(
    kind: Kind,
    from: usize,
    names: &[String],
    parts: Parts,
    window: AnyWindowHandle,
    under: Under,
    cx: &mut AsyncApp,
) {
    println!();
    let samples = samples();
    let sample = samples.iter().find(|s| s.kind() == kind);
    let sample = sample.expect("a sample of each kind");
    let mut number = 0;
    for name in names {
        let situations = first::situations_of(kind, name);
        let begun = number;
        number += situations.len();
        for (j, situation) in situations.into_iter().enumerate() {
            let number = begun + j + 1;
            if number <= from {
                continue;
            }
            let full = format!("{}, prepared: {name}", situation.name());
            println!("{STEP}{number} {full}");
            *under.lock().unwrap() = Some((full.clone(), Instant::now()));
            ready(&parts, window, sample, situation, cx).await;
            prepare(&parts, window, sample, situation.chosen, name, cx).await;
            let steps = parts.shell.update(cx, |s, cx| s.steps(cx));
            let step = steps.iter().find(|s| told_name(s) == *name);
            let Some(step) = step.filter(|s| goes_outside(s).is_none()) else {
                continue;
            };
            match press(&parts, window, sample, step, cx).await {
                // It may do more with something else selected.
                Ok(did @ (Did::Nothing | Did::View)) => {
                    let word = if matches!(did, Did::View) {
                        VIEW
                    } else {
                        QUIET
                    };
                    println!("{word}{full}");
                    continue;
                }
                Ok(Did::Changed) => println!("{RIGHT}{full}"),
                Ok(Did::Opened) => println!("{OPENED}{full}"),
                Err(why) => println!("{WRONG}{full}: {}", why.replace('\n', " ")),
            }
            break;
        }
    }
    *under.lock().unwrap() = None;
    println!("{DONE}{number}");
}

/// The name of a step in what is printed, where ": " ends it.
fn told_name(step: &Step) -> String {
    let name = step.name.replace(": ", ", ");
    // The button for the zoom has the zoom of now as its name.
    match name.split_once("\u{203a} Zoom ") {
        Some((before, now)) if now.starts_with(|c: char| c.is_ascii_digit()) => {
            let entry = now.split_once('%').map_or("", |(_, entry)| entry);
            format!("{before}\u{203a} Zoom{entry}")
        }
        _ => name,
    }
}

async fn prepare(
    parts: &Parts,
    window: AnyWindowHandle,
    sample: &Sample,
    chosen: Chosen,
    name: &str,
    cx: &mut AsyncApp,
) {
    let Some(firsts) = first::of(sample.kind(), name) else {
        // Another one of the same list.
        let steps = parts.shell.update(cx, |s, cx| s.steps(cx));
        let list = name
            .rsplit_once(" \u{203a} ")
            .map_or(name, |(list, _)| list);
        let other = steps.iter().find(|s| {
            let other = told_name(s);
            let entry = other
                .strip_prefix(list)
                .and_then(|r| r.strip_prefix(" \u{203a} "));
            other != name
                && entry.is_some_and(|e| !e.contains('\u{203a}'))
                && goes_outside(s).is_none()
        });
        if let Some(other) = other {
            press_first(parts, window, other, cx).await;
        }
        return;
    };
    do_firsts(parts, window, sample, chosen, firsts, cx).await;
}

async fn do_firsts(
    parts: &Parts,
    window: AnyWindowHandle,
    sample: &Sample,
    chosen: Chosen,
    firsts: &[First],
    cx: &mut AsyncApp,
) {
    for first in firsts {
        match *first {
            First::Press(other) => {
                let now = parts.shell.update(cx, |s, cx| s.steps(cx));
                let step = now.iter().find(|s| told_name(s) == other);
                if let Some(step) = step.filter(|s| goes_outside(s).is_none()) {
                    press_first(parts, window, step, cx).await;
                }
            }
            First::Draw => {
                cx.update(|cx| parts.first(First::Draw, cx));
                settle(window, cx).await;
                // On the cells also where the screen, and so the window, is
                // no wider than 1024 pixels: the chat takes 425 of them.
                click(window, gpui::point(px(300.0), px(500.0)), cx).await;
            }
            First::Key(key) => {
                let pressed = window.update(cx, |_, window, cx| {
                    window.dispatch_keystroke(Keystroke::parse(key).expect("a key"), cx)
                });
                pressed.expect("the window is there");
            }
            First::Wait => {
                let wait = Duration::from_millis(1500);
                cx.background_executor().timer(wait).await;
            }
            First::Choose => cx.update(|cx| parts.choose(sample, chosen, cx)),
            other => cx.update(|cx| parts.first(other, cx)),
        }
        settle(window, cx).await;
    }
}

/// A click into the window.
async fn click(window: AnyWindowHandle, position: gpui::Point<gpui::Pixels>, cx: &mut AsyncApp) {
    use gpui::{InputEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent};
    let (button, modifiers) = (MouseButton::Left, Default::default());
    let events = [
        MouseMoveEvent {
            position,
            pressed_button: None,
            modifiers,
        }
        .to_platform_input(),
        MouseDownEvent {
            button,
            position,
            modifiers,
            click_count: 1,
            first_mouse: false,
        }
        .to_platform_input(),
        MouseUpEvent {
            button,
            position,
            modifiers,
            click_count: 1,
        }
        .to_platform_input(),
    ];
    for event in events {
        let done = window.update(cx, |_, window, cx| window.dispatch_event(event, cx));
        done.expect("the window is there");
        settle(window, cx).await;
    }
}

/// Presses a button and answers what it asks with what it offers.
async fn press_first(parts: &Parts, window: AnyWindowHandle, step: &Step, cx: &mut AsyncApp) {
    let home = window.update(cx, |_, window, cx| window.focused(cx));
    let home = home.expect("the window is there");
    let pressed = window.update(cx, |_, window, cx| {
        parts.shell.update(cx, |s, cx| s.do_step(step, window, cx));
    });
    pressed.expect("the window is there");
    settle(window, cx).await;
    keys(
        parts,
        &home,
        window,
        &["down", "enter", "escape", "escape"],
        cx,
    )
    .await;
}

/// Lets what was begun come to its end, and draws the window.
async fn settle(window: AnyWindowHandle, cx: &mut AsyncApp) {
    for _ in 0..2 {
        cx.background_executor().spawn(async {}).await;
        let drawn = window.update(cx, |_, window, cx| window.draw(cx).clear(cx));
        drawn.expect("the window is there");
    }
}

/// Whether something has opened that takes the keys: a dialog, a list of the
/// ribbon, or a field or pane beside the document, which had the focus `home`.
fn is_open(parts: &Parts, home: &Option<FocusHandle>, window: &mut Window, cx: &mut App) -> bool {
    !ed_ui::dialog::layer(window, cx).read(cx).is_empty()
        || parts.shell.read(cx).drop_is_open()
        || window.focused(cx) != *home
}

/// Presses the keys, unless what they are for has closed.
async fn keys(
    parts: &Parts,
    home: &Option<FocusHandle>,
    window: AnyWindowHandle,
    keys: &[&'static str],
    cx: &mut AsyncApp,
) {
    for key in keys {
        let open = window.update(cx, |_, window, cx| {
            let open = is_open(parts, home, window, cx);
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
    /// The file is as it was, and the window shows something else: a view, a
    /// pane, a message, another button that is on.
    View,
    Nothing,
}

fn showing(parts: &Parts, window: &mut Window, cx: &mut App) -> String {
    let own = match parts.shell.read(cx).kind() {
        Kind::Excel => format!("{:?}", parts.sheet.read(cx).view().read(cx).selection()),
        Kind::Presentation => parts.slides.read(cx).seen(),
        _ => parts.document.read(cx).seen(),
    };
    own + &parts.shell.update(cx, |s, cx| s.showing(window, cx))
}

async fn ready(
    parts: &Parts,
    window: AnyWindowHandle,
    sample: &Sample,
    situation: Situation,
    cx: &mut AsyncApp,
) {
    let chosen = situation.chosen;
    let put = window.update(cx, |_, window, cx| {
        assert!(ed_ui::clipboard::is_own(), "that of the PC is the user's");
        let text = gpui::ClipboardItem::new_string("Pasted पाठ".into());
        ed_ui::clipboard::write(cx, text);
        parts.put(sample, chosen, window, cx);
    });
    put.expect("the window is there");
    settle(window, cx).await;
    if situation.first.is_empty() {
        return;
    }
    do_firsts(parts, window, sample, chosen, situation.first, cx).await;
    // A pane that opened has the keys; the button is pressed from the page.
    let back = window.update(cx, |_, window, cx| {
        let kind = sample.kind();
        parts
            .shell
            .update(cx, |s, cx| s.show_editor(kind, window, cx));
    });
    back.expect("the window is there");
    settle(window, cx).await;
}

async fn press(
    parts: &Parts,
    window: AnyWindowHandle,
    sample: &Sample,
    step: &Step,
    cx: &mut AsyncApp,
) -> Result<Did, String> {
    let kind = sample.kind();
    let before = cx.update(|cx| parts.now(sample, cx));
    let home = window.update(cx, |_, window, cx| window.focused(cx));
    let home = home.expect("the window is there");
    let showed = window.update(cx, |_, window, cx| showing(parts, window, cx));
    let pressed = window.update(cx, |_, window, cx| {
        parts.shell.update(cx, |s, cx| s.do_step(step, window, cx));
    });
    pressed.expect("the window is there");
    settle(window, cx).await;
    let typing =
        cx.update(|cx| kind == Kind::Excel && parts.sheet.read(cx).view().read(cx).is_editing());
    let opened = window.update(cx, |_, window, cx| is_open(parts, &home, window, cx));
    let opened = opened.expect("the window is there");
    let shows = window.update(cx, |_, window, cx| showing(parts, window, cx));
    // A dialog is answered with what it offers; a list with its first entry.
    // Once that has done something, a list that stays open is not used again.
    for key in ["down", "enter", "enter"] {
        // A formula that was begun waits for more, not for Enter.
        if typing {
            break;
        }
        keys(parts, &home, window, &[key], cx).await;
        if key == "enter" && cx.update(|cx| parts.now(sample, cx)) != before {
            break;
        }
    }
    keys(parts, &home, window, &["escape", "escape"], cx).await;

    let after = cx.update(|cx| parts.now(sample, cx));
    if after == before {
        return Ok(match opened || typing {
            true => Did::Opened,
            false if shows.ok() != showed.ok() => Did::View,
            false => Did::Nothing,
        });
    }
    let mut told = Vec::new();
    cx.update(|cx| parts.step(kind, true, cx));
    settle(window, cx).await;
    let undone = cx.update(|cx| parts.now(sample, cx));
    if !NOT_UNDONE.iter().any(|n| step.name.contains(n)) && !undone.is_back_at(&before) {
        let what = first_difference(&before.told(), &undone.told());
        told.push(problem("undo does not bring it back", what));
    }
    cx.update(|cx| parts.step(kind, false, cx));
    settle(window, cx).await;
    let redone = cx.update(|cx| parts.now(sample, cx));
    if redone != after && !CHANCE.iter().any(|n| step.name.contains(n)) {
        let what = first_difference(&after.told(), &redone.told());
        told.push(problem("redo does not do it again", what));
    }
    match after.through_a_file() {
        Err(why) => {
            told.push((
                format!("the file cannot be written or read: {why}"),
                String::new(),
            ));
        }
        Ok(read) => {
            let what = first_difference(&after.told_for_a_file(), &read.told_for_a_file());
            if what.is_some() {
                told.push(problem("the file has something else", what));
            }
        }
    }
    if told.is_empty() {
        Ok(Did::Changed)
    } else {
        let (causes, details): (Vec<_>, Vec<_>) = told.into_iter().unzip();
        Err(format!(
            "{}{DETAIL}{}",
            causes.join("; "),
            details.join("; ")
        ))
    }
}

fn problem(what: &str, at: Option<(String, String)>) -> (String, String) {
    match at {
        Some((field, detail)) => (format!("{what}, at \"{field}\""), detail),
        None => (format!("{what}, outside of the text"), String::new()),
    }
}

/// Between the cause, by which the wrong ones are grouped, and what was seen.
const DETAIL: &str = " \u{2014} ";

/// Settings, which Office does not undo either.
const NOT_UNDONE: [&str; 4] = [
    "Formulas \u{203a} Calculation",
    "Track Changes",
    "Restrict Editing",
    "View \u{203a} Zoom",
];

/// Functions whose value is another one at every calculation.
const CHANCE: [&str; 3] = ["RAND", "NOW", "Formulas \u{203a} Calculation"];

// What the child process prints, for the test to read.
const STEP: &str = "step ";
const WRONG: &str = "wrong ";
const DONE: &str = "done ";
const RIGHT: &str = "right ";
const OPENED: &str = "opened ";
const VIEW: &str = "view ";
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

/// What was found out about a button in all the situations it was pressed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Found {
    /// Wrong at least once.
    Wrong,
    /// Changed the file rightly, or opened something, at least once.
    Works,
    View,
    Dead,
    NotPressed,
}

type Buttons = BTreeMap<Found, BTreeMap<String, String>>;

/// Every button once, with the first reason if it is wrong or not pressed.
fn by_button(others: &[String], wrong: &[String]) -> Buttons {
    use Found::*;
    let mut found: BTreeMap<String, (Found, String)> = BTreeMap::new();
    let others = others.iter().filter_map(|line| {
        let words = [
            (RIGHT, Works),
            (OPENED, Works),
            (VIEW, View),
            (QUIET, Dead),
            (SKIP, NotPressed),
        ];
        let (word, what) = words.into_iter().find(|(w, _)| line.starts_with(w))?;
        Some((what, &line[word.len()..]))
    });
    for (what, line) in others.chain(wrong.iter().map(|l| (Wrong, l.as_str()))) {
        // "Text: Home › Bold: why"
        let Some((_, rest)) = line.split_once(": ") else {
            continue;
        };
        let (name, why) = match what {
            Wrong | NotPressed => rest.split_once(": ").unwrap_or((rest, "")),
            _ => (rest, ""),
        };
        let seen = found
            .entry(name.to_owned())
            .or_insert((what, why.to_owned()));
        if what < seen.0 {
            *seen = (what, why.to_owned());
        }
    }
    // A button that only opens a list is known by its entries.
    let names: Vec<_> = found.keys().cloned().collect();
    found.retain(|name, (what, why)| {
        let list = format!("{name} \u{203a} ");
        !(*what == NotPressed && why == "grey" && names.iter().any(|n| n.starts_with(&list)))
    });
    let mut out: Buttons = [Wrong, Works, View, Dead, NotPressed]
        .map(|f| (f, BTreeMap::new()))
        .into();
    for (name, (what, why)) in found {
        out.entry(what).or_default().insert(name, why);
    }
    out
}

/// How many of the buttons for which `which` holds do what.
fn counted(buttons: &Buttons, which: impl Fn(&str) -> bool) -> String {
    let of = |found: Found| buttons[&found].keys().filter(|n| which(n)).count();
    format!(
        "{} buttons: {} work, {} change the view, {} are wrong, {} did nothing, {} not pressed",
        buttons.keys().map(|f| of(*f)).sum::<usize>(),
        of(Found::Works),
        of(Found::View),
        of(Found::Wrong),
        of(Found::Dead),
        of(Found::NotPressed),
    )
}

#[test]
fn every_button_is_counted_once() {
    let others = [
        "quiet Nothing: Home › Bold",
        "right Text: Home › Bold",
        "right Nothing: Home › Link",
        "quiet Nothing: View › Marks",
        "skipped Nothing: Home › Cut: grey",
        "skipped Nothing: View › Marks: grey",
        "view Nothing: View › Ruler",
    ];
    let wrong = ["Text: Home › Link: undo: fails".to_owned()];
    let found = by_button(&others.map(str::to_owned), &wrong);
    let names = |f| found[&f].keys().map(String::as_str).collect::<Vec<_>>();
    assert_eq!(names(Found::Works), ["Home › Bold"]);
    assert_eq!(names(Found::Wrong), ["Home › Link"]);
    assert_eq!(found[&Found::Wrong]["Home › Link"], "undo: fails");
    assert_eq!(names(Found::View), ["View › Ruler"]);
    assert_eq!(names(Found::Dead), ["View › Marks"]);
    assert_eq!(names(Found::NotPressed), ["Home › Cut"]);
    let table = by_button(&["right Table: Table › Rows › Above".to_owned()], &wrong);
    let count = |of_it| counted(&table, |n| first::of_a_selection(n) == of_it);
    assert!(count(true).starts_with("1 buttons: 1 work, 0 change"));
    assert!(count(false).starts_with("1 buttons: 0 work, 0 change the view, 1 are wrong"));
}

/// The wrong ones by cause, the most frequent first: how many, which buttons,
/// and one of them whole.
fn by_cause(wrong: &[String]) -> String {
    let mut causes: BTreeMap<&str, Vec<(&str, &str)>> = BTreeMap::new();
    for line in wrong {
        let mut parts = line.splitn(3, ": ");
        let (_, button) = (parts.next(), parts.next().unwrap_or(line));
        let cause = parts.next().unwrap_or_default();
        let cause = cause.split(DETAIL).next().unwrap_or_default();
        causes.entry(cause).or_default().push((button, line));
    }
    let mut causes: Vec<_> = causes.into_iter().collect();
    causes.sort_by_key(|(_, all)| std::cmp::Reverse(all.len()));
    let told = causes.iter().map(|(cause, all)| {
        let mut buttons: Vec<_> = all.iter().map(|(button, _)| *button).collect();
        buttons.sort_unstable();
        buttons.dedup();
        let one: String = all[0].1.chars().take(600).collect();
        let buttons = buttons.join(" | ");
        format!(
            "{} times: {cause}\n    e.g. {one}\n    {buttons}",
            all.len()
        )
    });
    let told: Vec<_> = told.collect();
    format!("{} causes\n{}", told.len(), told.join("\n"))
}

#[test]
fn the_wrong_ones_are_told_by_cause() {
    let told = by_cause(&[
        "Text: Home › Bold: undo fails — 3 lines".into(),
        "Table: Insert › Link: another".into(),
        "Object: Home › Italic: undo fails — 12 lines".into(),
    ]);
    assert_eq!(
        told,
        "2 causes\n2 times: undo fails\n    e.g. Text: Home › Bold: undo fails — 3 lines\n    \
         Home › Bold | Home › Italic\n1 times: another\n    \
         e.g. Table: Insert › Link: another\n    Insert › Link"
    );
}

/// In a process of its own, as a panic in a window ends it. Another one goes
/// on after the button that did it.
fn press_all(kind: &str) {
    let begun = Instant::now();
    let (mut wrong, mut others) = (Vec::new(), Vec::new());
    let done = press_in_a_process(kind, "", &mut wrong, &mut others);
    // Those that had nothing to do get another chance.
    let buttons = by_button(&others, &wrong);
    let grey = |(name, why): (&String, &String)| (why == "grey").then(|| name.clone());
    let dead = buttons[&Found::Dead].keys().cloned();
    let again: Vec<_> = dead
        .chain(buttons[&Found::NotPressed].iter().filter_map(grey))
        .collect();
    let done = match again.is_empty() {
        true => done,
        false => done + press_in_a_process(kind, &again.join("\n"), &mut wrong, &mut others),
    };
    let buttons = by_button(&others, &wrong);
    let the_kind = KINDS.iter().find(|(_, name)| *name == kind);
    let the_kind = the_kind.expect("one of the kinds").0;
    let seconds = begun.elapsed().as_secs();
    let mut told = format!(
        "{kind}: {}\n{kind}, tabs that are always there: {}\n{kind}, tabs of a selection: {}\n\
         {done} presses in {seconds} s",
        counted(&buttons, |_| true),
        counted(&buttons, |name| !first::of_a_selection(name)),
        counted(&buttons, first::of_a_selection),
    );
    for (tab, ..) in first::tabs(the_kind) {
        let own = |name: &str| first::tab_of(name) == *tab;
        let _ = write!(told, "\n  {tab}: {}", counted(&buttons, own));
        let there = buttons.values().flat_map(BTreeMap::keys).any(|n| own(n));
        if !there && std::env::var_os("NEXIS_WALK").is_none() {
            wrong.push(format!("Nothing: {tab}: the tab does not come"));
        }
    }
    println!("{told}");
    let names = |found: Found| {
        let lines = buttons[&found]
            .iter()
            .map(|(name, why)| match why.as_str() {
                "" => name.clone(),
                why => format!("{name}: {why}"),
            });
        lines.collect::<Vec<_>>().join("\n")
    };
    let list = format!(
        "{told}\n\nDID NOTHING\n{}\n\nWRONG, {}\n\nCHANGE THE VIEW\n{}\n\nNOT PRESSED\n{}\n\n\
         WORK\n{}\n\nEACH\n{}\n\n{}\n",
        names(Found::Dead),
        by_cause(&wrong),
        names(Found::View),
        names(Found::NotPressed),
        names(Found::Works),
        wrong.join("\n"),
        others.join("\n")
    );
    println!("did nothing:\n{}", names(Found::Dead));
    let _ = std::fs::write(
        std::env::temp_dir().join(format!("nexis-walk-{kind}.txt")),
        list,
    );
    assert!(done > 100, "only {done} buttons were found");
    assert!(
        wrong.is_empty(),
        "{} presses of {done}, {}",
        wrong.len(),
        by_cause(&wrong)
    );
}

/// Presses every button, or those `again`, in a process that is begun anew
/// after each end that was not wanted.
fn press_in_a_process(
    kind: &str,
    again: &str,
    wrong: &mut Vec<String>,
    others: &mut Vec<String>,
) -> usize {
    let mut from = 0;
    loop {
        let program = std::env::current_exe().expect("this program");
        let out = std::process::Command::new(program)
            .args(["--exact", "walk::in_a_process_of_its_own"])
            .args(["--ignored", "--nocapture", "--test-threads=1"])
            .env("NEXIS_WALK_KIND", kind)
            .env("NEXIS_WALK_FROM", from.to_string())
            .env("NEXIS_WALK_AGAIN", again)
            .env("NEXIS_CLIPBOARD", "own")
            .output()
            .expect("it starts");
        let text = String::from_utf8_lossy(&out.stdout);
        let (mut step, mut panic, mut done) = (None, String::new(), None);
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix(STEP) {
                step = rest.split_once(' ');
            } else if let Some(rest) = line.strip_prefix(WRONG) {
                wrong.push(rest.to_owned());
            } else if [RIGHT, OPENED, VIEW, QUIET, SKIP]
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
            return done;
        }
        let errors = String::from_utf8_lossy(&out.stderr);
        let Some((number, name)) = step else {
            panic!("it did not begin ({}): {panic}\n{errors}", out.status);
        };
        wrong.push(format!(
            "{name}: ENDS THE PROGRAM, {panic}{DETAIL}{}",
            out.status
        ));
        from = number.parse().expect("a number");
        assert!(
            wrong.len() < 1000,
            "too much is wrong:\n{}",
            wrong.join("\n")
        );
    }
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
    hidden(async move |parts, window, cx| {
        let again = std::env::var("NEXIS_WALK_AGAIN").unwrap_or_default();
        let again: Vec<_> = again.lines().map(str::to_owned).collect();
        if again.is_empty() {
            walk(kind, from, parts, window, under, cx).await;
        } else {
            walk_again(kind, from, &again, parts, window, under, cx).await;
        }
    });
}

/// Runs the program with a window nobody sees, until `run` ends.
fn hidden(run: impl AsyncFnOnce(Parts, AnyWindowHandle, &mut AsyncApp) + 'static) {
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
                run(parts, window.into(), cx).await;
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
}
