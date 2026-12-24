//! The text of a paragraph from its lines.

use std::collections::HashSet;
use std::sync::Arc;

use ed_model::doc::{LINE_BREAK, TabAlign, TabLeader, TabStop};

use crate::layout::{Line, Run};
use crate::page::{Extras, Look};
use crate::para::{Align, Para};

/// Text with one look.
#[derive(Clone, Debug)]
pub struct Bit {
    pub text: String,
    pub look: Arc<Look>,
    pub extras: Extras,
}

#[derive(Default)]
pub struct Text {
    pub bits: Vec<Bit>,
    pub tabs: Vec<TabStop>,
}

/// The words of the document, for telling hyphens that belong to a word from
/// those that only divide it.
pub struct Words {
    known: HashSet<String>,
    /// The program that made the file does not divide words.
    keeps_hyphens: bool,
}

fn is_hyphen(c: char) -> bool {
    matches!(c, '-' | '\u{2010}' | '\u{AD}')
}

fn bare(word: &str) -> String {
    let word = word.trim_matches(|c: char| !c.is_alphanumeric());
    word.replace('\u{2010}', "-").to_lowercase()
}

impl Words {
    pub fn new(keeps_hyphens: bool) -> Self {
        Self {
            known: HashSet::new(),
            keeps_hyphens,
        }
    }

    pub fn add(&mut self, line: &Line) {
        let text = line.text();
        for word in text.split_whitespace() {
            // The end of the line may be half a word.
            if !word.ends_with(is_hyphen) {
                let word = bare(word);
                if !word.is_empty() && !self.known.contains(&word) {
                    self.known.insert(word);
                }
            }
        }
    }

    /// Whether the hyphen between these stays.
    fn keeps(&self, before: &str, after: &str) -> bool {
        let start = before.rsplit(char::is_whitespace).next().unwrap_or("");
        let start = start.trim_end_matches(is_hyphen);
        let end = after.split_whitespace().next().unwrap_or("");
        if !end.chars().next().is_some_and(char::is_lowercase) || start.contains('-') {
            return true;
        }
        let (start, end) = (bare(start), bare(end));
        if self.known.contains(&format!("{start}{end}")) {
            return false;
        }
        self.known.contains(&format!("{start}-{end}")) || self.keeps_hyphens
    }
}

/// Whether words in this script stand without spaces.
fn is_dense(c: char) -> bool {
    matches!(c, '\u{3000}'..='\u{30FF}' | '\u{3400}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}'
        | '\u{FF00}'..='\u{FFEF}')
}

impl Text {
    fn push(&mut self, run: &Run) {
        match self.bits.last_mut() {
            Some(last) if last.look == run.look && last.extras == run.extras => {
                last.text.push_str(&run.text);
            }
            _ => self.bits.push(Bit {
                text: run.text.clone(),
                look: run.look.clone(),
                extras: run.extras,
            }),
        }
    }

    /// Adds a character to what is there, or in front of `next`.
    fn push_char(&mut self, c: char) {
        // A space behind a small raised or lowered letter is as wide as all.
        let plain = self
            .bits
            .last()
            .filter(|last| c == ' ' && last.extras.rise != 0);
        let plain = plain.and_then(|_| self.bits.iter().rfind(|bit| bit.extras.rise == 0));
        if let Some(look) = plain.map(|bit| bit.look.clone()) {
            self.bits.push(Bit {
                text: c.into(),
                look,
                extras: Extras::default(),
            });
        } else if let Some(last) = self.bits.last_mut() {
            last.text.push(c);
        }
    }

    fn last_char(&self) -> Option<char> {
        self.bits.last()?.text.chars().next_back()
    }

    /// The text of a paragraph between `sides` of its column.
    pub fn of(para: &Para, sides: (f32, f32), words: &Words) -> Self {
        let mut out = Self::default();
        let count = para.lines.len();
        for (index, line) in para.lines.iter().enumerate() {
            let is_wide = para.align == Align::Justify && index + 1 < count;
            if index > 0 {
                let above = &para.lines[index - 1];
                if para.is_broken(above, line, sides) {
                    out.push_char(LINE_BREAK);
                } else {
                    out.next_line(above, line, words);
                }
            }
            let mut end = 0.0;
            for (at, chunk) in line.chunks.iter().enumerate() {
                if at > 0 {
                    let is_label = at == 1 && index == 0 && para.label.is_some();
                    if chunk.x0 - end > chunk.size * 1.6 && !is_wide && !is_label {
                        let is_last = at + 1 == line.chunks.len();
                        let is_right = is_last && (chunk.x1 - sides.1).abs() < 2.0;
                        out.push_tab(
                            if is_right { chunk.x1 } else { chunk.x0 } - sides.0,
                            is_right,
                        );
                    } else if chunk.is_apart(end) && out.last_char() != Some(' ') {
                        out.push_char(' ');
                    }
                }
                chunk.runs.iter().for_each(|run| out.push(run));
                end = chunk.x1.max(end);
            }
        }
        // Lines that are filled by moving letters apart say nothing.
        let mut spacings = out.bits.iter().map(|bit| bit.extras.spacing);
        let first = spacings.next();
        if para.align == Align::Justify || spacings.any(|own| Some(own) != first) {
            for bit in &mut out.bits {
                bit.extras.spacing = 0;
            }
        }
        out.replace_dots(sides.1 - sides.0);
        if count == 1 {
            out.replace_open(para.lines[0].x1 - sides.0);
        }
        out
    }

