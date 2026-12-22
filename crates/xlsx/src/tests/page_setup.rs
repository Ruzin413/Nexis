//! Page setup, checked against `excel-page.xlsx`, where Excel set nearly
//! everything there is.

use std::sync::Arc;

use ed_model::history::Document;
use ed_model::sheet::header::{Pages, PicturePlace, Section};
use ed_model::sheet::{
    CellRange, Fit, HeaderPicture, HeaderTexts, Margins, PageSetup, Paper, PrintComments,
    PrintErrors, PrintTitles, Screen, SheetPart, SheetViewKind,
};
use ed_model::sheet_ops::Axis;

use super::*;

fn file() -> Vec<u8> {
    data_file("excel-page.xlsx")
}

const LOGO: PicturePlace = PicturePlace {
    pages: Pages::Odd,
    footer: false,
    section: Section::Left,
};

fn range(name: &str) -> CellRange {
    let (a, b) = name.split_once(':').unwrap();
    let (a, b) = (at(a), at(b));
    CellRange {
        top: a.row,
        left: a.col,
        bottom: b.row,
        right: b.col,
    }
}

/// `workbook` with this page setup and screen, saved over `bytes`.
fn saved(bytes: &[u8], change: impl Fn(&mut PageSetup, &mut Screen)) -> Vec<u8> {
    let (mut wb, file) = open(bytes).unwrap();
    let sheet = &mut wb.sheets[0];
    change(&mut sheet.page, &mut sheet.screen);
    file.save(&wb).unwrap()
}

fn sheet_xml(bytes: &[u8]) -> String {
    let package = Package::open(bytes).unwrap();
    let part = package.part("/xl/worksheets/sheet1.xml").unwrap();
    String::from_utf8(part.to_vec()).unwrap()
}

#[test]
fn what_excel_set_up_reads() {
    let (wb, _) = open(&file()).unwrap();
    let page = &wb.sheets[0].page;
    assert_eq!(page.paper, Paper::A4);
    assert!(page.landscape);
    let (w, h) = page.page_size();
    assert_eq!((w.round(), h.round()), (842.0, 595.0));
    let m = page.margins;
    assert_eq!((m.left, m.right, m.top, m.bottom), (0.5, 0.5, 1.0, 1.0));
    assert!((m.header * 72.0 - 20.0).abs() < 1e-9);
    assert_eq!((page.scale, page.fit.on), (90, false));
    assert!(page.gridlines && page.headings && page.across);
    assert!(page.center_x && page.center_y && page.black_white && !page.draft);
    assert_eq!(page.comments, PrintComments::AtEnd);
    assert_eq!(page.errors, PrintErrors::Dash);
    assert_eq!(page.first_page, Some(5));
    assert!(page.row_breaks.iter().eq(&[19]));
    assert!(page.col_breaks.iter().eq(&[4]));
    let h = &page.header;
    assert_eq!(h.odd.header, "&L&G&C&\"Arial,Bold\"&14Report && &A&R&D &T");
    assert!(h.odd.footer.ends_with("&U&Iनेपाली"));
    assert_eq!(h.even.as_ref().unwrap().footer, "&Ceven &P");
    assert_eq!(h.first.as_ref().unwrap().header, "&Cfirst");
    let logo = &h.pictures[&LOGO];
    assert_eq!((logo.width, logo.height), (90.0, 45.0));
    assert_eq!((logo.name.as_str(), logo.data.len()), ("logo", 403));
    let back = wb.sheets[0].screen.background.as_ref().unwrap();
    assert_eq!(back.len(), 388);
    let area = [range("A1:H50"), range("A60:C70")];
    assert_eq!(wb.print_area(0).unwrap(), area);
    let titles = PrintTitles {
        rows: Some((0, 1)),
        cols: Some((0, 0)),
    };
    assert_eq!(wb.print_titles(0), titles);
}

#[test]
fn an_untouched_page_setup_stays_as_it_is() {
    let bytes = file();
    let (mut wb, file) = open(&bytes).unwrap();
    wb.sheets[0].cells.insert(
        at("L1"),
        Cell {
            value: CellValue::Number(1.0),
            ..Cell::default()
        },
    );
    let after = sheet_xml(&file.save(&wb).unwrap());
    let before = sheet_xml(&bytes);
    let tail = |t: &str| t[t.find("</sheetData>").unwrap()..].to_owned();
    assert_eq!(tail(&before), tail(&after));
}

