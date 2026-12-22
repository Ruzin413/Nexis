//! Spelling and writing help for English (US and UK) and Nepali.
//!
//! - [`Checker`] finds the problems of one paragraph and suggests words.
//! - [`hyphenate`] says where a word may be broken at the end of a line.
//! - [`AutoCorrect`] says what to replace while somebody types.
//! - [`synonyms`] is the thesaurus.
//!
//! Everything is `Send + Sync`. A language is read on its first use.

mod autocorrect;
mod check;
#[doc(hidden)]
pub mod data;
#[doc(hidden)]
pub mod dawg;
mod english;
#[doc(hidden)]
pub mod fuzzy;
mod grammar;
mod hyphen;
mod language;
#[doc(hidden)]
pub mod letters;
#[doc(hidden)]
pub mod nepali;
mod thesaurus;
#[doc(hidden)]
pub mod token;

pub use autocorrect::{AutoCorrect, Correction, Rule};
pub use check::{Checker, Problem, ProblemKind, Settings};
pub use hyphen::{Hyphenation, hyphenate};
pub use language::{Language, Run, RunLanguage};
pub use thesaurus::{Meaning, PartOfSpeech, synonyms};