    fn push_tab(&mut self, at: f32, is_right: bool) {
        self.push_char('\t');
        let align = if is_right {
            TabAlign::Right
        } else {
            TabAlign::Left
        };
        self.add_stop(at, align, TabLeader::None);
    }

    fn add_stop(&mut self, at: f32, align: TabAlign, leader: TabLeader) {
        let pos = crate::build::twips(at);
        if pos <= 0 || self.tabs.len() >= 60 {
            return;
        }
        match self
            .tabs
            .iter_mut()
            .find(|stop| (stop.pos - pos).abs() < 40)
        {
            Some(stop) => stop.leader = leader,
            None => self.tabs.push(TabStop { pos, align, leader }),
        }
    }

    fn next_line(&mut self, above: &Line, line: &Line, words: &Words) {
        let last = self.last_char();
        let first = line.chunks.first().and_then(|chunk| chunk.runs.first());
        let first = first.and_then(|run| run.text.chars().next());
        if last.is_some_and(is_hyphen) {
            let before = above.text();
            let is_word = before.chars().rev().nth(1).is_some_and(char::is_alphabetic);
            let is_cut = last == Some('\u{AD}') || is_word && !words.keeps(&before, &line.text());
            if is_cut && let Some(last) = self.bits.last_mut() {
                last.text.pop();
            }
            if is_word || last == Some('\u{AD}') {
                return;
            }
        }
        let is_dense = last.is_some_and(is_dense) && first.is_some_and(is_dense);
        // A dash between two words without spaces has none here either.
        let text = above.text();
        let mut end = text.trim_end().chars().rev();
        let is_dash = end.next().is_some_and(|c| matches!(c, '–' | '—'))
            && end.next().is_some_and(char::is_alphanumeric);
        if !is_dense && !is_dash && last.is_some_and(|c| c != ' ') {
            self.push_char(' ');
        }
    }

    /// Dots that lead to a page number become a tab.
    fn replace_dots(&mut self, width: f32) {
        let is_dot = |c: char| matches!(c, '.' | ' ' | '\t' | '…' | '\u{A0}');
        for bit in 0..self.bits.len() {
            let text = &self.bits[bit].text;
            let mut found = None;
            let mut from = None;
            let mut dots = 0;
            for (at, c) in text.char_indices().chain([(text.len(), 'x')]) {
                if is_dot(c) {
                    from.get_or_insert(at);
                    dots += usize::from(c == '.') + 3 * usize::from(c == '…');
                } else {
                    if let Some(from) = from.take().filter(|_| dots >= 6) {
                        found = Some(from..at);
                    }
                    dots = 0;
                }
            }
            if let Some(range) = found {
                self.bits[bit].text.replace_range(range, "\t");
                self.tabs.clear();
                self.add_stop(width, TabAlign::Right, TabLeader::Dot);
                // The rest of the dots may have another look.
                if let Some(next) = self.bits.get_mut(bit + 1) {
                    let rest = next.text.trim_start_matches(is_dot).len();
                    next.text.drain(..next.text.len() - rest);
                }
                break;
            }
        }
        self.bits.retain(|bit| !bit.text.is_empty());
    }

    /// A line to write on at the end becomes a tab that draws one.
    fn replace_open(&mut self, end: f32) {
        let Some(last) = self.bits.last_mut() else {
            return;
        };
        let text = last.text.trim_end();
        let rest = text.trim_end_matches('_').len();
        if text.len() - rest < 10 {
            return;
        }
        last.text.truncate(rest);
        last.text.push('\t');
        self.add_stop(end, TabAlign::Left, TabLeader::Underscore);
    }

    /// Takes the first bytes off: the label of a list.
    pub fn cut(&mut self, mut len: usize) -> Vec<Bit> {
        let mut out = Vec::new();
        while len > 0 && !self.bits.is_empty() {
            let bit = &mut self.bits[0];
            if bit.text.len() <= len {
                len -= bit.text.len();
                out.push(self.bits.remove(0));
            } else {
                let at = (len..bit.text.len()).find(|at| bit.text.is_char_boundary(*at));
                let mut cut = bit.clone();
                cut.text = bit.text.drain(..at.unwrap_or(bit.text.len())).collect();
                out.push(cut);
                len = 0;
            }
        }
        if let Some(bit) = self.bits.first_mut() {
            let rest = bit.text.trim_start_matches([' ', '\t']).len();
            bit.text.drain(..bit.text.len() - rest);
        }
        out
    }
}
