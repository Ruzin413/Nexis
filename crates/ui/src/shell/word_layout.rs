//! The Layout tab: paper, margins, columns, breaks, and the space around
//! paragraphs.

use super::Shell;
use super::ribbon::{Button, Choices, Entry, Field, Group, Small};
use super::word::{end_try, try_out};
use crate::actions::{
    ColumnKind, LayoutCommand as L, LayoutDialog, LineCount, ParaSpace, SectionBreak,
    WordCommand as C, WordState,
};
use crate::units::{Unit, show_length};

/// Name, width and height in twips.
const PAPERS: [(&str, (i32, i32)); 9] = [
    ("A4", (11906, 16838)),
    ("Letter", (12240, 15840)),
    ("Legal", (12240, 20160)),
    ("A3", (16838, 23811)),
    ("A5", (8391, 11906)),
    ("A6", (5953, 8391)),
    ("B5", (9979, 14175)),
    ("Executive", (10440, 15120)),
    ("Tabloid", (15840, 24480)),
];
/// Name and the top, bottom, left and right margins in twips.
const MARGINS: [(&str, [i32; 4]); 4] = [
    ("Normal", [1440, 1440, 1440, 1440]),
    ("Narrow", [720, 720, 720, 720]),
    ("Moderate", [1440, 1440, 1080, 1080]),
    ("Wide", [1440, 1440, 2880, 2880]),
];
/// Indents offered, in twips: 0 to 4 cm.
const INDENTS: [i32; 7] = [0, 284, 567, 851, 1134, 1701, 2268];
/// Spaces offered, in twips.
const SPACES: [i32; 7] = [0, 60, 120, 160, 240, 360, 480];

/// Sides may differ a little after they were read from a file.
fn near(a: i32, b: i32) -> bool {
    (a - b).abs() < 20
}

fn length(twips: i32) -> String {
    show_length(f64::from(twips) / 20.0)
}

/// An entry that shows on the page what it does while the mouse is on it.
fn live(entry: Entry, command: L) -> Entry {
    let command = C::Layout(command);
    entry.does(command).tries(try_out(command))
}

fn dialog(which: LayoutDialog) -> C {
    C::Layout(L::Dialog(which))
}

impl Shell {
    pub(super) fn word_layout_groups(&self) -> Vec<Group> {
        let s = self.word_ribbon.state;
        let whole = self.word_ribbon.whole;
        let mut out = vec![setup(s, whole), flow(s, whole)];
        if s.layout.sections {
            out.push(scope(whole));
        }
        out.push(paragraph(s));
        out.push(super::word_objects::arrange_group(s.object));
        out
    }
}

fn setup(s: WordState, whole: bool) -> Group {
    Group::new("page-setup", "Page Setup", "page-size")
        .item(
            Button::new("margins", "page-margins", "Margins")
                .big()
                .letters("M")
                .help("The empty border around the text of each page.")
                .drop(move |_, _| margins(s, whole)),
        )
        .item(
            Button::new("orientation", "page-orientation", "Orientation")
                .big()
                .letters("O")
                .help("Turn the pages upright or lying.")
                .drop(move |_, _| {
                    let entry = |name, icon, on| {
                        let entry = Entry::new(name).icon(icon).on(s.landscape == on);
                        live(entry, L::Landscape { on, whole })
                    };
                    Choices::new([
                        entry("Portrait", "file-text", false),
                        entry("Landscape", "rectangle-horizontal", true),
                    ])
                    .leave(end_try())
                }),
        )
        .item(
            Button::new("paper", "page-size", "Size")
                .big()
                .letters("SZ")
                .help("The size of the paper.")
                .drop(move |_, _| papers(s, whole)),
        )
        .item(
            Button::new("columns", "columns-2", "Columns")
                .big()
                .letters("J")
                .help("Put the text into columns: that of the section, or only what is selected.")
                .drop(move |_, _| columns(s, whole)),
        )
        .more(
            "Margins, paper, and where headers and sections begin.",
            dialog(LayoutDialog::Page(0)),
        )
}

fn margins(s: WordState, whole: bool) -> Choices {
    let list = MARGINS.map(|(name, sides)| {
        let help = match sides {
            [top, _, left, _] if top == left => format!("{} on all sides", length(top)),
            [top, _, left, _] => format!(
                "{} above and below, {} at the sides",
                length(top),
                length(left)
            ),
        };
        let on = sides.iter().zip(&s.margins).all(|(a, b)| near(*a, *b));
        live(
            Entry::new(name).help(help).on(on),
            L::Margins { sides, whole },
        )
    });
    let own = Entry::new("Your own margins...")
        .on(!MARGINS
            .iter()
            .any(|(_, m)| m.iter().zip(&s.margins).all(|(a, b)| near(*a, *b))))
        .does(dialog(LayoutDialog::Page(0)));
    Choices::new(list.into_iter().chain([Entry::line(), own])).leave(end_try())
}

