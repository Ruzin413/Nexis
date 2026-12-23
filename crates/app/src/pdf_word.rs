//! Word documents made of PDF files, with the fonts of this PC.

use std::sync::Arc;

use ed_model::doc::Doc;
use ed_pdf_read::Document;
use ed_pdf_word::{Error, Options, Progress};
use ed_text::FontStore;

use crate::pdf_view::file::{PdfFile, Refused};
use crate::pdf_view::fonts::stand_in;

/// The document, and what the user should know about it in one line, if
/// anything. `progress` hears how many pages are read; `false` stops.
pub fn convert(document: &Arc<Document>, progress: Progress) -> Result<(Doc, String), Error> {
    let families = FontStore::shared().map(|store| store.families());
    let options = Options {
        pages: None,
        families: families.unwrap_or_default(),
        fonts: Some(Arc::new(stand_in)),
    };
    let doc = ed_pdf_word::convert(document, &options, progress)?;
    Ok((doc, String::new()))
}

/// A PDF file as the bytes of a .docx file, for `--export`.
pub fn file(bytes: Vec<u8>) -> Result<Vec<u8>, String> {
    let file = PdfFile::open(bytes, "").map_err(|refused| match refused {
        Refused::Locked => "The file needs a password.".to_owned(),
        Refused::Failed(why) => why,
    })?;
    let (doc, told) = convert(&file.document, &|_| true).map_err(|e| e.to_string())?;
    if !told.is_empty() {
        println!("{told}");
    }
    ed_docx::save_new(&doc).map_err(|e| e.to_string())
}
