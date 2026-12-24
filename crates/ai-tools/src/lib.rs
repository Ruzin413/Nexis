//! Tools for the AI on spreadsheets, documents and presentations: their JSON
//! schemas, their execution against `ed_model`, and a [`Session`] that runs them through
//! `ed_ai_client`. See Plan.md, section 6.
//!
//! Reading tools run at once. Editing tools only add suggestions; the user's
//! file changes only when the app accepts one. How a request sees its own
//! proposals is described in [`tools`].

mod address;
mod args;
mod cell_format;
mod content;
mod describe;
mod files;
mod formula;
pub mod maker;
mod names;
pub mod pdf;
mod prompt;
mod recalc;
mod rewrite;
mod session;
pub mod slides;
pub mod tools;
mod wishes;
pub mod word;

pub use address::{
    Range, area_name, cell_name, find_sheet, parse_cell, parse_range, quote_sheet, range_name,
};
pub use describe::{describe_call, describe_slides_call, describe_word_call};
pub use files::{GivenFile, MAX_FILE_TEXT};
pub use formula::{check_formula, rewrite_formula};
pub use maker::{TEMPLATE_PROMPT, TemplateEyes, TemplateMaker};
pub use names::{cell_title, row_title};
pub use pdf::{
    PDF_SYSTEM_PROMPT, PdfRequest, PdfSource, PdfTools, describe_pdf_call, pdf_definitions,
};
pub use prompt::{
    DocumentRule, SLIDES_SYSTEM_PROMPT, SYSTEM_PROMPT, WORD_SYSTEM_PROMPT, request_message,
    request_text,
};
pub use rewrite::{TextEdit, diff_words};
pub use session::{
    Request, Selection, Session, SessionEvent, SessionSummary, SlideHelp, SlidesRequest,
    WordRequest, utc_now,
};
pub use slides::{
    Dressed, Seen, SlideEyes, SlideTools, TemplateAbout, TemplateShelf, by_slide,
    slide_definitions, slides_of,
};
pub use tools::{
    ColumnMatch, DashPart, Dashboard, MakePivot, MakeTable, PartKind, PivotValueOf, PrintArgs,
    Proposal, ScenarioOf, SheetHands, SheetLayout, SheetLooks, SheetMatch, SheetSeen, SheetTask,
    SheetWorked, TOOL_NAMES, Tools, TotalOf, definitions,
};
pub use wishes::{MOST_WISHES, PictureKind, PictureWish, WishPlace, Wishes};
pub use word::{
    DesignTask, LayoutTask, Line, Looks, Match, Numbers, ObjectKind, ObjectTask, PageTask,
    PagesSeen, TableTask, WordHands, WordSelection, WordTask, WordTools, Worked, word_definitions,
};
