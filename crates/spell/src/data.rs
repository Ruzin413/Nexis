//! The word lists that are built in.

use std::sync::OnceLock;

#[derive(Clone, Copy)]
pub struct Files {
    pub english: &'static [u8],
    pub nepali: &'static [u8],
    pub nepali_verbs: &'static [u8],
}

static FILES: OnceLock<Files> = OnceLock::new();

pub fn files() -> Files {
    *FILES.get_or_init(|| Files {
        english: include_bytes!("../data/en.dawg"),
        nepali: include_bytes!("../data/ne.dawg"),
        nepali_verbs: include_bytes!("../data/ne-verbs.dawg"),
    })
}

/// Other files than the built-in ones, before the first use: for measuring new
/// data without a new build.
pub fn replace(files: Files) {
    let _ = FILES.set(files);
}
