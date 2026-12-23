//! Pictures that stand for something else: a file inside the document, or
//! the line for a signature.

/// What a picture stands for.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Stands {
    File(Embedded),
    Signature(SignatureLine),
}

/// A file inside the document.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct Embedded {
    /// Key into [`Doc::media`](super::Doc::media) of its bytes, as the
    /// document keeps them: of a kind that Office does not know they are in
    /// a file of the Object Packager.
    pub file: String,
    /// The program for it, as Windows calls it: `Excel.Sheet.12`.
    pub program: String,
    /// The picture is an icon and not what the file shows.
    pub icon: bool,
}

/// The line for a signature, with who is to sign.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct SignatureLine {
    pub signer: String,
    pub title: String,
    pub email: String,
    /// For the one who signs.
    pub instructions: String,
    pub comments: bool,
    /// The date is shown beside the signature.
    pub date: bool,
    /// `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}`
    pub id: String,
}

/// The programs for files that Office opens, by the endings of their names,
/// and the content types.
const PROGRAMS: [(&str, &str, &str); 9] = [
    (
        "docx",
        "Word.Document.12",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
    ),
    (
        "docm",
        "Word.DocumentMacroEnabled.12",
        "application/vnd.ms-word.document.macroEnabled.12",
    ),
    (
        "xlsx",
        "Excel.Sheet.12",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    ),
    (
        "xlsm",
        "Excel.SheetMacroEnabled.12",
        "application/vnd.ms-excel.sheet.macroEnabled.12",
    ),
    (
        "xlsb",
        "Excel.SheetBinaryMacroEnabled.12",
        "application/vnd.ms-excel.sheet.binary.macroEnabled.12",
    ),
    (
        "pptx",
        "PowerPoint.Show.12",
        "application/vnd.openxmlformats-officedocument.presentationml.presentation",
    ),
    (
        "pptm",
        "PowerPoint.ShowMacroEnabled.12",
        "application/vnd.ms-powerpoint.presentation.macroEnabled.12",
    ),
    (
        "ppsx",
        "PowerPoint.SlideShow.12",
        "application/vnd.openxmlformats-officedocument.presentationml.slideshow",
    ),
    (
        "sldx",
        "PowerPoint.Slide.12",
        "application/vnd.openxmlformats-officedocument.presentationml.slide",
    ),
];

/// The program and the content type of a file with this ending.
pub fn embedded_kind(ending: &str) -> Option<(&'static str, &'static str)> {
    let known = PROGRAMS.iter().find(|p| p.0.eq_ignore_ascii_case(ending))?;
    Some((known.1, known.2))
}

/// How the name of a file of this content type ends.
pub fn embedded_ending(content_type: &str) -> Option<&'static str> {
    let known = PROGRAMS
        .iter()
        .find(|p| p.2.eq_ignore_ascii_case(content_type))?;
    Some(known.0)
}
