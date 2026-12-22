//! Commands of the Page Layout tab of a spreadsheet.

use ed_grid::SheetView;
use ed_model::sheet::{Margins, PageSetup, Paper, SheetViewKind};
use ed_model::sheet_ops::Axis;
use ed_ui::actions::{PageCommand, PageState, SheetPageView};
use gpui::Context;

use super::SheetPane;

pub(super) fn run(pane: &mut SheetPane, command: PageCommand, cx: &mut Context<SheetPane>) {
    use PageCommand as P;
    if command == P::Background {
        return choose_background(pane, cx);
    }
    let sheet = pane.sheet.clone();
    sheet.update(cx, |s, cx| match command {
        P::Margins([left, right, top, bottom, header, footer]) => {
            let margins = Margins {
                left,
                right,
                top,
                bottom,
                header,
                footer,
            };
            s.change_page("Margins", |p| p.margins = margins, cx)
        }
        P::OpenMargins => s.open_margins(cx),
        P::Landscape(on) => s.change_page("Orientation", |p| p.landscape = on, cx),
        P::Paper(code) => s.change_page("Paper size", |p| p.paper = Paper::numbered(code), cx),
        P::Scale(percent) => s.change_page(
            "Scale",
            |p| {
                p.scale = percent;
                p.fit.on = false;
            },
            cx,
        ),
        P::FitWide(pages) => s.change_page("Width", |p| fit(p, Some(pages), None), cx),
        P::FitTall(pages) => s.change_page("Height", |p| fit(p, None, Some(pages)), cx),
        P::SetPrintArea => s.print_selection_only(false, cx),
        P::AddPrintArea => s.print_selection_only(true, cx),
        P::ClearPrintArea => s.clear_print_area(cx),
        P::InsertBreak => s.insert_page_break(cx),
        P::RemoveBreak => s.remove_page_break(cx),
        P::ResetBreaks => s.reset_page_breaks(cx),
        P::TitleRows => s.repeat_selection(Axis::Rows, cx),
        P::TitleColumns => s.repeat_selection(Axis::Cols, cx),
        P::ClearTitles => s.clear_print_titles(cx),
        P::OpenTitles => s.open_print_titles(cx),
        P::PrintGridlines(on) => s.change_page("Gridlines on paper", |p| p.gridlines = on, cx),
        P::PrintHeadings(on) => s.change_page("Headings on paper", |p| p.headings = on, cx),
        P::RemoveBackground => s.set_background(None, cx),
        P::HeaderFooter => s.open_header_footer(cx),
        P::View(view) => s.set_page_view(
            match view {
                SheetPageView::Normal => SheetViewKind::Normal,
                SheetPageView::PageBreaks => SheetViewKind::PageBreaks,
                SheetPageView::PageLayout => SheetViewKind::PageLayout,
            },
            cx,
        ),
        P::Background => {}
    });
}

/// Pages side by side or below each other. Automatic in both directions is
/// the given scale again.
fn fit(page: &mut PageSetup, wide: Option<u16>, tall: Option<u16>) {
    if !page.fit.on {
        (page.fit.wide, page.fit.tall) = (0, 0);
    }
    page.fit.wide = wide.unwrap_or(page.fit.wide);
    page.fit.tall = tall.unwrap_or(page.fit.tall);
    page.fit.on = page.fit.wide != 0 || page.fit.tall != 0;
    if !page.fit.on {
        (page.fit.wide, page.fit.tall) = (1, 1);
    }
}

/// The largest picture that is shown behind a sheet.
const MAX_BACKGROUND: u64 = 32 << 20;

fn choose_background(pane: &mut SheetPane, cx: &mut Context<SheetPane>) {
    let chosen = cx.prompt_for_paths(gpui::PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: None,
    });
    let sheet = pane.sheet.downgrade();
    cx.spawn(async move |_, cx| {
        let Ok(Ok(Some(paths))) = chosen.await else {
            return;
        };
        let read = cx.background_executor().spawn(async move {
            let path = paths.first()?;
            let size = std::fs::metadata(path).ok()?.len();
            let bytes = (size <= MAX_BACKGROUND).then(|| std::fs::read(path).ok())??;
            let known = matches!(bytes.as_slice(), [0x89, b'P', b'N', b'G', ..] | [0xff, 0xd8, ..] | [b'G', b'I', b'F', ..] | [b'B', b'M', ..]);
            known.then(|| std::sync::Arc::from(bytes))
        });
        let picture = read.await;
        let _ = sheet.update(cx, |s, cx| match picture {
            Some(picture) => s.set_background(Some(picture), cx),
            None => s.say("This file cannot be shown behind the cells. Choose a PNG, JPEG, GIF or BMP picture of up to 32 MB", cx),
        });
    })
    .detach();
}

/// What the tab shows about the sheet.
pub(super) fn state(sheet: &SheetView) -> PageState {
    let (Some(page), Some(screen)) = (sheet.page_setup(), sheet.screen()) else {
        return PageState::default();
    };
    let m = &page.margins;
    let (print_area, titles) = sheet.print_names();
    let paper = match page.paper.own {
        Some(_) => 0,
        None if page.paper.code == 0 => 9,
        None => page.paper.code,
    };
    PageState {
        margins: [m.left, m.right, m.top, m.bottom, m.header, m.footer],
        landscape: page.landscape,
        paper,
        paper_name: page.paper.name(),
        scale: page.scale,
        fit: page.fit.on.then_some((page.fit.wide, page.fit.tall)),
        gridlines: page.gridlines,
        headings: page.headings,
        background: screen.background.is_some(),
        print_area,
        titles,
        breaks: !page.row_breaks.is_empty() || !page.col_breaks.is_empty(),
        break_here: sheet.at_page_break(),
        view: match screen.view {
            SheetViewKind::Normal => SheetPageView::Normal,
            SheetViewKind::PageBreaks => SheetPageView::PageBreaks,
            SheetViewKind::PageLayout => SheetPageView::PageLayout,
        },
    }
}