#[test]
fn everything_changed_comes_back() {
    for source in [file(), data_file("openpyxl.xlsx")] {
        let new = PageSetup {
            paper: Paper::LETTER,
            landscape: false,
            margins: Margins::NARROW,
            scale: 55,
            fit: Fit {
                on: true,
                wide: 1,
                tall: 0,
            },
            row_breaks: [7, 80].into(),
            col_breaks: [3].into(),
            across: false,
            center_x: true,
            errors: PrintErrors::NotAvailable,
            comments: PrintComments::InPlace,
            draft: true,
            first_page: Some(-3),
            ..PageSetup::default()
        };
        let mut new = new;
        new.header.odd.footer = "&Lक & <b>&R&P".into();
        new.header.first = Some(HeaderTexts::default());
        new.header.scale_with_sheet = false;
        for (section, footer) in [(Section::Right, true), (Section::Center, false)] {
            let place = PicturePlace {
                pages: Pages::First,
                footer,
                section,
            };
            let data = Arc::from(&b"\x89PNG\r\n\x1a\nnot much of one"[..]);
            let picture = HeaderPicture {
                name: "a & b".into(),
                data,
                width: 30.5,
                height: 20.0,
            };
            new.header.pictures.insert(place, picture);
        }
        let screen = Screen {
            view: SheetViewKind::PageBreaks,
            gridlines: false,
            headings: false,
            formulas: true,
            zoom: 135,
            background: Some(Arc::from(&b"\xff\xd8\xff\xe0 photo"[..])),
        };
        let bytes = saved(&source, |p, s| (*p, *s) = (new.clone(), screen.clone()));
        let (wb, _) = open(&bytes).unwrap();
        assert_eq!(wb.sheets[0].screen, screen);
        let mut page = wb.sheets[0].page.clone();
        for p in page.header.pictures.values_mut() {
            assert_eq!(p.name, "a &amp; b");
            p.name = "a & b".into();
        }
        assert_eq!(page, new);
        // And back to nothing at all.
        let plain = saved(&bytes, |p, s| {
            (*p, *s) = (PageSetup::default(), Screen::default());
        });
        let (wb, _) = open(&plain).unwrap();
        assert_eq!(wb.sheets[0].page, PageSetup::default());
        assert_eq!(wb.sheets[0].screen, Screen::default());
        let xml = sheet_xml(&plain);
        for gone in [
            "printOptions",
            "headerFooter",
            "Breaks",
            "<picture",
            "legacyDrawingHF",
        ] {
            assert!(!xml.contains(gone), "{gone}: {xml}");
        }
        let package = Package::open(&plain).unwrap();
        assert!(package.part("/xl/media/image3.png").is_none());
    }
}

#[test]
fn a_new_paper_leaves_the_settings_of_the_printer_behind() {
    let xml = sheet_xml(&saved(&file(), |p, _| p.black_white = false));
    assert!(xml.contains("errors=\"dash\" r:id=\"rId1\"/>"), "{xml}");
    let xml = sheet_xml(&saved(&file(), |p, _| p.landscape = false));
    assert!(xml.contains("errors=\"dash\"/>"));
}

#[test]
fn breaks_follow_their_rows() {
    let (mut wb, file) = open(&file()).unwrap();
    wb.apply(&SheetOp::insert(0, Axis::Rows, 4, 3)).unwrap();
    let mut page = wb.sheets[0].page.clone();
    assert!(page.row_breaks.iter().eq(&[22]));
    page.col_breaks.insert(9);
    let part = SheetPart::PageSetup(Box::new(page));
    wb.apply(&SheetOp::SetPart { sheet: 0, part }).unwrap();
    let (wb, _) = open(&file.save(&wb).unwrap()).unwrap();
    assert!(wb.sheets[0].page.row_breaks.iter().eq(&[22]));
    assert!(wb.sheets[0].page.col_breaks.iter().eq(&[4, 9]));
}

#[test]
fn a_new_workbook_takes_a_page_setup() {
    let mut wb = Workbook::default();
    wb.sheets.push(Sheet {
        name: "नेपाल's".into(),
        ..Sheet::default()
    });
    wb.sheets[0].page.landscape = true;
    wb.sheets[0].page.header.odd.header = "&A".into();
    wb.names = wb.with_print_area(0, &[range("B2:C9")]);
    let (back, _) = open(&save_new(&wb).unwrap()).unwrap();
    assert_eq!(back.sheets[0].page, wb.sheets[0].page);
    assert_eq!(back.print_area(0).unwrap(), [range("B2:C9")]);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(60))]

    #[test]
    fn a_broken_page_setup_never_panics(
        offset in any::<proptest::sample::Index>(),
        which in 0..2usize,
        junk in "[0-9A-Z:<>/\" =&'-]{1,8}",
    ) {
        let part = ["/xl/worksheets/sheet1.xml", "/xl/drawings/vmlDrawing2.vml"][which];
        let mut package = Package::open(&file()).unwrap();
        let mut bytes = package.part(part).unwrap().to_vec();
        let from = bytes.windows(12).position(|w| w == b"</sheetData>").unwrap_or(0);
        let i = from + offset.index(bytes.len() - from);
        let end = (i + junk.len()).min(bytes.len());
        bytes.splice(i..end, junk.bytes());
        let kind = package.content_type(part).unwrap().to_owned();
        package.set_part(part, &kind, bytes).unwrap();
        if let Ok((mut wb, file)) = open(&package.save().unwrap()) {
            wb.sheets[0].page.landscape = false;
            wb.sheets[0].page.header.pictures.clear();
            let _ = file.save(&wb);
        }
    }
}