fn papers(s: WordState, whole: bool) -> Choices {
    let is = |size: (i32, i32)| near(size.0, s.paper.0) && near(size.1, s.paper.1);
    let list = PAPERS.map(|(name, size)| {
        let help = format!("{} \u{d7} {}", length(size.0), length(size.1));
        live(
            Entry::new(name).help(help).on(is(size)),
            L::Paper { size, whole },
        )
    });
    let own = Entry::new("Your own size...")
        .on(!PAPERS.iter().any(|p| is(p.1)))
        .does(dialog(LayoutDialog::Page(1)));
    Choices::new(list.into_iter().chain([Entry::line(), own])).leave(end_try())
}

fn columns(s: WordState, whole: bool) -> Choices {
    use ColumnKind as K;
    let list = [
        ("One", "columns-1", K::One, "No columns"),
        ("Two", "columns-2", K::Two, "Two of the same width"),
        ("Three", "columns-3", K::Three, "Three of the same width"),
        ("Left", "columns-left", K::Left, "Two, the left one narrow"),
        (
            "Right",
            "columns-right",
            K::Right,
            "Two, the right one narrow",
        ),
    ]
    .map(|(name, icon, kind, help)| {
        let entry = Entry::new(name)
            .icon(icon)
            .help(help)
            .on(s.layout.columns == Some(kind));
        live(entry, L::Columns { kind, whole })
    });
    let own = Entry::new("Your own columns...")
        .help("Up to 45, each with its width, and a line between them.")
        .on(s.layout.columns.is_none())
        .does(dialog(LayoutDialog::Columns));
    Choices::new(list.into_iter().chain([Entry::line(), own])).leave(end_try())
}

fn breaks() -> Choices {
    let entry = |name: &'static str, help: &'static str, command: C| {
        Entry::new(name).help(help).does(command)
    };
    let section = |name, help, start| entry(name, help, C::Layout(L::Section(start)));
    Choices::new([
        Entry::heading("In the text"),
        entry("Page", "Go on at the top of the next page.", C::PageBreak).keys("Ctrl+Enter"),
        entry(
            "Column",
            "Go on at the top of the next column.",
            C::Layout(L::ColumnBreak),
        )
        .keys("Ctrl+Shift+Enter"),
        entry(
            "Below pictures",
            "Go on below the pictures and shapes beside the text.",
            C::Layout(L::WrapBreak),
        ),
        Entry::heading("New section, with its own page setup"),
        section(
            "Next page",
            "The section starts on the next page.",
            SectionBreak::NextPage,
        ),
        section(
            "Same page",
            "The section goes on where this one ends.",
            SectionBreak::Continuous,
        ),
        section(
            "Even page",
            "The section starts on the next page with an even number.",
            SectionBreak::EvenPage,
        ),
        section(
            "Odd page",
            "The section starts on the next page with an odd number.",
            SectionBreak::OddPage,
        ),
    ])
}

fn line_numbers(s: WordState, whole: bool) -> Choices {
    let entry = |name: &'static str, count| {
        live(
            Entry::new(name).on(s.layout.lines == count && !s.layout.own_lines),
            L::LineNumbers { count, whole },
        )
    };
    Choices::new([
        entry("None", None),
        entry("From the first page to the last", Some(LineCount::GoesOn)),
        entry("New on every page", Some(LineCount::EveryPage)),
        entry("New in every section", Some(LineCount::EverySection)),
        Entry::line(),
        Entry::new("Not beside this paragraph")
            .on(s.layout.lines_left_out)
            .enabled(s.layout.lines.is_some())
            .does(C::Layout(L::LeaveOutLineNumbers(!s.layout.lines_left_out))),
        Entry::new("Your own line numbers...")
            .help("The first number, every how many lines, and how far from the text.")
            .on(s.layout.own_lines)
            .does(dialog(LayoutDialog::LineNumbers)),
    ])
    .leave(end_try())
}

fn hyphenation(s: WordState) -> Choices {
    Choices::new([
        live(
            Entry::new("None")
                .help("Words are divided only where you put a hyphen.")
                .on(!s.layout.hyphens),
            L::Hyphenate(false),
        ),
        live(
            Entry::new("Automatic")
                .help("Long words are divided at the ends of lines.")
                .on(s.layout.hyphens),
            L::Hyphenate(true),
        ),
        Entry::line(),
        Entry::new("Divide the word here")
            .help("A hyphen that is seen only when the line ends there.")
            .keys("Ctrl+-")
            .does(C::Layout(L::SoftHyphen)),
        Entry::new("Your own rules...").does(dialog(LayoutDialog::Hyphenation)),
    ])
    .leave(end_try())
}

