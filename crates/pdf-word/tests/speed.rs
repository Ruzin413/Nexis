//! How long a long file takes.

use std::sync::Arc;
use std::time::Instant;

use ed_pdf_read::Document;
use ed_pdf_word::{Options, convert};

#[test]
#[ignore = "measures with the file in NX_PDF_LONG"]
fn a_long_file() {
    let path = std::env::var_os("NX_PDF_LONG").expect("NX_PDF_LONG");
    let data = std::fs::read(path).unwrap();
    let start = Instant::now();
    let document = Arc::new(Document::open(data).unwrap());
    let opened = start.elapsed();
    let doc = convert(&document, &Options::default(), &|_| true).unwrap();
    let made = start.elapsed();
    let bytes = ed_docx::save_new(&doc).unwrap();
    println!(
        "{} pages: opened in {opened:.1?}, {} blocks after {made:.1?}, {} KB saved after {:.1?}",
        document.page_count(),
        doc.body().len(),
        bytes.len() / 1024,
        start.elapsed()
    );
}
