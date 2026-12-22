//! The dialogs of the Layout tab. What is typed shows on the page at once;
//! Cancel takes it back.

use std::rc::Rc;

use ed_editor::rich::{DocEditor, SetupScope};
use ed_model::doc::{
    Align, Column, Columns, Hyphenation, LineNumbers, LineRestart, LineSpacing, PageSetup,
    ParaProp, SectionStart,
};
use ed_ui::dialog::{Dialog, Form, Input, Row};
use ed_ui::units::show_length;
use gpui::{App, Context, SharedString, WeakEntity, Window};

use super::layout::GAP;
use super::{AppShaper, DocumentView};

type Editor = DocEditor<AppShaper>;
/// An edit. `false`: it cannot be made.
pub(super) type Change = Box<dyn FnOnce(&mut Editor) -> bool>;
type Read = Rc<dyn Fn(&Form) -> Result<Change, SharedString>>;
type Follow = Rc<dyn Fn(&mut Form, &str, &mut Context<Form>)>;

/// A dialog that edits the document.
pub(super) struct Ask {
    dialog: Dialog,
    read: Read,
    /// Brings the other fields into line with the one that was changed.
    follow: Follow,
    /// Said when the edit cannot be made.
    sorry: &'static str,
}

impl Ask {
    pub(super) fn new(
        dialog: Dialog,
        sorry: &'static str,
        read: impl Fn(&Form) -> Result<Change, SharedString> + 'static,
    ) -> Self {
        Ask {
            dialog,
            read: Rc::new(read),
            follow: Rc::new(|_, _, _| {}),
            sorry,
        }
    }

    pub(super) fn follow(
        mut self,
        f: impl Fn(&mut Form, &str, &mut Context<Form>) + 'static,
    ) -> Self {
        self.follow = Rc::new(f);
        self
    }

    pub(super) fn open(self, view: WeakEntity<DocumentView>, window: &mut Window, cx: &mut App) {
        let Ask {
            dialog,
            read,
            follow,
            sorry,
        } = self;
        let (shown, taken) = (view.clone(), view.clone());
        let show = read.clone();
        dialog
            .on_change(move |form, id, window, cx| {
                follow(form, id, cx);
                form.set_error(None, cx);
                let Ok(change) = show(form) else { return };
                let _ = shown.update(cx, |v, cx| {
                    v.try_edit(window, cx, |e| {
                        change(e);
                    })
                });
            })
            .on_ok(move |form, window, cx| {
                let change = read(form)?;
                let mut done = false;
                let _ = view.update(cx, |v, cx| {
                    v.word_edit(window, cx, |e| done = change(e));
                });
                match done {
                    true => Ok(()),
                    false => Err(sorry.into()),
                }
            })
            .on_cancel(move |_, window, cx| {
                let _ = taken.update(cx, |v, cx| v.try_command(None, window, cx));
            })
            .open(window, cx);
    }
}

fn points(twips: i32) -> f64 {
    f64::from(twips) / 20.0
}

/// A length of the form in twips.
fn twips(form: &Form, id: &str) -> Option<i32> {
    form.number(id).map(|p| (p * 20.0).round() as i32)
}

fn length(form: &Form, id: &str) -> Result<i32, SharedString> {
    twips(form, id).ok_or_else(|| "Fill in every length.".into())
}

const NO_ROOM: &str = "This leaves no room for the text. Make the margins smaller.";
/// 22 inches, the largest page there is, in points.
const MOST: f64 = 1584.0;

/// Which pages: asked only in a document with sections.
fn scope_row(id: &'static str, there: bool, section: &'static str) -> Option<Row> {
    let input = Input::choice(id, [section, "Whole document"], 0);
    there.then(|| Row::new("For", input))
}

fn scope(form: &Form, id: &str) -> SetupScope {
    match form.chosen(id) {
        Some(1) => SetupScope::WholeDocument,
        _ => SetupScope::ThisSection,
    }
}

// ---- Page setup ----

/// Name, width and height in twips.
const PAPERS: [(&str, i32, i32); 9] = [
    ("A4", 11906, 16838),
    ("Letter", 12240, 15840),
    ("Legal", 12240, 20160),
    ("A3", 16838, 23811),
    ("A5", 8391, 11906),
    ("A6", 5953, 8391),
    ("B5", 9979, 14175),
    ("Executive", 10440, 15120),
    ("Tabloid", 15840, 24480),
];

