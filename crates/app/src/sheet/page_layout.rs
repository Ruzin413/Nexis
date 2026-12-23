//! Commands of the Page Layout tab of a spreadsheet.

use ed_grid::{HeaderOption, HeaderPages, SheetView};
use ed_model::doc::{COLOR_SETS, FONT_SETS, THEMES, Theme};
use ed_model::sheet::{Margins, PageSetup, Paper, SheetViewKind};
use ed_model::sheet_ops::Axis;
use ed_ui::actions::{
    HeaderField, HeaderSwitch, PageCommand, PageState, SheetDesign, SheetDesignState,
    SheetHeaderState, SheetPageView,
};
use gpui::Context;

use super::SheetPane;
use crate::files::disk;

pub(super) fn run(pane: &mut SheetPane, command: PageCommand, cx: &mut Context<SheetPane>) {
    use PageCommand as P;
    if command == P::Background {
        return choose_background(pane, cx);
    }
    if command == P::BrowseTheme {
        return browse_theme(pane, cx);
    }
    if command == P::SaveTheme {
        return save_theme(pane, cx);
    }
    if command == P::HeaderPicture {
        return choose_header_picture(pane, cx);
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
        P::HeaderFooter => s.open_page_header(false, cx),
        P::TypeHeader { footer } => s.go_to_header(footer, cx),
        P::AllHeaders => s.open_header_footer(cx),
        P::HeaderField(field) => s.put_into_header(code(field), cx),
        P::HeaderPreset(i) => s.set_header_preset(i, cx),
        P::HeaderOption(what, on) => {
            let what = match what {
                HeaderSwitch::FirstPage => HeaderOption::FirstPage,
                HeaderSwitch::EvenAndOdd => HeaderOption::EvenAndOdd,
                HeaderSwitch::ScaleWithSheet => HeaderOption::ScaleWithSheet,
                HeaderSwitch::AlignWithMargins => HeaderOption::AlignWithMargins,
            };
            s.set_header_option(what, on, cx)
        }
        P::CloseHeader => s.close_header(cx),
        P::View(view) => s.set_page_view(
            match view {
                SheetPageView::Normal => SheetViewKind::Normal,
                SheetPageView::PageBreaks => SheetViewKind::PageBreaks,
                SheetPageView::PageLayout => SheetViewKind::PageLayout,
            },
            cx,
        ),
        P::Design(design) => {
            let label = match design {
                SheetDesign::Theme(_) => "Theme",
                SheetDesign::Colors(_) => "Theme colors",
                SheetDesign::Fonts(_) => "Theme fonts",
                SheetDesign::Effects(_) => "Theme effects",
            };
            s.set_design(label, |old| designed(old, design), cx)
        }
        P::TryDesign(design) => {
            s.try_design(design.map(|d| move |old: &Theme| designed(old, d)), cx)
        }
        P::Background | P::HeaderPicture | P::BrowseTheme | P::SaveTheme => {}
    });
}

/// `old` with a theme of the lists, or a part of one.
fn designed(old: &Theme, design: SheetDesign) -> Theme {
    let new = match design {
        SheetDesign::Theme(i) => THEMES.get(i).map(|t| old.with_all(t)),
        SheetDesign::Colors(i) => COLOR_SETS.get(i).map(|(n, c)| old.with_colors(n, *c)),
        SheetDesign::Fonts(i) => FONT_SETS.get(i).map(|(n, h, t)| old.with_fonts(n, h, t)),
        SheetDesign::Effects(i) => Some(old.with_effects(i)),
    };
    new.unwrap_or_else(|| old.clone())
}

fn browse_theme(pane: &mut SheetPane, cx: &mut Context<SheetPane>) {
    let chosen = ed_ui::outside::pick(
        gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Use the Theme".into()),
        },
        cx,
    );
    let sheet = pane.sheet.downgrade();
    cx.spawn(async move |_, cx| {
        let Some(paths) = chosen.await else {
            return;
        };
        let read = cx.background_executor().spawn(async move {
            let bytes = disk::read(paths.first()?).ok()?;
            ed_docx::read_theme(&bytes).ok()
        });
        let theme = read.await;
        let _ = sheet.update(cx, |s, cx| match theme {
            Some(theme) => s.set_design("Theme", |old| crate::view::kept_fonts(theme, old), cx),
            None => s.say("There is no theme in this file", cx),
        });
    })
    .detach();
}

