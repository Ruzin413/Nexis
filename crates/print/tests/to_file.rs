//! Prints with "Microsoft Print to PDF" into a file. Never uses another
//! printer.
#![cfg(windows)]

use ed_print::{Error, Job, Settings, Sheet, abilities, printers};

const TO_PDF: &str = "Microsoft Print to PDF";

const A4: Sheet = Sheet {
    code: 9,
    width: 595.3,
    height: 841.9,
    landscape: false,
};

#[test]
fn a_printer_that_is_not_there_is_an_error() {
    let missing = "No such printer \u{0928}";
    assert_eq!(
        abilities(missing),
        Err(Error::NoPrinter(missing.to_owned()))
    );
    let settings = Settings {
        printer: missing.into(),
        ..Default::default()
    };
    assert!(Job::start(&settings, &A4).is_err());
}

#[test]
fn papers_have_their_sizes() {
    if !printers().iter().any(|p| p == TO_PDF) {
        return;
    }
    let can = abilities(TO_PDF).unwrap();
    let a4 = can.papers.iter().find(|p| p.code == 9).unwrap();
    assert!((a4.width - 595.3).abs() < 1.0 && (a4.height - 841.9).abs() < 1.0);
    assert!(can.color && can.copies >= 1);
}

#[test]
fn pages_are_printed_in_bands_into_a_file() {
    if !printers().iter().any(|p| p == TO_PDF) {
        return;
    }
    let file = std::env::temp_dir().join(format!("nexis-print-{}.pdf", std::process::id()));
    let settings = Settings {
        printer: TO_PDF.into(),
        title: "Nexis test".into(),
        copies: 1,
        output: Some(file.clone()),
        ..Default::default()
    };
    let mut job = Job::start(&settings, &A4).unwrap();
    for landscape in [false, true] {
        let sheet = Sheet { landscape, ..A4 };
        let page = job.start_page(&sheet).unwrap();
        assert_eq!(page.width > page.height, landscape);
        // 210 by 297 mm.
        let short = page.width.min(page.height) as f32 / page.dpi.0 as f32;
        assert!((short - 8.27).abs() < 0.02, "{page:?}");
        let rows = 500;
        let mut top = 0;
        while top < page.height {
            let rows = rows.min(page.height - top);
            let mut band = vec![255u8; (page.width * rows * 4) as usize];
            // A red bar in the middle of the page.
            for (i, pixel) in band.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let y = top + i as u32 / page.width;
                if y.abs_diff(page.height / 2) < 50 {
                    *pixel = [0, 0, 255, 0];
                }
            }
            job.band(top, &band).unwrap();
            top += rows;
        }
        job.end_page().unwrap();
    }
    job.finish().unwrap();
    // The spooler writes the file after the job was handed over, much later
    // on a busy PC.
    let mut pdf = Vec::new();
    for _ in 0..900 {
        pdf = std::fs::read(&file).unwrap_or_default();
        if pdf.windows(5).rev().take(64).any(|w| w == b"%%EOF") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let _ = std::fs::remove_file(&file);
    assert!(pdf.starts_with(b"%PDF-"));
    let pages = pdf
        .windows(11)
        .filter(|w| w == b"/Type /Page" || w == b"/Type/Page/")
        .count();
    assert!(
        pages >= 2 || pdf.windows(8).any(|w| w == b"/Count 2"),
        "{pages}"
    );
}