fn paper(width: i32, height: i32) -> usize {
    let near = |a: i32, b: i32| (a - b).abs() < 20;
    let (w, h) = (width.min(height), width.max(height));
    let found = PAPERS.iter().position(|p| near(p.1, w) && near(p.2, h));
    found.unwrap_or(PAPERS.len())
}

const STARTS: [(&str, SectionStart); 5] = [
    ("On the next page", SectionStart::NextPage),
    ("On the same page", SectionStart::Continuous),
    ("In the next column", SectionStart::NextColumn),
    ("On an even page", SectionStart::EvenPage),
    ("On an odd page", SectionStart::OddPage),
];

const FOR: [&str; 3] = ["for0", "for1", "for2"];

pub(super) fn page(e: &Editor, first: usize) -> Ask {
    let p = e.page_setup();
    let sections = e.has_sections();
    let side = |id, value: i32| Input::length(id, points(value)).range(0.0, MOST);
    // A negative margin lets a tall header run into the text.
    let edge = |id, value: i32| Input::length(id, points(value)).range(-MOST, MOST);
    let of = |i: usize| scope_row(FOR[i], sections, "This section");
    let margins = [
        Row::new("Top", edge("top", p.top)),
        Row::new("Bottom", edge("bottom", p.bottom)),
        Row::new("Left", side("left", p.left)),
        Row::new("Right", side("right", p.right)),
        Row::new("For binding", side("gutter", p.gutter)),
        Row::new(
            "Pages",
            Input::choice(
                "turned",
                ["Portrait", "Landscape"],
                usize::from(p.width > p.height),
            ),
        ),
    ];
    let names = PAPERS.iter().map(|p| p.0).chain(["Your own"]);
    let size = |id, value: i32| Input::length(id, points(value)).range(36.0, MOST);
    let paper_rows = [
        Row::new(
            "Paper",
            Input::pick("paper", names, paper(p.width, p.height)),
        ),
        Row::new("Width", size("width", p.width)),
        Row::new("Height", size("height", p.height)),
    ];
    let start = STARTS.iter().position(|s| s.1 == p.start);
    let headers = [
        Row::new(
            "Section starts",
            Input::pick("start", STARTS.map(|s| s.0), start),
        )
        .when(move |_| sections),
        Row::new("Header", side("header", p.header)),
        Row::new("Footer", side("footer", p.footer)),
        Row::note("How far they are from the edge of the paper."),
        Row::wide(Input::check(
            "first",
            "Another header and footer on the first page",
            p.first_page,
        )),
        Row::wide(Input::check(
            "even",
            "Others on even pages than on odd ones",
            p.even_and_odd,
        )),
    ];
    let dialog = Dialog::new("Page Setup")
        .page("Margins", margins.into_iter().chain(of(0)))
        .page("Paper", paper_rows.into_iter().chain(of(1)))
        .page("Headers and Section", headers.into_iter().chain(of(2)))
        .first_page(first);
    Ask::new(dialog, NO_ROOM, move |form| {
        let new = PageSetup {
            width: length(form, "width")?,
            height: length(form, "height")?,
            top: length(form, "top")?,
            bottom: length(form, "bottom")?,
            left: length(form, "left")?,
            right: length(form, "right")?,
            gutter: length(form, "gutter")?,
            header: length(form, "header")?,
            footer: length(form, "footer")?,
            first_page: form.is_on("first"),
            even_and_odd: form.is_on("even"),
            start: form.chosen("start").map_or(p.start, |i| STARTS[i].1),
            ..p
        };
        let scope = scope(form, FOR[0]);
        Ok(Box::new(move |e| {
            e.change_page_setup(scope, |old| PageSetup {
                width: new.width,
                height: new.height,
                landscape: new.width > new.height,
                top: new.top,
                bottom: new.bottom,
                left: new.left,
                right: new.right,
                gutter: new.gutter,
                header: new.header,
                footer: new.footer,
                first_page: new.first_page,
                even_and_odd: new.even_and_odd,
                // Every section keeps its own start.
                start: match scope {
                    SetupScope::ThisSection => new.start,
                    SetupScope::WholeDocument => old.start,
                },
                ..*old
            })
        }))
    })
    .follow(|form, id, cx| match id {
        "for0" | "for1" | "for2" => {
            let to = form.chosen(id);
            for id in FOR {
                form.set_chosen(id, to, cx);
            }
        }
        "paper" => {
            let Some(p) = form.chosen("paper").and_then(|i| PAPERS.get(i)) else {
                return;
            };
            let lies = form.chosen("turned") == Some(1);
            let (w, h) = if lies { (p.2, p.1) } else { (p.1, p.2) };
            form.set_number("width", Some(points(w)), cx);
            form.set_number("height", Some(points(h)), cx);
        }
        "width" | "height" => {
            if let (Some(w), Some(h)) = (twips(form, "width"), twips(form, "height")) {
                form.set_chosen("paper", Some(paper(w, h)), cx);
                form.set_chosen("turned", Some(usize::from(w > h)), cx);
            }
        }
        // The margins go round with the paper, as on the ribbon.
        "turned" => {
            let lies = form.chosen("turned") == Some(1);
            let old = ["width", "height", "top", "bottom", "left", "right"].map(|i| form.number(i));
            let [w, h, top, bottom, left, right] = old;
            if w.zip(h).is_none_or(|(w, h)| (w > h) == lies) {
                return;
            }
            let sides = match lies {
                true => [right, left, top, bottom],
                false => [left, right, bottom, top],
            };
            form.set_number("width", h, cx);
            form.set_number("height", w, cx);
            for (id, to) in ["top", "bottom", "left", "right"].into_iter().zip(sides) {
                form.set_number(id, to.map(f64::abs), cx);
            }
        }
        _ => {}
    })
}

