//! What is asked for each picture and what the user answered. Works without
//! a window.

use ed_ai_client::Photo;
use ed_ai_tools::{PictureKind, PictureWish};
use ed_shapes::Icon;

/// Where a picture may come from, in the order of the keys 1 to 4.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    Mine,
    Icon,
    Photo,
    Painted,
}

impl Source {
    pub const ALL: [Source; 4] = [Source::Mine, Source::Icon, Source::Photo, Source::Painted];

    pub fn name(self) -> &'static str {
        match self {
            Source::Mine => "My picture",
            Source::Icon => "Icon or drawing",
            Source::Photo => "Free photo",
            Source::Painted => "Painted by AI",
        }
    }
}

/// The source that fits a picture best, and why in a few words.
pub fn advice(wish: &PictureWish) -> (Source, &'static str) {
    match wish.kind {
        PictureKind::Real => (Source::Photo, "real things look best as a photo"),
        PictureKind::Idea => (Source::Painted, "an idea or a mood can be painted"),
        PictureKind::Symbol => (Source::Icon, "a plain sign says it best"),
    }
}

/// Icons for some words: those that have all of them, else the best one of
/// each word in turn.
pub fn icons_for(words: &str, most: usize) -> Vec<&'static Icon> {
    // They say how many or how, not what.
    const EMPTY: [&str; 22] = [
        "a", "an", "the", "of", "on", "in", "at", "to", "and", "or", "with", "over", "two",
        "three", "four", "five", "small", "large", "big", "young", "fresh", "new",
    ];
    let mut found = ed_shapes::find_icons(words);
    if found.is_empty() {
        let words = words.to_lowercase();
        let words = words.split_whitespace().filter(|w| !EMPTY.contains(w));
        let lists: Vec<Vec<&'static Icon>> = words.map(ed_shapes::find_icons).collect();
        let longest = lists.iter().map(Vec::len).max().unwrap_or(0).min(most);
        for icon in (0..longest).flat_map(|n| lists.iter().filter_map(move |l| l.get(n))) {
            if !found.iter().any(|f| f.name == icon.name) {
                found.push(icon);
            }
        }
    }
    found.truncate(most);
    found
}

