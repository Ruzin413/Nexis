use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Language {
    EnglishUs,
    EnglishUk,
    Nepali,
}

impl Language {
    pub const ALL: [Language; 3] = [Self::EnglishUs, Self::EnglishUk, Self::Nepali];

    /// The language of a tag such as `en-US`, `en_GB` or `ne-NP`; `None` for
    /// one we have no dictionary for.
    pub fn from_tag(tag: &str) -> Option<Self> {
        let tag = tag.trim().replace('_', "-").to_ascii_lowercase();
        Some(match tag.as_str() {
            "en" | "en-us" => Self::EnglishUs,
            "en-gb" | "en-uk" | "en-au" | "en-nz" | "en-ie" | "en-za" | "en-in" => Self::EnglishUk,
            "ne" | "ne-np" | "ne-in" => Self::Nepali,
            _ => return None,
        })
    }

    pub fn tag(self) -> &'static str {
        match self {
            Self::EnglishUs => "en-US",
            Self::EnglishUk => "en-GB",
            Self::Nepali => "ne-NP",
        }
    }

    /// The name to show in a list of languages.
    pub fn name(self) -> &'static str {
        match self {
            Self::EnglishUs => "English (United States)",
            Self::EnglishUk => "English (United Kingdom)",
            Self::Nepali => "Nepali (नेपाली)",
        }
    }

    pub fn is_english(self) -> bool {
        self != Self::Nepali
    }
}

/// What is known about the language of a piece of text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum RunLanguage {
    /// Nothing is known: the script of each word decides.
    #[default]
    Auto,
    /// Words in the other script are still checked in their own language, so
    /// `en-US` on Nepali text, as files often have it, does no harm.
    Is(Language),
    /// A language without a dictionary, or "do not check": left alone.
    Other,
}

impl RunLanguage {
    /// Reads the tag of a file; an empty one means [`RunLanguage::Auto`].
    pub fn from_tag(tag: &str) -> Self {
        if tag.trim().is_empty() {
            return Self::Auto;
        }
        Language::from_tag(tag).map_or(Self::Other, Self::Is)
    }
}

/// The language of a byte range of the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub range: Range<usize>,
    pub language: RunLanguage,
}
