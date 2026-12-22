//! The tab for the open header or footer, and the buttons of the Insert tab
//! that go with it.

use super::Shell;
use super::ribbon::{Button, Choices, Entry, Field, Group, Small};
use super::word::{end_try, try_out};
use crate::actions::{
    HeaderCommand as H, HeaderState, NUMBER_FORMATS, NUMBER_LOOKS, NumberPlace, Numbering,
    ParaAlign, WordCommand as C, WordState,
};
use crate::units::show_length;

/// Distances offered, in twips: 0.5 to 3 cm.
const DISTANCES: [i32; 6] = [284, 567, 709, 851, 1134, 1701];

const ALIGNS: [(ParaAlign, &str, &str); 3] = [
    (ParaAlign::Left, "Left", "align-left"),
    (ParaAlign::Center, "Centre", "align-center"),
    (ParaAlign::Right, "Right", "align-right"),
];

fn length(twips: i32) -> String {
    show_length(f64::from(twips) / 20.0)
}

fn button(id: &'static str, icon: &'static str, name: &'static str, command: H) -> Button {
    Button::new(id, icon, name).does(C::HeaderFooter(command))
}

/// For the Pages group of the Insert tab.
pub(super) fn blank_page() -> Button {
    button("blank-page", "file-text", "Blank Page", H::BlankPage)
        .letters("NP")
        .help("Put an empty page here. What follows starts on the page after it.")
}

/// The Header & Footer group of the Insert tab.
pub(super) fn insert_group(s: &WordState) -> Group {
    let numbered = s.numbered;
    Group::new("header-footer", "Header & Footer", "header-footer")
        .item(
            Button::new("header", "panel-top", "Header")
                .big()
                .letters("H")
                .help("Write what stands at the top of every page. A double click there does the same.")
                .does(C::Header),
        )
        .item(
            Button::new("footer", "panel-bottom", "Footer")
                .big()
                .letters("O")
                .help("Write what stands at the bottom of every page. A double click there does the same.")
                .does(C::Footer),
        )
        .item(
            Button::new("page-number", "hash", "Page Number")
                .big()
                .letters("NU")
                .help("Number the pages. They stay right by themselves.")
                .drop(move |_, _| numbers(numbered)),
        )
        .item(
            Button::new("number-format", "list-ordered", "Number Format")
                .letters("NF")
                .help("How page numbers are written in this section, and the number of its first page.")
                .drop(|shell, _| number_formats(shell.word_ribbon.state.numbering)),
        )
}

fn number_formats(now: Numbering) -> Choices {
    let does = |h| C::HeaderFooter(h);
    let looks = NUMBER_FORMATS.iter().enumerate().map(move |(i, name)| {
        let does = does(H::Format(i));
        let on = now.format == Some(i);
        Entry::new(*name).on(on).does(does).tries(try_out(does))
    });
    let first = [
        Entry::line(),
        Entry::heading("First page of this section"),
        Entry::new("After the section before")
            .on(now.from.is_none())
            .does(does(H::NumberFrom(None))),
        Entry::new("Number 1")
            .on(now.from == Some(1))
            .does(does(H::NumberFrom(Some(1)))),
        Entry::new("Another number…").does(does(H::AskNumberFrom)),
    ];
    Choices::new(looks.chain(first)).leave(end_try())
}

/// Every place and look, shown on the page while the mouse is on it.
fn numbers(numbered: bool) -> Choices {
    let place = |footer, look| {
        ALIGNS.map(move |(align, name, icon)| {
            let does = C::HeaderFooter(H::Number(NumberPlace {
                footer,
                align,
                look,
            }));
            let label = format!("{name}: {}", NUMBER_LOOKS[look]);
            Entry::new(label).icon(icon).does(does).tries(try_out(does))
        })
    };
    let part = |name: &'static str, footer| {
        std::iter::once(Entry::heading(name))
            .chain([0, 3].into_iter().flat_map(move |look| place(footer, look)))
    };
    let rest = [
        Entry::line(),
        Entry::new("Here in the text")
            .help("The number of the page, at the caret.")
            .does(C::PageNumber),
        Entry::new("Number of pages, here")
            .help("How many pages the document has, at the caret.")
            .does(C::PageCount),
        Entry::new("Remove page numbers")
            .enabled(numbered)
            .does(C::HeaderFooter(H::RemoveNumbers)),
    ];
    let list = part("Bottom of the page", true).chain(part("Top of the page", false));
    Choices::new(list.chain(rest)).leave(end_try())
}

