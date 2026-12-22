//! Spelling and writing help for English (US and UK) and Nepali.

#[doc(hidden)]
pub mod dawg;
#[doc(hidden)]
pub mod fuzzy;
mod language;
#[doc(hidden)]
pub mod letters;
#[doc(hidden)]
pub mod nepali;
#[doc(hidden)]
pub mod token;

pub use language::{Language, Run, RunLanguage};
