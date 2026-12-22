//! What a document cites: books, articles and pages of the web.

use super::*;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub enum SourceKind {
    #[default]
    Book,
    BookSection,
    JournalArticle,
    /// In a newspaper or magazine.
    PeriodicalArticle,
    ConferencePaper,
    Report,
    WebPage,
    Film,
    Interview,
    Misc,
    /// Any other, by its name in files.
    Other(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct Person {
    pub last: String,
    pub first: String,
    pub middle: String,
}

/// A year, month and day as people wrote them; what is not known is empty.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct SourceDate {
    pub year: String,
    /// A number or a name.
    pub month: String,
    pub day: String,
}

/// Something that the text cites. What is not known is empty.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct Source {
    /// Names it in citations, such as `Smi20`.
    pub tag: String,
    pub kind: SourceKind,
    pub authors: Vec<Person>,
    /// An institution as the author, instead of people.
    pub group: String,
    pub editors: Vec<Person>,
    pub title: String,
    /// What it is part of: the book, journal, conference or web site.
    pub within: String,
    pub date: SourceDate,
    pub city: String,
    /// Or the institution of a report.
    pub publisher: String,
    pub edition: String,
    pub volume: String,
    pub issue: String,
    pub pages: String,
    pub url: String,
    pub doi: String,
    /// When a page of the web was looked at.
    pub accessed: SourceDate,
    /// The markup of what else the file says about it.
    pub rest: Arc<str>,
}

impl Person {
    pub fn new(last: &str, first: &str) -> Self {
        Person {
            last: last.trim().into(),
            first: first.trim().into(),
            middle: String::new(),
        }
    }

    /// People as typed: `Rai, Asha; Smith, John A.` or `Asha Rai and John
    /// A. Smith`.
    pub fn list(text: &str) -> Vec<Person> {
        let text = text
            .replace('\n', ";")
            .replace(" & ", ";")
            .replace(" र ", ";");
        let text = text.replace(" and ", ";");
        let mut out = Vec::new();
        for name in text.split(';') {
            let name = name.trim().trim_matches(',').trim();
            if name.is_empty() {
                continue;
            }
            let (last, given) = match name.split_once(',') {
                Some((last, given)) => (last.trim(), given.trim()),
                None => match name.rsplit_once(char::is_whitespace) {
                    Some((given, last)) => (last, given.trim()),
                    None => (name, ""),
                },
            };
            let (first, middle) = match given.split_once(char::is_whitespace) {
                Some((first, middle)) => (first, middle.trim()),
                None => (given, ""),
            };
            out.push(Person {
                last: last.into(),
                first: first.into(),
                middle: middle.into(),
            });
        }
        out
    }

    /// As [`Person::list`] reads it.
    pub fn text(people: &[Person]) -> String {
        let one = |p: &Person| {
            let given = [&*p.first, &*p.middle].join(" ");
            match given.trim() {
                "" => p.last.clone(),
                given => format!("{}, {given}", p.last),
            }
        };
        people.iter().map(one).collect::<Vec<_>>().join("; ")
    }
}

impl SourceDate {
    pub fn year(year: &str) -> Self {
        SourceDate {
            year: year.into(),
            ..SourceDate::default()
        }
    }
}

/// How citations and the list of sources are written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum CiteStyle {
    #[default]
    Apa,
    Mla,
    /// With the author and the date in the text.
    Chicago,
}

impl CiteStyle {
    pub const ALL: [CiteStyle; 3] = [CiteStyle::Apa, CiteStyle::Mla, CiteStyle::Chicago];

    pub fn name(self) -> &'static str {
        match self {
            CiteStyle::Apa => "APA",
            CiteStyle::Mla => "MLA",
            CiteStyle::Chicago => "Chicago",
        }
    }
}

impl Doc {
    pub fn source(&self, tag: &str) -> Option<&Source> {
        self.sources
            .iter()
            .find(|s| s.tag.eq_ignore_ascii_case(tag))
    }

    /// A tag for a new source that no other one has: three letters of the
    /// author and two digits of the year.
    pub fn new_source_tag(&self, s: &Source) -> String {
        let who = s.authors.first().map(|p| p.last.as_str());
        let who = who
            .filter(|w| !w.is_empty())
            .unwrap_or(match s.group.as_str() {
                "" => &s.title,
                group => group,
            });
        // Codes of fields are easiest with plain letters.
        let mut tag: String = who
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .take(3)
            .collect();
        if tag.is_empty() {
            tag = "Src".into();
        }
        let year: Vec<char> = s.date.year.chars().filter(char::is_ascii_digit).collect();
        tag.extend(&year[year.len().saturating_sub(2)..]);
        let free = |t: &String| self.source(t).is_none();
        let mut tags = std::iter::once(tag.clone()).chain((1..).map(|i| format!("{tag}{i}")));
        tags.find(free).unwrap_or(tag)
    }
}