// ---- Columns ----

/// The fields for columns of different widths; more than these have the same.
const WIDTHS: [&str; 8] = ["w1", "w2", "w3", "w4", "w5", "w6", "w7", "w8"];
const GAPS: [&str; 8] = ["g1", "g2", "g3", "g4", "g5", "g6", "g7", "g8"];

fn count(form: &Form) -> usize {
    form.number("count").map_or(1, |n| n as usize)
}

fn uneven(form: &Form) -> bool {
    !form.is_on("equal") && (2..=WIDTHS.len()).contains(&count(form))
}

pub(super) fn columns(e: &Editor) -> Ask {
    let p = e.page_setup();
    let now = p.columns;
    let room = p.text_width();
    let set = now.layout(room);
    let mut rows = vec![
        Row::new(
            "Columns",
            Input::number("count", f64::from(now.count))
                .range(1.0, 45.0)
                .step(1.0),
        ),
        Row::wide(Input::check(
            "equal",
            "All of the same width",
            now.own().is_none(),
        ))
        .when(|f| count(f) > 1),
        Row::new(
            "Space between",
            Input::length("gap", points(now.gap)).range(0.0, MOST),
        )
        .when(|f| count(f) > 1 && !uneven(f)),
    ];
    for i in 0..WIDTHS.len() {
        let c = set.get(i).copied().unwrap_or_default();
        let width = Input::length(WIDTHS[i], points(c.width)).range(1.0, MOST);
        let gap = Input::length(GAPS[i], points(c.gap))
            .range(0.0, MOST)
            .enabled(move |f| i + 1 < count(f));
        rows.push(
            Row::of(format!("Column {}, space", i + 1), [width, gap])
                .when(move |f| uneven(f) && i < count(f)),
        );
    }
    rows.push(
        Row::wide(Input::check("line", "A line between them", now.separator))
            .when(|f| count(f) > 1),
    );
    let selected = e.selection().anchor != e.selection().head;
    let section = match selected {
        true => "Selected text",
        false => "This section",
    };
    rows.extend(scope_row("for", selected || e.has_sections(), section));
    let dialog = Dialog::new("Columns").rows(rows);
    Ask::new(
        dialog,
        "These columns do not fit beside each other on the page.",
        move |form| {
            let n = count(form);
            let columns = if uneven(form) {
                let mut all = Vec::with_capacity(n);
                for i in 0..n {
                    let gap = if i + 1 < n { length(form, GAPS[i])? } else { 0 };
                    let width = length(form, WIDTHS[i])?;
                    all.push(Column { width, gap });
                }
                let sum: i32 = all.iter().map(|c| c.width + c.gap).sum();
                // Rounding of what is shown is no reason to refuse.
                if sum > room + 20 {
                    return Err(format!(
                        "The columns are {} wide together, but there is room for {}.",
                        show_length(points(sum)),
                        show_length(points(room))
                    )
                    .into());
                }
                Columns::custom(&all).unwrap_or_default()
            } else {
                Columns::equal(n as u8, length(form, "gap")?)
            };
            let fits = i32::from(columns.count).saturating_sub(1) * columns.gap < room;
            if !fits && columns.own().is_none() {
                return Err("The spaces between the columns leave no room for text.".into());
            }
            let columns = Columns {
                separator: n > 1 && form.is_on("line"),
                ..columns
            };
            let scope = scope(form, "for");
            Ok(Box::new(move |e| e.set_columns(scope, columns)))
        },
    )
    .follow(move |form, id, cx| {
        let n = count(form);
        if id == "count" || id == "equal" {
            let gap = twips(form, "gap").filter(|g| *g > 0).unwrap_or(GAP);
            let even = Columns::equal(n.clamp(1, WIDTHS.len()) as u8, gap).layout(room);
            for (i, c) in even.iter().enumerate() {
                form.set_number(WIDTHS[i], Some(points(c.width)), cx);
                form.set_number(GAPS[i], Some(points(c.gap)), cx);
            }
            return;
        }
        // The last column takes what is left, or the one before it if the
        // last was changed.
        let changed = WIDTHS.iter().chain(&GAPS).position(|w| *w == id);
        let Some(changed) = changed.filter(|_| n >= 2) else {
            return;
        };
        let rest = if changed == n - 1 { n - 2 } else { n - 1 };
        let of = |i: usize| {
            let gap = if i + 1 < n {
                twips(form, GAPS[i])
            } else {
                None
            };
            let width = if i == rest {
                None
            } else {
                twips(form, WIDTHS[i])
            };
            gap.unwrap_or(0) + width.unwrap_or(0)
        };
        let left = room - (0..n).map(of).sum::<i32>();
        if left > 0 {
            form.set_number(WIDTHS[rest], Some(points(left)), cx);
        }
    })
}

