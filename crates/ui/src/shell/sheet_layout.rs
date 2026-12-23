//! The Page Layout tab of a spreadsheet. The groups for paper send
//! `SheetCommand::Page`.

use super::Shell;
use super::ribbon::{Act, Button, Choices, Entry, Field, Group, Small};
use crate::actions::{PageCommand, PageState, SheetCommand, SheetPageView};

/// Name and the left, right, top, bottom, header and footer margins in
/// inches.
const MARGINS: [(&str, &str, [f64; 6]); 3] = [
    (
        "Normal",
        "1.9 cm above and below, 1.8 cm at the sides",
        [0.7, 0.7, 0.75, 0.75, 0.3, 0.3],
    ),
    (
        "Wide",
        "2.5 cm on all sides",
        [1.0, 1.0, 1.0, 1.0, 0.5, 0.5],
    ),
    (
        "Narrow",
        "1.9 cm above and below, 0.6 cm at the sides",
        [0.25, 0.25, 0.75, 0.75, 0.3, 0.3],
    ),
];

/// Number in Windows, name, and width and height in millimetres.
const PAPERS: [(u16, &str, &str); 9] = [
    (9, "A4", "21 \u{d7} 29.7 cm"),
    (11, "A5", "14.8 \u{d7} 21 cm"),
    (8, "A3", "29.7 \u{d7} 42 cm"),
    (1, "Letter", "21.6 \u{d7} 27.9 cm"),
    (5, "Legal", "21.6 \u{d7} 35.6 cm"),
    (7, "Executive", "18.4 \u{d7} 26.7 cm"),
    (3, "Tabloid", "27.9 \u{d7} 43.2 cm"),
    (13, "B5", "18.2 \u{d7} 25.7 cm"),
    (12, "B4", "25.7 \u{d7} 36.4 cm"),
];

const SCALES: [u16; 10] = [200, 150, 125, 100, 90, 80, 70, 60, 50, 25];

fn page(command: PageCommand) -> Act {
    SheetCommand::Page(command).into()
}

fn pages(count: u16) -> String {
    match count {
        0 => "Automatic".into(),
        1 => "1 page".into(),
        n => format!("{n} pages"),
    }
}

impl Shell {
    pub(super) fn sheet_layout_groups(&self) -> Vec<Group> {
        let s = &self.sheet_format.page;
        vec![
            super::sheet_layout_themes::themes_group(),
            setup_group(s),
            fit_group(s),
            options_group(s),
            self.sheet_arrange_group(),
        ]
    }

    /// Normal, Page Break Preview and Page Layout, for the View tab.
    pub(super) fn sheet_page_views(&self) -> Group {
        let now = self.sheet_format.page.view;
        let view = |id, icon, label, letters, help: &'static str, view| {
            Button::new(id, icon, label)
                .big()
                .letters(letters)
                .help(help)
                .on(now == view)
                .does(page(PageCommand::View(view)))
        };
        Group::new("sheet-views", "Workbook Views", "sheet").items([
            view(
                "view-normal",
                "sheet",
                "Normal",
                "L",
                "Show the cells without pages.",
                SheetPageView::Normal,
            ),
            view(
                "view-breaks",
                "view-breaks",
                "Page Break Preview",
                "I",
                "Show where pages end, and move the ends with the mouse.",
                SheetPageView::PageBreaks,
            ),
            view(
                "view-pages",
                "page-size",
                "Page Layout",
                "P",
                "Show the pages as they are printed. Type in the cells, and in the headers and footers.",
                SheetPageView::PageLayout,
            ),
        ])
    }

    /// Header & Footer, for the Insert tab.
    pub(super) fn sheet_header_button(&self) -> Button {
        Button::new("sheet-header", "header-footer", "Header & Footer")
            .big()
            .letters("H")
            .help("Text, page numbers and the date at the top and bottom of every printed page.")
            .does(page(PageCommand::HeaderFooter))
    }
}

