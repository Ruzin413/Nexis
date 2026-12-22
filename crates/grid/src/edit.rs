//! One line of text being edited: in a cell, the formula bar or a sheet tab.
//! Positions are byte offsets on grapheme cluster boundaries; the platform
//! input handler speaks UTF-16, so conversions are here too.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LineEdit {
    pub text: String,
    /// Selected bytes; empty for a caret.
    pub sel: Range<usize>,
    /// The caret is at the start of `sel`.
    pub reversed: bool,
    /// Text an input method is still composing.
    pub marked: Option<Range<usize>>,
    /// Line breaks are kept.
    pub multi: bool,
}

/// Without `multi`, line breaks become spaces: a cell editor holds one line.
fn clean(text: &str, multi: bool) -> String {
    let to = if multi { "\n" } else { " " };
    text.replace("\r\n", to).replace(['\r', '\n'], to)
}

impl LineEdit {
    /// `text` with the caret at its end.
    pub fn new(text: impl Into<String>) -> Self {
        Self::build(&text.into(), false)
    }

    /// Like [`LineEdit::new`], keeping line breaks.
    pub fn with_lines(text: &str) -> Self {
        Self::build(text, true)
    }

    fn build(text: &str, multi: bool) -> Self {
        let text = clean(text, multi);
        let end = text.len();
        LineEdit {
            text,
            sel: end..end,
            reversed: false,
            marked: None,
            multi,
        }
    }

    pub fn cursor(&self) -> usize {
        if self.reversed {
            self.sel.start
        } else {
            self.sel.end
        }
    }

    pub fn move_to(&mut self, at: usize) {
        let at = self.snap(at);
        self.sel = at..at;
        self.reversed = false;
    }

    pub fn select_to(&mut self, at: usize) {
        let at = self.snap(at);
        let anchor = if self.reversed {
            self.sel.end
        } else {
            self.sel.start
        };
        if at < anchor {
            self.sel = at..anchor;
            self.reversed = true;
        } else {
            self.sel = anchor..at;
            self.reversed = false;
        }
    }

    pub fn select_all(&mut self) {
        self.sel = 0..self.text.len();
        self.reversed = false;
    }

    /// Moves or extends to `at`.
    pub fn go(&mut self, at: usize, extend: bool) {
        if extend {
            self.select_to(at)
        } else {
            self.move_to(at)
        }
    }

    /// The nearest grapheme boundary at or before `at`.
    fn snap(&self, at: usize) -> usize {
        if at >= self.text.len() {
            return self.text.len();
        }
        self.text
            .grapheme_indices(true)
            .map(|(i, _)| i)
            .take_while(|&i| i <= at)
            .last()
            .unwrap_or(0)
    }

    pub fn before(&self, at: usize) -> usize {
        self.text[..at]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(i, _)| i)
    }

    pub fn after(&self, at: usize) -> usize {
        self.text[at..]
            .graphemes(true)
            .next()
            .map_or(self.text.len(), |g| at + g.len())
    }

    /// Start of the word before `at`, skipping spaces.
    pub fn word_before(&self, at: usize) -> usize {
        self.text[..at]
            .split_word_bound_indices()
            .rev()
            .find(|(_, w)| !w.trim().is_empty())
            .map_or(0, |(i, _)| i)
    }

    /// End of the word after `at`, skipping spaces.
    pub fn word_after(&self, at: usize) -> usize {
        self.text[at..]
            .split_word_bound_indices()
            .find(|(_, w)| !w.trim().is_empty())
            .map_or(self.text.len(), |(i, w)| at + i + w.len())
    }

    pub fn left(&mut self, extend: bool, word: bool) {
        let at = if !extend && !self.sel.is_empty() && !word {
            self.sel.start
        } else if word {
            self.word_before(self.cursor())
        } else {
            self.before(self.cursor())
        };
        self.go(at, extend);
    }

    pub fn right(&mut self, extend: bool, word: bool) {
        let at = if !extend && !self.sel.is_empty() && !word {
            self.sel.end
        } else if word {
            self.word_after(self.cursor())
        } else {
            self.after(self.cursor())
        };
        self.go(at, extend);
    }

    /// Replaces `range` and puts the caret after the new text.
    pub fn replace(&mut self, range: Range<usize>, text: &str) {
        let text = clean(text, self.multi);
        let start = range.start.min(self.text.len());
        let end = range.end.clamp(start, self.text.len());
        self.text.replace_range(start..end, &text);
        self.marked = None;
        let at = start + text.len();
        self.sel = at..at;
        self.reversed = false;
    }

    /// Types `text` over the selection.
    pub fn insert(&mut self, text: &str) {
        self.replace(self.sel.clone(), text);
    }

    pub fn backspace(&mut self) {
        if self.sel.is_empty() {
            self.sel.start = self.before(self.sel.start);
        }
        self.insert("");
    }

    pub fn delete(&mut self) {
        if self.sel.is_empty() {
            self.sel.end = self.after(self.sel.end);
        }
        self.insert("");
    }

    pub fn selected(&self) -> &str {
        &self.text[self.sel.clone()]
    }

    /// Byte offset of a UTF-16 offset.
    pub fn from_utf16(&self, units: usize) -> usize {
        let mut count = 0;
        for (i, c) in self.text.char_indices() {
            if count >= units {
                return i;
            }
            count += c.len_utf16();
        }
        self.text.len()
    }

    /// UTF-16 offset of a byte offset.
    pub fn to_utf16(&self, at: usize) -> usize {
        self.text[..at.min(self.text.len())]
            .chars()
            .map(char::len_utf16)
            .sum()
    }

    pub fn range_from_utf16(&self, r: &Range<usize>) -> Range<usize> {
        let start = self.from_utf16(r.start);
        start..self.from_utf16(r.end).max(start)
    }

    pub fn range_to_utf16(&self, r: &Range<usize>) -> Range<usize> {
        self.to_utf16(r.start)..self.to_utf16(r.end)
    }

    /// Input-method composition: replaces `range` (UTF-16, or the marked
    /// text, or the selection) and marks the new text; `selected` is
    /// relative to it, in UTF-16.
    pub fn replace_and_mark(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
    ) {
        let range = range
            .map(|r| self.range_from_utf16(&r))
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.sel.clone());
        let text = clean(text, self.multi);
        self.text.replace_range(range.clone(), &text);
        let end = range.start + text.len();
        self.marked = (!text.is_empty()).then_some(range.start..end);
        let base = self.to_utf16(range.start);
        self.sel = match selected {
            Some(s) => {
                let r = self.range_from_utf16(&(base + s.start..base + s.end));
                r.start.min(end)..r.end.min(end)
            }
            None => end..end,
        };
        self.reversed = false;
    }

    /// Replaces `range` (UTF-16, or the marked text, or the selection),
    /// ending any composition.
    pub fn replace_utf16(&mut self, range: Option<Range<usize>>, text: &str) {
        let range = range
            .map(|r| self.range_from_utf16(&r))
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.sel.clone());
        self.replace(range, text);
    }
}