// ---- Line numbers ----

pub(super) fn line_numbers(e: &Editor) -> Ask {
    let old = e.page_setup().line_numbers;
    let now = old.unwrap_or_default();
    let on = |f: &Form| f.is_on("on");
    let restart = match now.restart {
        LineRestart::Never => 0,
        LineRestart::Page => 1,
        LineRestart::Section => 2,
    };
    let rows = [
        // Whoever opens this wants them.
        Row::wide(Input::check("on", "Numbers beside the lines", true)),
        Row::new(
            "First number",
            Input::number("start", f64::from(now.start))
                .range(1.0, 32767.0)
                .step(1.0)
                .enabled(on),
        ),
        Row::new(
            "Show every",
            Input::number("every", f64::from(now.every))
                .range(1.0, 100.0)
                .step(1.0)
                .enabled(on),
        ),
        Row::new(
            "From the text",
            Input::length("distance", now.distance.map(points))
                .range(0.0, MOST)
                .hint("Automatic")
                .enabled(on),
        ),
        Row::new(
            "Begin again",
            Input::pick(
                "restart",
                ["Never", "On every page", "In every section"],
                restart,
            )
            .enabled(on),
        ),
    ];
    let rows = rows
        .into_iter()
        .chain(scope_row("for", e.has_sections(), "This section"));
    let dialog = Dialog::new("Line Numbers").rows(rows);
    Ask::new(dialog, NO_ROOM, |form| {
        let whole = |id| form.number(id).map_or(1, |n| n.round().max(1.0) as u32);
        let numbers = form.is_on("on").then(|| LineNumbers {
            start: whole("start"),
            every: whole("every"),
            distance: twips(form, "distance"),
            restart: match form.chosen("restart") {
                Some(1) => LineRestart::Page,
                Some(2) => LineRestart::Section,
                _ => LineRestart::Never,
            },
        });
        let scope = scope(form, "for");
        Ok(Box::new(move |e| e.set_line_numbers(scope, numbers)))
    })
}

// ---- Hyphenation ----

pub(super) fn hyphenation(e: &Editor) -> Ask {
    let now = e.hyphenation();
    let limit = (now.limit > 0).then_some(f64::from(now.limit));
    let rows = [
        Row::wide(Input::check(
            "auto",
            "Divide long words at the ends of lines",
            true,
        )),
        Row::wide(Input::check("caps", "Also words in CAPITALS", now.caps)),
        Row::new(
            "Zone",
            Input::length("zone", points(now.zone)).range(1.0, MOST),
        ),
        Row::note("A word is divided only if more room than this would stay empty."),
        Row::new(
            "Lines in a row",
            Input::number("limit", limit)
                .range(1.0, 100.0)
                .step(1.0)
                .hint("Any number"),
        ),
        Row::note("How many lines below each other may end with a hyphen."),
    ];
    let dialog = Dialog::new("Hyphenation").rows(rows);
    Ask::new(dialog, "These rules cannot be used.", |form| {
        let new = Hyphenation {
            auto: form.is_on("auto"),
            caps: form.is_on("caps"),
            zone: length(form, "zone")?,
            limit: form.number("limit").map_or(0, |n| n.round() as u32),
        };
        Ok(Box::new(move |e| e.set_hyphenation(new)))
    })
}

