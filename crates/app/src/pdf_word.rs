//! Word documents made of PDF files, with the fonts of this PC.

use std::sync::Arc;

use ed_model::doc::Doc;
use ed_pdf_read::Document;
use ed_pdf_word::{Error, Lost, Options, Progress};
use ed_text::FontStore;

use crate::pdf_view::file::{PdfFile, Refused};
use crate::pdf_view::fonts::stand_in;

/// The document, and what the user should know about it in one line, if
/// anything. `progress` hears how many pages are read; `false` stops.
pub fn convert(document: &Arc<Document>, progress: Progress) -> Result<(Doc, String), Error> {
    let store = FontStore::shared().ok();
    let mut families = store
        .as_ref()
        .map(|store| store.families())
        .unwrap_or_default();
    if let Some(known) = store.and_then(|store| store.installed()) {
        for family in known.families() {
            families.push(family.name.clone());
            // Arial Narrow calls itself Arial, but is known by its own name.
            let faces = family
                .faces
                .iter()
                .filter(|face| !face.bold && !face.italic);
            families.extend(faces.map(|face| face.full_name.clone()));
        }
    }
    let options = Options {
        pages: None,
        families,
        fonts: Some(Arc::new(stand_in)),
    };
    let (doc, lost) = ed_pdf_word::convert_and_tell(document, &options, progress)?;
    Ok((doc, told(&lost, document.page_count())))
}

/// What could not be taken over, in one line; empty if nothing.
fn told(lost: &Lost, pages: usize) -> String {
    let mut out = Vec::new();
    let read = pages.saturating_sub(lost.unread);
    if lost.is_cut {
        let count = match read {
            0 => "no page".to_owned(),
            1 => "one page".into(),
            n => format!("{n} pages"),
        };
        out.push(format!(
            "The PDF file is damaged: its end is missing, as after a download that broke off. \
             Only what is left could be read, {count}."
        ));
    } else if lost.unread > 0 {
        out.push(match lost.unread {
            1 => "One page is damaged and could not be read.".into(),
            n => format!("{n} pages are damaged and could not be read."),
        });
    }
    match lost.scanned {
        0 => {}
        n if n == pages => out.push(
            "This PDF file has no text, only pictures of pages, such as from a scanner: \
             the pictures were taken over, but their words cannot be edited."
                .to_owned(),
        ),
        1 => out.push("One page has no text and was taken over as a picture.".into()),
        n => out.push(format!(
            "{n} pages have no text and were taken over as pictures."
        )),
    }
    if lost.scanned < pages && lost.drawings > 0 {
        let words = match lost.drawn_words {
            0 => "",
            _ => ", with the words in them",
        };
        out.push(match lost.drawings {
            1 => format!(
                "One drawing became a picture{}.",
                words.replace("them", "it")
            ),
            n => format!("{n} drawings became pictures{words}."),
        });
    }
    match lost.formulas {
        0 => {}
        1 => out.push("One formula became a picture.".into()),
        n => out.push(format!("{n} formulas became pictures.")),
    }
    if lost.fields > 0 {
        out.push("What is filled in the form was taken over as plain text.".into());
    }
    match lost.remarks {
        0 => {}
        1 => out.push("A comment or mark was left out.".into()),
        n => out.push(format!("{n} comments and marks were left out.")),
    }
    out.join(" ")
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_lost_is_said_in_one_line() {
        let nothing = Lost::default();
        assert_eq!(told(&nothing, 3), "");
        let scanned = Lost {
            scanned: 3,
            drawings: 2,
            ..nothing
        };
        assert!(told(&scanned, 3).starts_with("This PDF file has no text"));
        assert!(!told(&scanned, 3).contains("drawing"));
        assert_eq!(
            told(&scanned, 9),
            "3 pages have no text and were taken over as pictures. 2 drawings became pictures."
        );
        let form = Lost {
            fields: 4,
            remarks: 1,
            ..nothing
        };
        assert!(told(&form, 1).ends_with("A comment or mark was left out."));
        let cut = Lost {
            is_cut: true,
            unread: 1,
            ..nothing
        };
        assert!(told(&cut, 2).starts_with("The PDF file is damaged"));
        assert!(told(&cut, 2).ends_with("could be read, one page."));
    }
}