fn save_theme(pane: &mut SheetPane, cx: &mut Context<SheetPane>) {
    let theme = pane.sheet.read(cx).book().workbook().design();
    let home = crate::files::documents();
    let path = ed_ui::outside::pick_new(&home.unwrap_or_default(), Some("Theme.thmx"), cx);
    let sheet = pane.sheet.downgrade();
    cx.spawn(async move |_, cx| {
        let Some(path) = path.await else {
            return;
        };
        let write = cx.background_executor().spawn(async move {
            let bytes = ed_docx::write_theme(&theme).map_err(|e| e.to_string())?;
            disk::replace_safely(&disk::with_ext(path, "thmx"), &bytes, &mut disk::RealIo)
                .map(drop)
                .map_err(|e| e.to_string())
        });
        if let Err(why) = write.await {
            let _ = sheet.update(cx, |s, cx| {
                s.say(&format!("The theme was not saved: {why}"), cx);
            });
        }
    })
    .detach();
}

/// Which of the lists the theme is from.
fn design_state(theme: &Theme) -> SheetDesignState {
    fn place<'a>(mut names: impl Iterator<Item = &'a str>, name: &str) -> Option<usize> {
        names.position(|n| n.eq_ignore_ascii_case(name))
    }
    SheetDesignState {
        theme: theme.set(),
        colors: place(COLOR_SETS.iter().map(|s| s.0), &theme.color_name),
        fonts: place(FONT_SETS.iter().map(|s| s.0), &theme.font_name),
        effects: theme.effect_set(),
        sample: [theme.colors[4], theme.colors[3]],
    }
}

fn code(field: HeaderField) -> &'static str {
    match field {
        HeaderField::Page => "&P",
        HeaderField::Pages => "&N",
        HeaderField::Date => "&D",
        HeaderField::Time => "&T",
        HeaderField::Folder => "&Z",
        HeaderField::File => "&F",
        HeaderField::Sheet => "&A",
    }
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
    let chosen = ed_ui::outside::pick(
        gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        },
        cx,
    );
    let sheet = pane.sheet.downgrade();
    cx.spawn(async move |_, cx| {
        let Some(paths) = chosen.await else {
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

fn choose_header_picture(pane: &mut SheetPane, cx: &mut Context<SheetPane>) {
    let chosen = ed_ui::outside::pick(
        gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        },
        cx,
    );
    let sheet = pane.sheet.downgrade();
    cx.spawn(async move |_, cx| {
        let Some(paths) = chosen.await else {
            return;
        };
        let read = cx.background_executor().spawn(async move {
            let path = paths.first()?;
            let size = std::fs::metadata(path).ok()?.len();
            let bytes = (size <= MAX_BACKGROUND).then(|| std::fs::read(path).ok())??;
            // Pixels at 96 to an inch.
            let (w, h) = ed_editor::picture::picture_size(&bytes)?;
            let size = (f64::from(w) * 0.75, f64::from(h) * 0.75);
            Some((std::sync::Arc::from(bytes), size))
        });
        let picture = read.await;
        let _ = sheet.update(cx, |s, cx| match picture {
            Some((data, size)) => s.put_header_picture(data, size, cx),
            None => s.say("This file cannot stand in a header. Choose a PNG, JPEG, GIF or BMP picture of up to 32 MB", cx),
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
        header: sheet.header_typing().map(|h| SheetHeaderState {
            footer: h.footer,
            pages: match h.which {
                HeaderPages::First => "First page",
                HeaderPages::Even => "Even pages",
                HeaderPages::Odd if h.even_and_odd => "Odd pages",
                HeaderPages::Odd => "",
            },
            first_page: h.first_page,
            even_and_odd: h.even_and_odd,
            scales: h.scales,
            aligned: h.aligned,
        }),
        design: design_state(&sheet.book().workbook().design()),
    }
}