// ---- Paragraph ----

const ALIGNS: [(&str, Align); 4] = [
    ("Left", Align::Left),
    ("Centre", Align::Center),
    ("Right", Align::Right),
    ("Justified", Align::Justify),
];
const SPACINGS: [&str; 6] = [
    "Single",
    "1.5 lines",
    "Double",
    "This many lines",
    "At least",
    "Exactly",
];
/// The first of [`SPACINGS`] with a number of its own.
const LINES: usize = 3;

fn spacing(now: LineSpacing) -> (usize, Option<f64>, Option<f64>) {
    let lines = |n: u32| Some(f64::from(n) / 240.0);
    match now {
        LineSpacing::Auto(240) => (0, lines(240), None),
        LineSpacing::Auto(360) => (1, lines(360), None),
        LineSpacing::Auto(480) => (2, lines(480), None),
        LineSpacing::Auto(n) => (LINES, lines(n), None),
        LineSpacing::AtLeast(t) => (4, None, Some(points(t))),
        LineSpacing::Exact(t) => (5, None, Some(points(t))),
    }
}

fn read_spacing(form: &Form) -> Option<LineSpacing> {
    let height = twips(form, "height").unwrap_or(240).max(1);
    Some(match form.chosen("spacing")? {
        0 => LineSpacing::Auto(240),
        1 => LineSpacing::Auto(360),
        2 => LineSpacing::Auto(480),
        LINES => LineSpacing::Auto((form.number("lines")? * 240.0).round().max(1.0) as u32),
        4 => LineSpacing::AtLeast(height),
        _ => LineSpacing::Exact(height),
    })
}

/// The left indent as the dialog shows it, up to the first line if that hangs
/// out, and how the first line differs: not, moved in or hanging out.
fn shown_indents(left: Option<i32>, first: Option<i32>) -> (Option<i32>, Option<usize>, i32) {
    match first {
        None => (left, None, 0),
        Some(f) if f < 0 => (left.map(|l| l + f), Some(2), -f),
        Some(f) => (left, Some(usize::from(f > 0)), f),
    }
}

/// The paragraph properties that the form changes.
fn paragraph_props(form: &Form, old: &ed_editor::rich::ParaLook) -> Vec<ParaProp> {
    let mut out = Vec::new();
    let align = form.chosen("align").map(|i| ALIGNS[i].1.clone());
    if align.is_some() && align != old.align {
        out.push(ParaProp::Align(align));
    }
    let by = twips(form, "by").unwrap_or(0);
    let first = form.chosen("first").map(|kind| match kind {
        1 => by,
        2 => -by,
        _ => 0,
    });
    let left = twips(form, "left").map(|l| l - first.unwrap_or(0).min(0));
    // What the screen rounds is no change.
    let same = |a: Option<i32>, b: Option<i32>| a.zip(b).is_some_and(|(a, b)| a.abs_diff(b) < 2);
    let mut length = |new: Option<i32>, old: Option<i32>, prop: fn(Option<i32>) -> ParaProp| {
        if new.is_some() && !same(new, old) {
            out.push(prop(new));
        }
    };
    length(left, old.left, ParaProp::IndentLeft);
    length(twips(form, "right"), old.right, ParaProp::IndentRight);
    length(first, old.first, ParaProp::IndentFirst);
    length(twips(form, "before"), old.before, ParaProp::SpaceBefore);
    length(twips(form, "after"), old.after, ParaProp::SpaceAfter);
    let lines = read_spacing(form);
    if lines.is_some() && lines != old.spacing {
        out.push(ParaProp::LineSpacing(lines));
    }
    let mut check = |id: &str, old: Option<bool>, prop: fn(Option<bool>) -> ParaProp| {
        let new = form.check(id);
        if new.is_some() && new != old {
            out.push(prop(new));
        }
    };
    check("contextual", old.contextual, ParaProp::Contextual);
    check("widows", old.widow_control, ParaProp::WidowControl);
    check("next", old.keep_next, ParaProp::KeepNext);
    check("whole", old.keep_lines, ParaProp::KeepLines);
    check("page", old.page_break_before, ParaProp::PageBreakBefore);
    check("numbers", old.no_line_numbers, ParaProp::NoLineNumbers);
    check("hyphens", old.no_hyphens, ParaProp::NoHyphens);
    out
}

