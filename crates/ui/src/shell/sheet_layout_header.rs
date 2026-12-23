//! The tab for the header or footer that is typed on a page of a sheet.

use super::Shell;
use super::ribbon::{Act, Button, Choices, Entry, Group};
use crate::actions::{
    HEADER_PRESETS, HeaderField, HeaderSwitch, PageCommand as P, SheetCommand, SheetHeaderState,
};

fn page(command: P) -> Act {
    SheetCommand::Page(command).into()
}

impl Shell {
    pub(super) fn sheet_header_groups(&self) -> Vec<Group> {
        let Some(h) = self.sheet_format.page.header else {
            return Vec::new();
        };
        vec![presets(h), elements(), go(h), options(h), close()]
    }
}

fn presets(h: SheetHeaderState) -> Group {
    let (id, icon, name, help) = match h.footer {
        true => (
            "sheet-footer-presets",
            "panel-bottom",
            "Footer",
            "Ready-made footers. Each takes the place of all three parts of this one.",
        ),
        false => (
            "sheet-header-presets",
            "panel-top",
            "Header",
            "Ready-made headers. Each takes the place of all three parts of this one.",
        ),
    };
    Group::new(
        "sheet-header-presets-group",
        "Header & Footer",
        "header-footer",
    )
    .item(
        Button::new(id, icon, name)
            .big()
            .letters("H")
            .help(help)
            .drop(|_, _| {
                let list = HEADER_PRESETS.iter().enumerate();
                Choices::new(list.map(|(i, name)| Entry::new(*name).does(page(P::HeaderPreset(i)))))
            }),
    )
}

fn elements() -> Group {
    let put = |id, icon, name, letters, help: &'static str, field| {
        Button::new(id, icon, name)
            .letters(letters)
            .help(help)
            .does(page(P::HeaderField(field)))
    };
    Group::new("sheet-header-elements", "Elements", "hash").items([
        put(
            "header-page",
            "hash",
            "Page Number",
            "NP",
            "The number of the page, at the caret.",
            HeaderField::Page,
        ),
        put(
            "header-pages",
            "list-ordered",
            "Number of Pages",
            "NN",
            "How many pages are printed.",
            HeaderField::Pages,
        ),
        put(
            "header-date",
            "calendar",
            "Current Date",
            "D",
            "The day of printing.",
            HeaderField::Date,
        ),
        put(
            "header-time",
            "clock",
            "Current Time",
            "T",
            "The time of printing.",
            HeaderField::Time,
        ),
        put(
            "header-folder",
            "folder-open",
            "Folder",
            "F",
            "The folder the file is in.",
            HeaderField::Folder,
        ),
        put(
            "header-file",
            "file-text",
            "File Name",
            "NF",
            "The name of the file.",
            HeaderField::File,
        ),
        put(
            "header-sheet",
            "sheet",
            "Sheet Name",
            "NS",
            "The name in the tab of this sheet.",
            HeaderField::Sheet,
        ),
        Button::new("header-picture", "image", "Picture")
            .letters("P")
            .help("A picture, such as a logo. Each of the three parts has room for one.")
            .does(page(P::HeaderPicture)),
    ])
}

fn go(h: SheetHeaderState) -> Group {
    let to = |id, icon, name, letters, help: &'static str, footer| {
        Button::new(id, icon, name)
            .big()
            .letters(letters)
            .help(help)
            .enabled(h.footer != footer)
            .does(page(P::TypeHeader { footer }))
    };
    Group::new("sheet-header-go", "Navigation", "arrow-right").items([
        to(
            "sheet-to-header",
            "panel-top",
            "Go to Header",
            "GH",
            "The header of this page.",
            false,
        ),
        to(
            "sheet-to-footer",
            "panel-bottom",
            "Go to Footer",
            "GF",
            "The footer of this page.",
            true,
        ),
    ])
}

fn options(h: SheetHeaderState) -> Group {
    let switch = |id, icon, name, letters, help: &'static str, what, on: bool| {
        Button::new(id, icon, name)
            .letters(letters)
            .help(help)
            .on(on)
            .does(page(P::HeaderOption(what, !on)))
    };
    let all = Button::new("sheet-all-headers", "header-footer", "All of Them")
        .letters("L")
        .help("The headers and footers of first, odd and even pages in one place.")
        .does(page(P::AllHeaders));
    Group::new("sheet-header-options", "Options", "copy").items([
        switch(
            "sheet-header-first",
            "file-text",
            "Different First Page",
            "A",
            "The first page has a header and footer of its own, or none.",
            HeaderSwitch::FirstPage,
            h.first_page,
        ),
        switch(
            "sheet-header-even",
            "book-text",
            "Different Odd & Even Pages",
            "V",
            "Left and right pages of a book have their own headers and footers.",
            HeaderSwitch::EvenAndOdd,
            h.even_and_odd,
        ),
        switch(
            "sheet-header-scale",
            "percent",
            "Scale with Document",
            "S",
            "Print headers smaller or larger together with the sheet.",
            HeaderSwitch::ScaleWithSheet,
            h.scales,
        ),
        switch(
            "sheet-header-align",
            "page-margins",
            "Align with Page Margins",
            "M",
            "Start and end where the cells do.",
            HeaderSwitch::AlignWithMargins,
            h.aligned,
        ),
        all,
    ])
}

fn close() -> Group {
    Group::new("sheet-header-close", "Close", "check").item(
        Button::new("sheet-close-header", "check", "Back to Cells")
            .big()
            .letters("C")
            .help("Go on with the cells. A click on one of them does the same.")
            .does(page(P::CloseHeader)),
    )
}