impl Shell {
    pub(super) fn word_header_groups(&self) -> Vec<Group> {
        let s = self.word_ribbon.state;
        let Some(h) = s.header else {
            return Vec::new();
        };
        vec![insert_group(&s), go(h), options(h), position(h), close()]
    }
}

fn go(h: HeaderState) -> Group {
    let (id, icon, name, help) = match h.footer {
        true => (
            "to-header",
            "panel-top",
            "Go to Header",
            "The header of this page.",
        ),
        false => (
            "to-footer",
            "panel-bottom",
            "Go to Footer",
            "The footer of this page.",
        ),
    };
    let link = button(
        "link-header",
        "link",
        "Same as Previous",
        H::Link(h.linked != Some(true)),
    )
    .letters("K")
    .on(h.linked == Some(true))
    .enabled(h.linked.is_some())
    .help(match h.linked {
        Some(_) => "The section shows what the one before it has. Turned off, it gets a copy of its own to change.",
        None => "Only for the second section of a document and those after it.",
    });
    Group::new("header-go", "Go To", "arrow-right")
        .item(
            button(id, icon, name, H::Footer(!h.footer))
                .big()
                .letters("GO")
                .help(help),
        )
        .items([
            button("header-before", "chevron-up", "Previous", H::Next(false))
                .letters("R")
                .enabled(h.beside[0])
                .help("The header or footer before this one that differs from it."),
            button("header-after", "chevron-down", "Next", H::Next(true))
                .letters("X")
                .enabled(h.beside[1])
                .help("The next header or footer that differs from this one."),
            link,
        ])
}

fn options(h: HeaderState) -> Group {
    Group::new("header-options", "Different Pages", "copy").items([
        button(
            "header-first",
            "file-text",
            "First Page Differs",
            H::FirstPage(!h.first_page),
        )
        .letters("A")
        .on(h.first_page)
        .help("The first page of the section has a header and footer of its own, or none."),
        button(
            "header-even",
            "book-text",
            "Even and Odd Differ",
            H::EvenAndOdd(!h.even_and_odd),
        )
        .letters("V")
        .on(h.even_and_odd)
        .help("Left and right pages of a book have their own headers and footers."),
    ])
}

fn position(h: HeaderState) -> Group {
    let field = |id, label: &'static str, letters, help: &'static str, footer: bool| {
        let now = h.distance[usize::from(footer)];
        Small::from(
            Field::new(id, label, length(now), 90.)
                .letters(letters)
                .help(help)
                .drop(move |_, _| {
                    let list = DISTANCES.map(|distance| {
                        let does = C::HeaderFooter(H::Distance { footer, distance });
                        Entry::new(length(distance))
                            .on((now - distance).abs() < 20)
                            .does(does)
                            .tries(try_out(does))
                    });
                    Choices::new(list).leave(end_try())
                }),
        )
    };
    let name =
        |id, icon, label, footer| -> Small { button(id, icon, label, H::Footer(footer)).into() };
    Group::new("header-place", "From the Edge", "space-before").rows([
        vec![
            name("header-top", "panel-top", "Header", false),
            field(
                "header-distance",
                "Header",
                "T",
                "How far the header is from the top of the paper.",
                false,
            ),
        ],
        vec![
            name("footer-bottom", "panel-bottom", "Footer", true),
            field(
                "footer-distance",
                "Footer",
                "B",
                "How far the footer is from the bottom of the paper.",
                true,
            ),
        ],
    ])
}

fn close() -> Group {
    Group::new("header-close", "Close", "check").item(
        Button::new("close-header", "check", "Back to Text")
            .big()
            .keys("Esc")
            .letters("C")
            .help("Go on with the text of the page. A double click on it does the same.")
            .does(C::CloseHeader),
    )
}