pub(super) fn paragraph(e: &Editor) -> Ask {
    let look = e.paragraph_look();
    let align = |a: &Align| ALIGNS.iter().position(|x| x.1 == *a);
    let (left, first, by) = shown_indents(look.left, look.first);
    let (kind, lines, height) = match look.spacing.map(spacing) {
        Some((kind, lines, height)) => (Some(kind), lines, height),
        None => (None, None, None),
    };
    let indent = |id, v: Option<i32>| Input::length(id, v.map(points)).range(-MOST, MOST);
    let space = |id, v: Option<i32>| Input::points(id, v.map(points)).range(0.0, MOST);
    let place = [
        Row::new(
            "Text",
            Input::choice(
                "align",
                ALIGNS.map(|a| a.0),
                look.align.as_ref().and_then(align),
            ),
        ),
        Row::heading("Indent"),
        Row::new("Left", indent("left", left)),
        Row::new("Right", indent("right", look.right)),
        Row::of(
            "First line",
            [
                Input::pick("first", ["As the others", "Moved in", "Hanging out"], first)
                    .width(130.),
                Input::length("by", points(by))
                    .range(0.0, MOST)
                    .enabled(|f| matches!(f.chosen("first"), Some(1 | 2))),
            ],
        ),
        Row::heading("Spacing"),
        Row::new("Before", space("before", look.before)),
        Row::new("After", space("after", look.after)),
        Row::of(
            "Lines",
            [
                Input::pick("spacing", SPACINGS, kind).width(130.),
                Input::number("lines", lines.unwrap_or(1.0))
                    .range(0.06, 132.0)
                    .step(0.05)
                    .enabled(|f| f.chosen("spacing") == Some(LINES)),
            ],
        )
        .when(|f| f.chosen("spacing").is_none_or(|i| i <= LINES)),
        Row::new(
            "Height of a line",
            Input::points("height", height.unwrap_or(12.0)).range(0.05, MOST),
        )
        .when(|f| f.chosen("spacing").is_some_and(|i| i > LINES)),
        Row::wide(Input::check(
            "contextual",
            "No space between paragraphs of the same style",
            look.contextual,
        )),
    ];
    let check = |id, name, on: Option<bool>| Row::wide(Input::check(id, name, on));
    let pages = [
        check(
            "widows",
            "Never leave one line alone on a page",
            look.widow_control,
        ),
        check(
            "next",
            "Stay on the page of the next paragraph",
            look.keep_next,
        ),
        check("whole", "Keep all lines on one page", look.keep_lines),
        check("page", "Begin on a new page", look.page_break_before),
        Row::heading("Exceptions"),
        check("numbers", "No line numbers", look.no_line_numbers),
        check("hyphens", "Do not divide words", look.no_hyphens),
    ];
    let dialog = Dialog::new("Paragraph")
        .page("Indents and Spacing", place)
        .page("Lines and Pages", pages);
    Ask::new(dialog, "This cannot be done here.", move |form| {
        let props = paragraph_props(form, &look);
        Ok(Box::new(move |e| {
            if !props.is_empty() {
                e.set_paragraph(props);
            }
            true
        }))
    })
    .follow(|form, id, cx| match id {
        // The usual amounts, so that choosing the kind is enough.
        "first" if form.number("by").unwrap_or(0.0) == 0.0 => {
            form.set_number("by", Some(36.0), cx);
        }
        _ => {}
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hanging_first_line_is_shown_from_where_it_begins() {
        // As Word shows w:left="720" w:hanging="360": left 18 pt, hanging 18 pt.
        assert_eq!(
            shown_indents(Some(720), Some(-360)),
            (Some(360), Some(2), 360)
        );
        assert_eq!(
            shown_indents(Some(720), Some(284)),
            (Some(720), Some(1), 284)
        );
        assert_eq!(shown_indents(None, None), (None, None, 0));
    }

    #[test]
    fn paper_is_known_lying_and_upright() {
        assert_eq!(PAPERS[paper(11906, 16838)].0, "A4");
        assert_eq!(PAPERS[paper(15840, 12240)].0, "Letter");
        assert_eq!(paper(10000, 10000), PAPERS.len());
    }

    #[test]
    fn line_spacing_is_shown_as_in_word() {
        assert_eq!(spacing(LineSpacing::Auto(276)), (LINES, Some(1.15), None));
        assert_eq!(spacing(LineSpacing::Exact(300)), (5, None, Some(15.0)));
    }
}
