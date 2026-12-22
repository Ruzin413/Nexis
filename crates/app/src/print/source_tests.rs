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
    // A3 on its side, 420 by 297 mm. The sheet prints two areas, each on
    // pages of its own, and its comment at the end.
    assert_eq!(pages.sizes().len(), 3);
    let (w, h) = pages.sizes()[0];
    assert!((w - 1190.6).abs() < 0.1 && (h - 841.9).abs() < 0.1);

    let one = CellRange {
        top: 0,
        left: 0,
        bottom: 1,
        right: 0,
    };
    let pages = Pages::new(sheets(vec![0], Some(one), Change::default())).unwrap();
    // The cells and the comment.
    assert_eq!(pages.sizes().len(), 2);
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

/// Through "Microsoft Print to PDF" into a file: what arrives on paper is
/// what the preview shows. Never uses another printer.
#[cfg(windows)]
#[test]
fn what_is_printed_is_what_the_preview_shows() {
    use super::super::work::{Watch, Worker, lying};
    use std::sync::atomic::Ordering;

    const TO_PDF: &str = "Microsoft Print to PDF";
    if !ed_print::printers().iter().any(|p| p == TO_PDF) {
        return;
    }
    let able = ed_print::abilities(TO_PDF).unwrap();
    let choices = Choices {
        papers: able
            .papers
            .iter()
            .map(|p| (p.code, p.width, p.height))
            .collect(),
        usual: able.paper,
        ..Choices::default()
    };
    let mut pages = Pages::new(word()).unwrap();
    let mut order = sides(&choices, pages.sizes(), 0).unwrap();
    order.truncate(2);
    assert!(order.iter().all(|s| s.sheet.code != 0), "{order:?}");

    let file = std::env::temp_dir().join(format!("nexis-pages-{}.pdf", std::process::id()));
    let settings = ed_print::Settings {
        printer: TO_PDF.into(),
        title: "Nexis test".into(),
        copies: 1,
        output: Some(file.clone()),
        ..Default::default()
    };
    let worker = Worker::start();
    worker.load(word()).recv().unwrap().unwrap();
    let watch = Arc::new(Watch::default());
    let done = worker.print(order.clone(), settings, 1, watch.clone());
    done.recv().unwrap().unwrap();
    assert_eq!(watch.done.load(Ordering::Relaxed), order.len());

    // The spooler writes the file later, much later on a busy PC.
    let mut printed = None;
    for _ in 0..900 {
        let bytes = fs::read(&file).unwrap_or_default();
        if bytes.windows(5).rev().take(64).any(|w| w == b"%%EOF") {
            printed = Some(bytes);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    if let Some(dir) = std::env::var_os("NEXIS_PDF_SAMPLES") {
        let _ = fs::copy(&file, PathBuf::from(dir).join("printed.pdf"));
    }
    let _ = fs::remove_file(&file);
    let document = Document::open(printed.expect("nothing was printed")).unwrap();
    assert_eq!(document.page_count(), order.len());
    let mut paper = Pages::new(Source::Pdf(Arc::new(document))).unwrap();
    let on_paper = sides(&Choices::default(), paper.sizes(), 0).unwrap();
    for (ours, theirs) in order.iter().zip(&on_paper) {
        let (w, h) = lying(ours);
        let (tw, th) = lying(theirs);
        assert!((w - tw).abs() < 2.0 && (h - th).abs() < 2.0);
        // At the 600 dots to an inch it was sent in, across the ends of
        // two bands.
        let scale = 600.0 / 72.0;
        let area = part(1000, 600, (w * scale) as usize);
        let a = pages.draw(ours, (scale, scale), area).pixels;
        let b = paper.draw(theirs, (scale, scale), area).pixels;
        // The darkness of parts of 20 by 20 dots agrees.
        let dark = |pixels: &[[u8; 4]], x: usize, y: usize| -> f32 {
            let rows = (y * 20..y * 20 + 20).flat_map(|r| &pixels[r * area.width + x * 20..][..20]);
            rows.map(|p| 255.0 - f32::from(p[1])).sum::<f32>() / 400.0
        };
        let mut ink = 0.0;
        let mut off = 0.0;
        for y in 0..area.height / 20 {
            for x in 0..area.width / 20 {
                let (a, b) = (dark(&a, x, y), dark(&b, x, y));
                ink += a;
                off += (a - b).abs();
            }
        }
        assert!(ink > 0.0 && off < ink * 0.05, "ink {ink}, off by {off}");
    }
}
