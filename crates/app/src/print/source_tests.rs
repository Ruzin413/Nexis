use std::fs;
use std::path::PathBuf;

use ed_model::history::Document as _;
use ed_model::slide_ops::SlideOp;

use super::super::layout::{Choices, Slides, sides};
use super::*;
use crate::files::{sheet_file::read_xlsx, slides_file::read_pptx, word_file::read_docx};

fn data(path: &str) -> Vec<u8> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    fs::read(root.join(path)).unwrap()
}

fn sheets(which: Vec<usize>, only: Option<CellRange>, change: Change) -> Source {
    let (book, _) = read_xlsx(&data("xlsx/tests/data/excel-page.xlsx")).unwrap();
    Source::Sheets(Box::new(Sheets {
        workbook: Arc::new(book.workbook().clone()),
        only: only.map(|cells| (which[0], cells)),
        which,
        change,
        file: "excel-page.xlsx".into(),
        folder: String::new(),
    }))
}

fn word() -> Source {
    let (doc, _) = read_docx(&data("docx/tests/data/word.docx")).unwrap();
    Source::Word(Box::new(doc))
}

fn slides() -> Presentation {
    let bytes = data("pptx/tests/data/powerpoint.pptx");
    read_pptx(&bytes).unwrap().0
}

fn pdf() -> Source {
    let pres = slides();
    let bytes = crate::pdf_export::slides(&pres, "Slides").unwrap();
    Source::Pdf(Arc::new(Document::open(bytes).unwrap()))
}

fn part(top: i32, height: usize, width: usize) -> Area {
    Area {
        left: 0,
        top,
        width,
        height,
    }
}

/// What a printer gets, in bands, is what the preview shows as a whole.
#[test]
fn a_page_in_bands_is_the_page() {
    let all = [
        word(),
        Source::Slides(Box::new(slides())),
        sheets(vec![0], None, Change::default()),
        pdf(),
    ];
    for (kind, source) in all.into_iter().enumerate() {
        let mut pages = Pages::new(source).unwrap();
        let side = &sides(&Choices::default(), pages.sizes(), 0).unwrap()[0];
        let (w, h) = super::super::work::lying(side);
        let (w, h) = (w.round() as usize, h.round() as usize);
        let whole = pages.draw(side, (1.0, 1.0), part(0, h, w)).pixels;
        assert_eq!(whole.len(), w * h);
        let ink = whole.iter().filter(|p| p[..3] != [255; 3]).count();
        assert!(ink > 100, "kind {kind}: {ink}");
        let mut bands = Vec::new();
        for top in (0..h).step_by(97) {
            let rows = 97.min(h - top);
            bands.extend(
                pages
                    .draw(side, (1.0, 1.0), part(top as i32, rows, w))
                    .pixels,
            );
        }
        let other = whole.iter().zip(&bands).filter(|(a, b)| a != b).count();
        assert!(other == 0, "kind {kind}: {other} pixels differ");
    }
}

#[test]
fn a_sheet_can_be_printed_with_another_paper_and_only_in_part() {
    let landscape = Change {
        paper: Some(Paper::numbered(8)),
        landscape: Some(true),
        scaling: Scaling::OnePage,
    };
    let pages = Pages::new(sheets(vec![0], None, landscape)).unwrap();
    // A3 on its side, 420 by 297 mm, all on one page.
    assert_eq!(pages.sizes().len(), 1);
    let (w, h) = pages.sizes()[0];
    assert!((w - 1190.6).abs() < 0.1 && (h - 841.9).abs() < 0.1);

    let one = CellRange {
        top: 0,
        left: 0,
        bottom: 1,
        right: 0,
    };
    let pages = Pages::new(sheets(vec![0], Some(one), Change::default())).unwrap();
    assert_eq!(pages.sizes().len(), 1);
}

#[test]
fn hidden_slides_are_left_out_and_notes_stand_below() {
    let mut pres = slides();
    let ids = pres.slide_ids().to_vec();
    let text = "Speak slowly. धीरे बोल्नुहोस्।";
    let slide = ids[0];
    let notes = Some(text.to_owned());
    pres.apply(&SlideOp::SetNotes { slide, notes }).unwrap();
    let slide = ids[ids.len() - 1];
    pres.apply(&SlideOp::SetHidden {
        slide,
        hidden: true,
    })
    .unwrap();
    let shown = |id: &&SlideId| !pres.slide(**id).unwrap().hidden;
    let shown = ids.iter().filter(shown).count();
    assert!(shown > 0 && shown < ids.len());
    let mut pages = Pages::new(Source::Slides(Box::new(pres))).unwrap();
    assert_eq!(pages.sizes().len(), shown);
    let choices = Choices {
        slides: Slides::Notes,
        ..Choices::default()
    };
    let side = &sides(&choices, pages.sizes(), 0).unwrap()[0];
    let room = side.notes.unwrap();
    let area = Area::around(Rect::new(room.x, room.y, room.w, 20.0));
    let drawn = pages.draw(side, (1.0, 1.0), area);
    assert!(drawn.pixels.iter().any(|p| p[0] < 128), "no notes");
}

#[test]
fn notes_break_into_lines_that_fit() {
    let shaper = TextShaper::bundled().unwrap();
    let room = Rect::new(10.0, 10.0, 120.0, 60.0);
    let text = "One two three four five six seven एक दुई तीन चार\n\nlast";
    let lines = written(&shaper, text, room);
    // 60 points hold four lines of 16.
    assert_eq!(lines.len(), 4);
    for line in &lines {
        let Item::Glyphs { glyphs, origin, .. } = line else {
            panic!();
        };
        assert_eq!(origin.x, 10.0);
        assert!(glyphs.iter().all(|g| g.x <= 120.0));
    }
}
