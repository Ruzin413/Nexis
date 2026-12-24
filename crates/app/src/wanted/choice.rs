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

/// Said wherever certain real people or events could be painted.
pub const INVENTED: &str = "Not a real photo: faces will be invented";

/// The sources in the order they are offered: of what is real a photo first.
pub fn order(wish: &PictureWish) -> [Source; 4] {
    match wish.real {
        true => [Source::Photo, Source::Mine, Source::Icon, Source::Painted],
        false => Source::ALL,
    }
}

/// The source that fits a picture best, and why in a few words.
pub fn advice(wish: &PictureWish) -> (Source, &'static str) {
    match wish.kind {
        _ if wish.real => (Source::Photo, "The usual choice for real people and events"),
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
    /// Several were painted: the user takes one.
    Tries(Vec<String>),
    /// It is in its place; what came, in words. The user has not said yet
    /// that it is the right one.
    Done(String),
    /// The user is content with it.
    Kept(String),
    Failed(String),
    /// This very picture stands in the file already, there. The user says
    /// whether it is to come twice.
    Twice(String),
    /// The user does not want one here.
    Away,
}

impl State {
    pub fn is_open(&self) -> bool {
        !matches!(self, State::Kept(_) | State::Away)
    }

    /// Whether there is no picture for it yet, and one is wanted.
    pub fn lacks(&self) -> bool {
        self.is_open() && !matches!(self, State::Done(_))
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
    /// Said above what there is to choose from.
    pub note: Option<String>,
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

    /// How many are still without a picture.
    pub fn lacking(&self) -> usize {
        self.list.iter().filter(|l| l.state.lacks()).count()
    }

    /// Those that another one's source can be taken for as well.
    pub fn rest(&self, id: u64) -> Vec<u64> {
        let waits = |l: &&Line| l.id != id && matches!(l.state, State::Ask | State::Price);
        self.list.iter().filter(waits).map(|l| l.id).collect()
    }

    /// The one to go on with after another: the next that is not finished,
    /// from the first again after the last.
    pub fn after(&self, id: u64) -> Option<u64> {
        let at = self
            .list
            .iter()
            .position(|l| l.id == id)
            .map_or(0, |i| i + 1);
        let (before, behind) = self.list.split_at(at.min(self.list.len()));
        let mut all = behind.iter().chain(before);
        all.find(|l| l.state.is_open()).map(|l| l.id)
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
                wider: Vec::new(),
                kind,
                real: false,
            },
            ratio: 1.5,
            source: None,
            state: State::Ask,
            change: String::new(),
            note: None,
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
        // It is there, and the user has the last word.
        assert!(!lines.is_over() && lines.lacking() == 0);
        lines.get(1).unwrap().state = State::Kept("Painted".into());
        assert!(lines.is_over());
    }

    #[test]
    fn after_one_picture_comes_the_next_that_is_not_finished() {
        let mut lines = Lines {
            style: String::new(),
            list: (1..=4).map(|id| line(id, PictureKind::Idea)).collect(),
        };
        lines.get(2).unwrap().state = State::Kept("a photo".into());
        lines.get(3).unwrap().state = State::Price;
        assert_eq!(lines.after(1), Some(3));
        assert_eq!(lines.after(4), Some(1));
        assert_eq!((lines.lacking(), lines.rest(1)), (3, vec![3, 4]));
        for id in [1, 3, 4] {
            lines.get(id).unwrap().state = State::Away;
        }
        assert_eq!(lines.after(2), None);
    }

    #[test]
    fn real_people_get_a_photo_first() {
        let mut beatles = line(1, PictureKind::Idea).wish;
        beatles.real = true;
        assert_eq!(advice(&beatles).0, Source::Photo);
        assert_eq!(order(&beatles)[0], Source::Photo);
        let mut all = order(&beatles).to_vec();
        all.sort_by_key(|s| Source::ALL.iter().position(|a| a == s));
        assert_eq!(all, Source::ALL);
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
