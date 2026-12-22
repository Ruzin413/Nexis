//! Finds the words of a [`Dawg`] that are close to a typed one. The distance
//! is a weighted edit distance: 10 is one ordinary slip.

use crate::dawg::{Dawg, Node};

/// Longer words are not searched for.
pub const LONGEST: usize = 40;
const WIDTH: usize = LONGEST + 1;
type Row = [u8; WIDTH];

pub trait Costs {
    /// `typed` was typed where the word has `right`.
    fn replaced(&self, typed: u8, right: u8) -> u8;
    /// The word has `right` after `before`, and it was left out.
    fn missing(&self, before: u8, right: u8) -> u8;
    /// `typed` was typed after `before`, and the word does not have it.
    fn extra(&self, before: u8, typed: u8) -> u8;
    /// Two neighbours in the wrong order.
    fn swapped(&self, first: u8, second: u8) -> u8;
}

pub struct Match {
    pub word: Vec<u8>,
    pub value: u8,
    pub cost: u8,
}

struct Search<'a, C> {
    dawg: &'a Dawg,
    typed: &'a [u8],
    costs: &'a C,
    limit: u8,
    /// For each typed letter, what it costs that the word has another one.
    replaced: Vec<[u8; 128]>,
    /// For each typed letter, what it costs when it is one too many.
    extra: Row,
    rows: Vec<Row>,
    word: Vec<u8>,
    found: Vec<Match>,
}

/// Every word with a cost of at most `limit`, in no order.
pub fn search<C: Costs>(dawg: &Dawg, typed: &[u8], costs: &C, limit: u8) -> Vec<Match> {
    if typed.is_empty() || typed.len() > LONGEST {
        return Vec::new();
    }
    let mut first = [u8::MAX; WIDTH];
    first[0] = 0;
    let mut extra = [0; WIDTH];
    for j in 1..=typed.len() {
        let before = if j > 1 { typed[j - 2] } else { 0 };
        extra[j] = costs.extra(before, typed[j - 1]);
        first[j] = first[j - 1].saturating_add(extra[j]);
    }
    let replaced = |&typed: &u8| {
        let cost = |label: u8| {
            if label == typed {
                0
            } else {
                costs.replaced(typed, label)
            }
        };
        std::array::from_fn(|label| cost(label as u8))
    };
    let mut search = Search {
        dawg,
        typed,
        costs,
        limit,
        replaced: typed.iter().map(replaced).collect(),
        extra,
        rows: vec![first],
        word: Vec::with_capacity(LONGEST),
        found: Vec::new(),
    };
    search.visit(Dawg::ROOT);
    search.found
}

impl<C: Costs> Search<'_, C> {
    fn visit(&mut self, node: Node) {
        let dawg = *self.dawg;
        dawg.each(node, |label, target| {
            if label >= 0x80 {
                let cost = self.rows[self.word.len()][self.typed.len()];
                if cost <= self.limit {
                    let word = self.word.clone();
                    self.found.push(Match {
                        word,
                        value: label & 0x7F,
                        cost,
                    });
                }
                return;
            }
            let depth = self.word.len();
            if depth + 1 > LONGEST {
                return;
            }
            if self.rows.len() < depth + 2 {
                self.rows.push([u8::MAX; WIDTH]);
            }
            if self.fill_row(depth, label) <= self.limit {
                self.word.push(label);
                self.visit(target);
                self.word.pop();
            }
        });
    }

    /// Fills the row for `label` after the letters so far; gives its minimum.
    fn fill_row(&mut self, depth: usize, label: u8) -> u8 {
        let (done, rest) = self.rows.split_at_mut(depth + 1);
        let above = &done[depth];
        let row = &mut rest[0];
        let before = self.word.last().copied().unwrap_or(0);
        let missing = self.costs.missing(before, label);
        row[0] = above[0].saturating_add(missing);
        let mut least = row[0];
        for j in 1..=self.typed.len() {
            let mut cost = above[j - 1].saturating_add(self.replaced[j - 1][label as usize]);
            cost = cost.min(above[j].saturating_add(missing));
            cost = cost.min(row[j - 1].saturating_add(self.extra[j]));
            if depth > 0 && j > 1 && self.typed[j - 1] == before && self.typed[j - 2] == label {
                let swapped = self.costs.swapped(label, before);
                cost = cost.min(done[depth - 1][j - 2].saturating_add(swapped));
            }
            row[j] = cost;
            least = least.min(cost);
        }
        least
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dawg::build;

    struct Plain;
    impl Costs for Plain {
        fn replaced(&self, _: u8, _: u8) -> u8 {
            10
        }
        fn missing(&self, _: u8, _: u8) -> u8 {
            10
        }
        fn extra(&self, _: u8, _: u8) -> u8 {
            10
        }
        fn swapped(&self, _: u8, _: u8) -> u8 {
            10
        }
    }

    #[test]
    fn distances_are_the_known_ones() {
        let words = ["the", "them", "kitten", "hte"].map(|w| (w.as_bytes().to_vec(), 1));
        let dawg = Dawg::new(build(words.to_vec()).leak());
        let cost = |typed: &str, word: &str| {
            let found = search(&dawg, typed.as_bytes(), &Plain, 30);
            found
                .iter()
                .find(|m| m.word == word.as_bytes())
                .map(|m| m.cost)
        };
        assert_eq!(cost("the", "the"), Some(0));
        assert_eq!(cost("teh", "the"), Some(10));
        assert_eq!(cost("tehm", "them"), Some(10));
        assert_eq!(cost("sitting", "kitten"), Some(30));
        assert_eq!(cost("th", "them"), Some(20));
        assert_eq!(cost("xyzzy", "the"), None);
    }
}
