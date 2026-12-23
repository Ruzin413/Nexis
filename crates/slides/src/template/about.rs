//! What a template is for, in words, and the one place that knows all
//! templates.

use std::fmt;

use ed_model::slides::Presentation;
use ed_pptx::{PptxFile, Properties};
use serde::{Deserialize, Serialize};

/// Most characters of [`About::description`].
pub const MOST_DESCRIPTION: usize = 300;
/// Most entries of [`About::good_for`].
pub const MOST_USES: usize = 8;
/// Most characters of [`About::look`].
pub const MOST_LOOK: usize = 80;
/// Most characters of a name or of one use.
const MOST_NAME: usize = 80;

/// What a template says about itself. In the file it stands where Office
/// keeps such things: title, comments, tags, language and category.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct About {
    pub name: String,
    /// One or two plain sentences: what it is for, and for whom.
    pub description: String,
    /// Short uses such as "wedding", "thesis" or "pitch to investors".
    pub good_for: Vec<String>,
    /// "en", "ne", or empty for any.
    pub language: String,
    /// A few words: "calm, dark green, serif".
    pub look: String,
}

fn short(text: &str, most: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(most) {
        Some((end, _)) => line[..end].trim_end().to_owned(),
        None => line,
    }
}

impl About {
    /// The same within its limits, on one line each.
    pub fn tidy(&self) -> About {
        let uses = self.good_for.iter().map(|u| short(u, MOST_NAME));
        let language = self.language.trim().to_lowercase();
        let language = language.split(['-', '_']).next().unwrap_or_default();
        About {
            name: short(&self.name, MOST_NAME),
            description: short(&self.description, MOST_DESCRIPTION),
            good_for: uses.filter(|u| !u.is_empty()).take(MOST_USES).collect(),
            language: match language {
                "en" | "ne" => language.to_owned(),
                _ => String::new(),
            },
            look: short(&self.look, MOST_LOOK),
        }
    }

    /// What the file says; one that has no title gets `name`, and what it
    /// leaves out stays empty.
    pub fn of_file(file: &PptxFile, name: &str) -> About {
        About::of_properties(file.properties(), name)
    }

    /// The same for files of all kinds.
    pub fn of_properties(p: Properties, name: &str) -> About {
        let title = match p.title.trim() {
            // PowerPoint puts this into files that nobody has named.
            "" | "PowerPoint Presentation" => name.to_owned(),
            _ => p.title,
        };
        let uses = p.keywords.split([';', ',']).map(str::to_owned);
        About {
            name: title,
            description: p.description,
            good_for: uses.collect(),
            language: p.language,
            look: p.category,
        }
        .tidy()
    }

    /// Writes it into the file.
    pub fn put_in(&self, file: &mut PptxFile) -> Result<(), ed_pptx::Error> {
        file.set_properties(&self.to_properties())
    }

    pub fn to_properties(&self) -> Properties {
        let a = self.tidy();
        Properties {
            title: a.name,
            description: a.description,
            // Office parts tags by semicolons.
            keywords: a.good_for.join("; "),
            category: a.look,
            language: a.language,
        }
    }

    /// Whether all words of `text` are somewhere in it.
    pub fn has_words(&self, text: &str) -> bool {
        let all = [&self.name, &self.description, &self.look];
        let all = all.into_iter().chain(&self.good_for);
        let all = all.map(|t| t.to_lowercase()).collect::<Vec<_>>();
        let text = text.to_lowercase();
        let mut words = text.split_whitespace();
        words.all(|w| all.iter().any(|t| t.contains(w)))
    }
}

/// Names a template for as long as it is there.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct TemplateId(pub String);

impl fmt::Display for TemplateId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Why a template could not be used or kept; written for the user.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum TemplateError {
    #[error("There is no template {0}.")]
    Unknown(TemplateId),
    #[error("{0}")]
    Failed(String),
}

/// All templates: those of Nexis and the user's own.
pub trait Templates {
    fn list(&self) -> Vec<(TemplateId, About)>;
    /// A new presentation made from it.
    fn make(&self, id: &TemplateId) -> Result<Presentation, TemplateError>;
    /// Keeps `pres` among the user's own templates.
    fn save(&self, about: About, pres: &Presentation) -> Result<TemplateId, TemplateError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wedding() -> About {
        About {
            name: "Wedding & निम्तो".into(),
            description: "For the evening of a wedding: program, families and thanks.".into(),
            good_for: vec!["wedding".into(), "engagement".into()],
            language: "ne".into(),
            look: "festive, red and gold".into(),
        }
    }

    #[test]
    fn it_stays_in_the_file() {
        let (pres, mut file) = ed_pptx::blank().unwrap();
        wedding().put_in(&mut file).unwrap();
        let bytes = file.save(&pres).unwrap();
        let (_, mut back) = ed_pptx::open(&bytes).unwrap();
        assert_eq!(About::of_file(&back, "file name"), wedding());
        // Written again it replaces the old one.
        let plain = About {
            name: "Plain".into(),
            ..About::default()
        };
        plain.put_in(&mut back).unwrap();
        assert_eq!(About::of_file(&back, "file name"), plain);
    }

    #[test]
    fn a_file_that_says_nothing_has_its_name() {
        let (_, file) = ed_pptx::blank().unwrap();
        let about = About::of_file(&file, "Our colors");
        assert_eq!(about.name, "Our colors");
        assert_eq!(about.description, "");
        assert!(about.good_for.is_empty());
    }

    #[test]
    fn it_is_kept_within_its_limits() {
        let long = About {
            name: "  A\nname ".into(),
            description: "क".repeat(1000),
            good_for: (0..20).map(|n| format!("use {n}")).collect(),
            language: "en-US".into(),
            look: "x".repeat(200),
        }
        .tidy();
        assert_eq!(long.name, "A name");
        assert_eq!(long.description.chars().count(), 300);
        assert_eq!(long.good_for.len(), 8);
        assert_eq!(long.language, "en");
        assert_eq!(long.look.len(), 80);
    }

    #[test]
    fn it_is_found_by_any_of_its_words() {
        assert!(wedding().has_words("GOLD evening"));
        assert!(wedding().has_words("निम्तो"));
        assert!(wedding().has_words(""));
        assert!(!wedding().has_words("gold thesis"));
    }
}