/// Where one picture stands.
#[derive(Clone, Debug)]
pub enum State {
    /// The user has not said yet where it comes from.
    Ask,
    /// The user has not said what it shows.
    Words,
    /// Pictures of the file to choose from.
    Mine(Vec<String>),
    /// Something is under way, in words.
    Busy(&'static str),
    /// Photos to choose from.
    Photos(Vec<Photo>),
    Icons(Vec<&'static Icon>),
    /// Ready to be painted once the user agrees to the price.
    Price,
    /// It is in its place; what came, in words.
    Done(String),
    Failed(String),
    /// The user does not want one here.
    Away,
}

impl State {
    pub fn is_open(&self) -> bool {
        !matches!(self, State::Done(_) | State::Away)
    }
}

#[derive(Clone, Debug)]
pub struct Line {
    pub id: u64,
    pub wish: PictureWish,
    /// Width by height of its place.
    pub ratio: f64,
    pub source: Option<Source>,
    pub state: State,
    /// What the user wants different when it is painted again.
    pub change: String,
}

/// All pictures asked for together.
#[derive(Clone, Debug, Default)]
pub struct Lines {
    /// One look for all of them.
    pub style: String,
    pub list: Vec<Line>,
}

impl Lines {
    pub fn get(&mut self, id: u64) -> Option<&mut Line> {
        self.list.iter_mut().find(|l| l.id == id)
    }

    /// The first the user has not answered.
    pub fn next(&self) -> Option<u64> {
        let open = |l: &&Line| matches!(l.state, State::Ask);
        self.list.iter().find(open).map(|l| l.id)
    }

    pub fn unanswered(&self) -> usize {
        let open = |l: &&Line| matches!(l.state, State::Ask);
        self.list.iter().filter(open).count()
    }

    /// Those waiting for the user's yes to their price.
    pub fn to_paint(&self) -> Vec<u64> {
        let waits = |l: &&Line| matches!(l.state, State::Price);
        self.list.iter().filter(waits).map(|l| l.id).collect()
    }

    pub fn is_over(&self) -> bool {
        self.list.iter().all(|l| !l.state.is_open())
    }
}

/// What is asked of an image model: what the picture shows, its mood, the
/// look all share, and what the user wants different.
pub fn prompt(line: &Line, style: &str) -> String {
    let w = &line.wish;
    let mut out = format!("{}.", w.shows.trim_end_matches('.'));
    for (name, text) in [
        ("Mood", w.mood.as_str()),
        ("Style", style),
        ("Important", line.change.as_str()),
    ] {
        if !text.trim().is_empty() {
            out.push_str(&format!(" {name}: {}.", text.trim().trim_end_matches('.')));
        }
    }
    out.push_str(" No text, letters, logos or watermarks in the picture.");
    out
}

/// What some pictures cost together, in words.
pub fn price_words(count: usize, each: Option<f64>) -> String {
    let what = match count {
        1 => "1 picture".to_owned(),
        n => format!("{n} pictures"),
    };
    match each {
        Some(p) => {
            let all = crate::ai::settings::dollars(p * count as f64);
            format!("{what}, about {all}")
        }
        None => format!("{what}, price not known"),
    }
}

/// Whether so much may still be spent on a file. A price that is not known
/// does not count against it: the user says yes to each such.
pub fn within(limit: f64, spent: f64, count: usize, each: Option<f64>) -> bool {
    each.is_none_or(|p| spent + p * count as f64 <= limit + 1e-9)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed_ai_tools::WishPlace;

    fn line(id: u64, kind: PictureKind) -> Line {
        Line {
            id,
            wish: PictureWish {
                place: WishPlace::Block(1),
                ratio: 1.5,
                shows: "Two hands plant a tree.".into(),
                why: String::new(),
                mood: "hopeful".into(),
                alt: String::new(),
                search: "tree".into(),
                kind,
            },
            ratio: 1.5,
            source: None,
            state: State::Ask,
            change: String::new(),
        }
    }

    #[test]
    fn the_best_source_follows_what_is_shown() {
        let source = |kind| advice(&line(1, kind).wish).0;
        assert_eq!(source(PictureKind::Real), Source::Photo);
        assert_eq!(source(PictureKind::Idea), Source::Painted);
        assert_eq!(source(PictureKind::Symbol), Source::Icon);
    }

    #[test]
    fn nothing_is_painted_before_its_price_is_agreed() {
        let mut lines = Lines {
            style: "watercolor".into(),
            list: vec![line(1, PictureKind::Idea), line(2, PictureKind::Real)],
        };
        assert_eq!((lines.next(), lines.unanswered()), (Some(1), 2));
        lines.get(1).unwrap().state = State::Price;
        assert_eq!((lines.next(), lines.to_paint()), (Some(2), vec![1]));
        lines.get(2).unwrap().state = State::Away;
        assert!(!lines.is_over());
        lines.get(1).unwrap().state = State::Done("Painted".into());
        assert!(lines.is_over());
    }

    #[test]
    fn icons_show_what_is_meant() {
        let names =
            |words: &str| -> Vec<&str> { icons_for(words, 12).iter().map(|i| i.name).collect() };
        let first = names("Two hands plant a small tree");
        assert!(
            first[..4].iter().any(|n| n.starts_with("tree")),
            "{first:?}"
        );
        assert!(!first.contains(&"moped") && first.len() == 12, "{first:?}");
        assert_eq!(names("house")[0], "house");
        assert!(names("a the two").is_empty() && names("qqqq").is_empty());
    }

    #[test]
    fn prompts_and_prices_in_words() {
        let mut l = line(1, PictureKind::Idea);
        l.change = "a boy and his grandmother".into();
        assert_eq!(
            prompt(&l, "calm watercolor"),
            "Two hands plant a tree. Mood: hopeful. Style: calm watercolor. Important: a boy and his grandmother. No text, letters, logos or watermarks in the picture."
        );
        assert_eq!(price_words(5, Some(0.01)), "5 pictures, about $0.05");
        assert_eq!(price_words(1, None), "1 picture, price not known");
        assert!(within(0.5, 0.45, 5, Some(0.01)));
        assert!(!within(0.5, 0.46, 5, Some(0.01)));
        assert!(within(0.5, 9.0, 1, None));
    }
}
