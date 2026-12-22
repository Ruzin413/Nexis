//! Finding text in all pages: what was found so far, and where to go next.

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::file::PdfFile;
use super::words::{Folded, Words};

/// Matches kept in all; a letter in a large file has more than anyone wants.
const MAX_MATCHES: usize = 100_000;
/// Bytes of page texts kept ready for the next search.
const MAX_KEPT: usize = 48 << 20;
/// How long pages are searched before the window hears of the matches.
const SLICE: Duration = Duration::from_millis(60);

/// The matches on one page: its index and where in its text.
pub type Found = (usize, Vec<Range<usize>>);

/// Page texts made ready for finding.
#[derive(Default)]
struct Kept {
    pages: HashMap<usize, Arc<Folded>>,
    bytes: usize,
}

/// Searches pages; shared with the thread that does it.
#[derive(Clone, Default)]
pub struct Finder {
    kept: Arc<Mutex<Kept>>,
}

impl Finder {
    fn page(&self, file: &PdfFile, page: usize) -> Arc<Folded> {
        let known = |kept: &Mutex<Kept>| kept.lock().ok()?.pages.get(&page).cloned();
        if let Some(text) = known(&self.kept) {
            return text;
        }
        let text = Arc::new(Folded::new(&read_words(file, page).text));
        if let Ok(mut kept) = self.kept.lock()
            && kept.bytes + text.size() <= MAX_KEPT
        {
            kept.bytes += text.size();
            kept.pages.insert(page, text.clone());
        }
        text
    }

    /// Searches from page `next` of the order on for a short while. Returns
    /// the matches by page and how many pages of the order are done.
    pub fn run(
        &self,
        file: &PdfFile,
        needle: &Folded,
        order: impl Fn(usize) -> usize,
        mut next: usize,
    ) -> (Vec<Found>, usize) {
        let start = Instant::now();
        let mut found = Vec::new();
        while next < file.pages.len() && start.elapsed() < SLICE {
            let page = order(next);
            let matches = self.page(file, page).find(needle);
            if !matches.is_empty() {
                found.push((page, matches));
            }
            next += 1;
        }
        (found, next)
    }
}

/// The words of a page; none if it cannot be read.
pub fn read_words(file: &PdfFile, index: usize) -> Words {
    let text = file.document.page(index);
    let text = text.and_then(|page| file.document.page_text(&page));
    match (text, file.pages.get(index)) {
        (Ok(text), Some(place)) => Words::new(&text, place),
        _ => Words::default(),
    }
}

/// The first `limit` matches from the start of the file: the page, and the
/// line around the match.
pub fn find_lines(file: &PdfFile, text: &str, limit: usize) -> Vec<(usize, String)> {
    let needle = Folded::new(text);
    let mut out = Vec::new();
    for page in 0..file.pages.len() {
        let words = read_words(file, page);
        for found in Folded::new(&words.text).find(&needle) {
            if out.len() >= limit {
                return out;
            }
            let line = words.line_at(found.start);
            let end = line.end.max(found.end);
            out.push((page, words.slice(line.start, end).to_owned()));
        }
    }
    out
}

/// One search and what it found.
#[derive(Default)]
pub struct Search {
    pub text: String,
    /// Pages are still being searched.
    pub running: bool,
    matches: BTreeMap<usize, Vec<Range<usize>>>,
    count: usize,
    /// The match shown: its page and place there.
    current: Option<(usize, usize)>,
    /// Matches on the pages before the current one.
    before: usize,
}

impl Search {
    pub fn new(text: &str) -> Self {
        Search {
            text: text.to_owned(),
            running: !text.trim().is_empty(),
            ..Self::default()
        }
    }

    pub fn add(&mut self, page: usize, mut matches: Vec<Range<usize>>) {
        matches.truncate(MAX_MATCHES.saturating_sub(self.count));
        if matches.is_empty() {
            return;
        }
        self.count += matches.len();
        if self.current.is_some_and(|(at, _)| page < at) {
            self.before += matches.len();
        }
        self.matches.insert(page, matches);
    }

    pub fn is_full(&self) -> bool {
        self.count >= MAX_MATCHES
    }

    pub fn on(&self, page: usize) -> &[Range<usize>] {
        self.matches.get(&page).map_or(&[], Vec::as_slice)
    }

    pub fn current(&self) -> Option<(usize, usize)> {
        self.current
    }

    /// Page and place in its text of the current match.
    pub fn place(&self) -> Option<(usize, Range<usize>)> {
        let (page, i) = self.current?;
        Some((page, self.matches.get(&page)?.get(i)?.clone()))
    }

    /// Which match is shown, counted from 1, and how many there are.
    pub fn found(&self) -> Option<(usize, usize)> {
        if self.text.trim().is_empty() {
            return None;
        }
        let at = self.current.map_or(0, |(_, i)| self.before + i + 1);
        Some((at, self.count))
    }

    /// Makes the first match on `page` or after it the current one.
    pub fn start_at(&mut self, page: usize) {
        let first = self.matches.range(page..).next();
        let first = first.or_else(|| self.matches.iter().next());
        self.go(first.map(|(page, _)| (*page, 0)));
    }

    /// The next match, or the one before; around the ends.
    pub fn step(&mut self, forward: bool) {
        let Some((page, i)) = self.current else {
            return;
        };
        let here = self.on(page).len();
        let next = if forward && i + 1 < here {
            Some((page, i + 1))
        } else if !forward && i > 0 {
            Some((page, i - 1))
        } else if forward {
            let after = self.matches.range(page + 1..).next();
            let after = after.or_else(|| self.matches.iter().next());
            after.map(|(page, _)| (*page, 0))
        } else {
            let earlier = self.matches.range(..page).next_back();
            let earlier = earlier.or_else(|| self.matches.iter().next_back());
            earlier.map(|(page, found)| (*page, found.len() - 1))
        };
        self.go(next);
    }

    fn go(&mut self, to: Option<(usize, usize)>) {
        self.current = to;
        let page = to.map_or(0, |(page, _)| page);
        self.before = self
            .matches
            .range(..page)
            .map(|(_, found)| found.len())
            .sum();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_through_matches_and_around() {
        let mut search = Search::new("a");
        assert_eq!(search.found(), Some((0, 0)));
        search.add(4, vec![0..1, 5..6]);
        search.start_at(3);
        assert_eq!(search.found(), Some((1, 2)));
        // Pages before are searched last.
        search.add(1, std::iter::once(2..3).collect());
        assert_eq!(search.found(), Some((2, 3)));
        search.step(true);
        assert_eq!(search.place(), Some((4, 5..6)));
        assert_eq!(search.found(), Some((3, 3)));
        search.step(true);
        assert_eq!(search.place(), Some((1, 2..3)));
        assert_eq!(search.found(), Some((1, 3)));
        search.step(false);
        assert_eq!(search.found(), Some((3, 3)));
        // Nothing after page 9: from the start again.
        search.start_at(9);
        assert_eq!(search.current(), Some((1, 0)));
        assert_eq!(Search::new(" ").found(), None);
    }
}