fn flow(s: WordState, whole: bool) -> Group {
    Group::new("text-flow", "Text Flow", "page-breaks").items([
        Button::new("breaks", "page-breaks", "Breaks")
            .letters("B")
            .help("End the page, the column or the section here.")
            .drop(|_, _| breaks()),
        Button::new("line-numbers", "line-numbers", "Line Numbers")
            .letters("LN")
            .help("Numbers in the margin beside the lines.")
            .on(s.layout.lines.is_some())
            .drop(move |_, _| line_numbers(s, whole)),
        Button::new("hyphenation", "hyphenation", "Hyphenation")
            .letters("H")
            .help("Divide long words at the ends of lines, in English and in Devanagari.")
            .on(s.layout.hyphens)
            .drop(move |_, _| hyphenation(s)),
    ])
}

/// Which pages the buttons beside it are for, in a document with sections.
fn scope(whole: bool) -> Group {
    let button = |id, label, help, to: bool| {
        let icon = if whole == to { "check" } else { "file-text" };
        Button::new(id, icon, label)
            .help(help)
            .on(whole == to)
            .does(super::ribbon::Act::run(move |shell, _, cx| {
                shell.word_ribbon.whole = to;
                cx.notify();
            }))
    };
    Group::new("setup-scope", "Page Setup For", "file-text").items([
        button(
            "to-section",
            "This Section",
            "Page setup changes only the section the caret is in.",
            false,
        ),
        button(
            "to-document",
            "Whole Document",
            "Page setup changes every section.",
            true,
        ),
    ])
}

type Side = fn(i32) -> ParaSpace;

fn paragraph(s: WordState) -> Group {
    let space = s.layout.space;
    let field = |id,
                 label: &'static str,
                 letters: &'static str,
                 help: &'static str,
                 now: Option<i32>,
                 points,
                 side: Side| {
        let show = move |twips: i32| match points {
            true => Unit::Point.show(f64::from(twips) / 20.0),
            false => length(twips),
        };
        let value = match now {
            Some(n) => format!("{label}: {}", show(n)),
            None => format!("{label}:"),
        };
        let offered = if points { SPACES } else { INDENTS };
        let own = Entry::new("Another...").does(dialog(LayoutDialog::Paragraph));
        Small::from(
            Field::new(id, label, value, 116.)
                .letters(letters)
                .help(help)
                .drop(move |_, _| {
                    let list = offered.map(|twips| {
                        let on = now.is_some_and(|n| near(n, twips));
                        live(Entry::new(show(twips)).on(on), L::Space(side(twips)))
                    });
                    Choices::new(list.into_iter().chain([Entry::line(), own.clone()]))
                        .leave(end_try())
                }),
        )
    };
    let name = |id, icon, label| -> Small {
        Button::new(id, icon, label)
            .help("Indents and spacing of the selected paragraphs.")
            .does(dialog(LayoutDialog::Paragraph))
            .into()
    };
    Group::new("layout-paragraph", "Paragraph", "indent-more")
        .rows([
            vec![
                name("indents", "indent-more", "Indent"),
                field(
                    "indent-left",
                    "Left",
                    "IL",
                    "How far the paragraph is moved in from the left margin.",
                    space.left,
                    false,
                    |twips| ParaSpace {
                        left: Some(twips),
                        ..ParaSpace::default()
                    },
                ),
                field(
                    "indent-right",
                    "Right",
                    "IR",
                    "How far the paragraph is moved in from the right margin.",
                    space.right,
                    false,
                    |twips| ParaSpace {
                        right: Some(twips),
                        ..ParaSpace::default()
                    },
                ),
            ],
            vec![
                name("spaces", "space-after", "Spacing"),
                field(
                    "space-before",
                    "Before",
                    "SB",
                    "Empty space above the paragraph.",
                    space.before,
                    true,
                    |twips| ParaSpace {
                        before: Some(twips),
                        ..ParaSpace::default()
                    },
                ),
                field(
                    "space-after",
                    "After",
                    "SA",
                    "Empty space below the paragraph.",
                    space.after,
                    true,
                    |twips| ParaSpace {
                        after: Some(twips),
                        ..ParaSpace::default()
                    },
                ),
            ],
        ])
        .more(
            "Indents, spacing, and what stays together on a page.",
            dialog(LayoutDialog::Paragraph),
        )
}