fn setup_group(s: &PageState) -> Group {
    let (margins, paper) = (s.margins, s.paper);
    let landscape = s.landscape;
    let (area, titles, breaks, here) = (s.print_area, s.titles, s.breaks, s.break_here);
    let background = s.background;
    Group::new("sheet-page", "Page Setup", "page-size")
        .item(
            Button::new("sheet-margins", "page-margins", "Margins")
                .big()
                .letters("M")
                .help("The empty border around each printed page.")
                .drop(move |_, _| {
                    let list = MARGINS.map(|(name, help, sides)| {
                        let same = sides.iter().zip(&margins).all(|(a, b)| (a - b).abs() < 0.01);
                        Entry::new(name)
                            .help(help)
                            .on(same)
                            .does(page(PageCommand::Margins(sides)))
                    });
                    let own = Entry::new("Your own margins...")
                        .help("Margins in centimeters, and the sheet in the middle of the page.")
                        .does(page(PageCommand::OpenMargins));
                    Choices::new(list.into_iter().chain([Entry::line(), own]))
                }),
        )
        .item(
            Button::new("sheet-orientation", "page-orientation", "Orientation")
                .big()
                .letters("O")
                .help("Print the page upright or lying.")
                .drop(move |_, _| {
                    let entry = |name, on| {
                        Entry::new(name)
                            .on(landscape == on)
                            .does(page(PageCommand::Landscape(on)))
                    };
                    Choices::new([entry("Portrait", false), entry("Landscape", true)])
                }),
        )
        .item(
            Button::new("sheet-size", "page-size", "Size")
                .big()
                .letters("SZ")
                .help("The paper the sheet is printed on.")
                .drop(move |_, _| {
                    Choices::new(PAPERS.map(|(code, name, size)| {
                        Entry::new(name)
                            .help(size)
                            .on(paper == code)
                            .does(page(PageCommand::Paper(code)))
                    }))
                }),
        )
        .item(
            Button::new("sheet-print-area", "print-area", "Print Area")
                .big()
                .letters("R")
                .help("Print only some of the cells.")
                .drop(move |_, _| {
                    Choices::new([
                        Entry::new("Print only the selected cells")
                            .does(page(PageCommand::SetPrintArea)),
                        Entry::new("Add the selected cells")
                            .help("Cells that are not beside the others get a page of their own.")
                            .enabled(area)
                            .does(page(PageCommand::AddPrintArea)),
                        Entry::line(),
                        Entry::new("Print the whole sheet")
                            .enabled(area)
                            .does(page(PageCommand::ClearPrintArea)),
                    ])
                }),
        )
        .item(
            Button::new("sheet-breaks", "page-breaks", "Breaks")
                .big()
                .letters("B")
                .help("Say where a new page starts.")
                .drop(move |_, _| {
                    Choices::new([
                        Entry::new("Start a new page here")
                            .help("Above and left of the selected cell; select a whole row or column for one of them.")
                            .does(page(PageCommand::InsertBreak)),
                        Entry::new("Take this page break away")
                            .enabled(here)
                            .does(page(PageCommand::RemoveBreak)),
                        Entry::line(),
                        Entry::new("Take all page breaks away")
                            .enabled(breaks)
                            .does(page(PageCommand::ResetBreaks)),
                    ])
                }),
        )
        .item(
            Button::new("sheet-background", "image", "Background")
                .big()
                .letters("G")
                .help(match background {
                    true => "Take the picture behind the cells away.",
                    false => "Show a picture behind the cells. It is not printed.",
                })
                .on(background)
                .does(page(match background {
                    true => PageCommand::RemoveBackground,
                    false => PageCommand::Background,
                })),
        )
        .item(
            Button::new("sheet-titles", "print-titles", "Print Titles")
                .big()
                .letters("I")
                .help("Repeat rows or columns, such as the headings of a table, on every page.")
                .drop(move |_, _| {
                    Choices::new([
                        Entry::new("Repeat the selected rows").does(page(PageCommand::TitleRows)),
                        Entry::new("Repeat the selected columns")
                            .does(page(PageCommand::TitleColumns)),
                        Entry::new("Choose rows and columns...")
                            .does(page(PageCommand::OpenTitles)),
                        Entry::line(),
                        Entry::new("Repeat nothing")
                            .enabled(titles)
                            .does(page(PageCommand::ClearTitles)),
                    ])
                }),
        )
}

fn fit_group(s: &PageState) -> Group {
    let fit = s.fit;
    let scale = s.scale;
    let (wide, tall) = fit.unwrap_or((0, 0));
    let field =
        |id, label, letters, help: &'static str, now: u16, command: fn(u16) -> PageCommand| {
            Field::new(id, label, pages(now), 96.)
                .letters(letters)
                .help(help)
                .drop(move |_, _| {
                    Choices::new(
                        (0..=9)
                            .map(move |n| Entry::new(pages(n)).on(now == n).does(page(command(n)))),
                    )
                })
        };
    Group::new("sheet-fit", "Scale to Fit", "fit-width").rows([
        vec![
            icon("sheet-fit-width-icon", "fit-width", "Width"),
            field(
                "sheet-fit-width",
                "Width",
                "W",
                "Shrink the sheet to so many pages side by side.",
                wide,
                PageCommand::FitWide,
            )
            .into(),
        ],
        vec![
            icon("sheet-fit-height-icon", "fit-height", "Height"),
            field(
                "sheet-fit-height",
                "Height",
                "H",
                "Shrink the sheet to so many pages below each other.",
                tall,
                PageCommand::FitTall,
            )
            .into(),
        ],
        vec![
            icon("sheet-scale-icon", "percent", "Scale"),
            Field::new(
                "sheet-scale",
                "Scale",
                match fit {
                    Some(_) => "To fit".to_owned(),
                    None => format!("{scale}%"),
                },
                96.,
            )
            .letters("P")
            .help("Print the sheet larger or smaller.")
            .drop(move |_, _| {
                Choices::new(SCALES.map(|percent| {
                    Entry::new(format!("{percent}%"))
                        .on(fit.is_none() && scale == percent)
                        .does(page(PageCommand::Scale(percent)))
                }))
            })
            .into(),
        ],
    ])
}

/// A small picture before a field; pressing it sets the usual value again.
fn icon(id: &'static str, name: &'static str, label: &'static str) -> Small {
    let command = match name {
        "fit-width" => PageCommand::FitWide(0),
        "fit-height" => PageCommand::FitTall(0),
        _ => PageCommand::Scale(100),
    };
    Button::new(id, name, label)
        .help("Set this back to the usual value.")
        .does(page(command))
        .into()
}

fn options_group(s: &PageState) -> Group {
    Group::new("sheet-paper", "Sheet Options", "gridlines")
        .item(
            Button::new("print-gridlines", "gridlines", "Print Gridlines")
                .letters("PG")
                .help("Print the lines between the cells.")
                .on(s.gridlines)
                .does(page(PageCommand::PrintGridlines(!s.gridlines))),
        )
        .item(
            Button::new("print-headings", "hash", "Print Headings")
                .letters("PH")
                .help("Print the row numbers and column letters.")
                .on(s.headings)
                .does(page(PageCommand::PrintHeadings(!s.headings))),
        )
}
