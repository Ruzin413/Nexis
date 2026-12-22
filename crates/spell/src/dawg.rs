//! Word lists as a minimal automaton in one flat byte array, read in place.
//!
//! A word is a row of letters 1..=127 and ends with one value 0x80..=0xFF.
//! Every edge is 4 bytes: the label, a flag for the last edge of its node and
//! 23 bits that say where the target node begins.

use std::collections::HashMap;

const LAST: u32 = 1 << 8;

#[derive(Clone, Copy)]
pub struct Dawg {
    edges: &'static [u8],
}

/// Position of a node: the index of its first edge.
pub type Node = u32;

impl Dawg {
    pub const ROOT: Node = 0;

    pub fn new(edges: &'static [u8]) -> Self {
        Self { edges }
    }

    #[inline]
    fn edge(&self, index: u32) -> Option<u32> {
        let at = index as usize * 4;
        let bytes = self.edges.get(at..at + 4)?;
        Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    /// Calls `f(label, target)` for every edge, letters first.
    #[inline]
    pub fn each(&self, node: Node, mut f: impl FnMut(u8, Node)) {
        let mut index = node;
        while let Some(edge) = self.edge(index) {
            f(edge as u8, edge >> 9);
            if edge & LAST != 0 {
                break;
            }
            index += 1;
        }
    }

    #[inline]
    pub fn child(&self, node: Node, label: u8) -> Option<Node> {
        let mut index = node;
        while let Some(edge) = self.edge(index) {
            if edge as u8 == label {
                return Some(edge >> 9);
            }
            if edge & LAST != 0 || edge as u8 > label {
                return None;
            }
            index += 1;
        }
        None
    }

    pub fn walk(&self, node: Node, word: &[u8]) -> Option<Node> {
        word.iter()
            .try_fold(node, |node, &label| self.child(node, label))
    }

    /// The value of a word that ends at this node.
    #[inline]
    pub fn value(&self, node: Node) -> Option<u8> {
        let mut value = None;
        self.each(node, |label, _| {
            if label >= 0x80 {
                value = Some(label & 0x7F);
            }
        });
        value
    }

    pub fn get(&self, word: &[u8]) -> Option<u8> {
        self.value(self.walk(Self::ROOT, word)?)
    }
}

/// Makes the bytes for [`Dawg::new`] from words with their value below 128.
/// Used by the tool that builds the data files, and by tests.
pub fn build(mut words: Vec<(Vec<u8>, u8)>) -> Vec<u8> {
    words.sort();
    words.dedup_by(|a, b| a.0 == b.0);

    #[derive(Default)]
    struct Open {
        edges: Vec<(u8, u32)>,
    }
    let mut out: Vec<u32> = Vec::new();
    let mut known: HashMap<Vec<(u8, u32)>, u32> = HashMap::new();
    let mut path: Vec<Open> = vec![Open::default()];
    let mut last: Vec<u8> = Vec::new();

    // Nodes are written children first; the root is moved to the front below.
    fn close(mut node: Open, out: &mut Vec<u32>, known: &mut HashMap<Vec<(u8, u32)>, u32>) -> u32 {
        if node.edges.is_empty() {
            return 0;
        }
        // The value of a word was closed before the letters that follow it.
        node.edges.sort_unstable();
        if let Some(&at) = known.get(&node.edges) {
            return at;
        }
        let at = out.len() as u32;
        let count = node.edges.len();
        for (i, &(label, target)) in node.edges.iter().enumerate() {
            let end = if i + 1 == count { LAST } else { 0 };
            out.push(u32::from(label) | end | target << 9);
        }
        known.insert(node.edges, at);
        at
    }

    for (word, value) in &words {
        assert!(word.iter().all(|&b| (1..0x80).contains(&b)) && *value < 0x80);
        let mut full = word.clone();
        full.push(value | 0x80);
        let same = full.iter().zip(&last).take_while(|(a, b)| a == b).count();
        while path.len() > same + 1 {
            let node = path.pop().expect("path is not empty");
            let at = close(node, &mut out, &mut known);
            let label = last[path.len() - 1];
            path.last_mut().expect("root stays").edges.push((label, at));
        }
        for _ in same..full.len() {
            path.push(Open::default());
        }
        last = full;
    }
    while path.len() > 1 {
        let node = path.pop().expect("path is not empty");
        let at = close(node, &mut out, &mut known);
        let label = last[path.len() - 1];
        path.last_mut().expect("root stays").edges.push((label, at));
    }
    let root = path.pop().expect("root stays").edges;
    let shift = root.len() as u32;
    let mut bytes = Vec::with_capacity((out.len() + root.len()) * 4);
    let count = root.len();
    for (i, &(label, target)) in root.iter().enumerate() {
        let end = if i + 1 == count { LAST } else { 0 };
        let edge = u32::from(label) | end | (target + shift) << 9;
        bytes.extend_from_slice(&edge.to_le_bytes());
    }
    for edge in out {
        // The target of a value means nothing; keep it 0 so that files repeat.
        let moved = if edge as u8 >= 0x80 {
            edge
        } else {
            edge + (shift << 9)
        };
        bytes.extend_from_slice(&moved.to_le_bytes());
    }
    assert!(bytes.len() / 4 < 1 << 23, "too many edges for 23 bits");
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_exactly_the_words_put_in() {
        let list = ["cat", "cats", "car", "dog", "dogs", "do", "a"];
        let words = list.iter().enumerate();
        let words = words
            .map(|(i, w)| (w.as_bytes().to_vec(), i as u8))
            .collect();
        let dawg = Dawg::new(build(words).leak());
        for (i, word) in list.iter().enumerate() {
            assert_eq!(dawg.get(word.as_bytes()), Some(i as u8), "{word}");
        }
        for word in ["", "c", "ca", "catss", "dot", "b", "og"] {
            assert_eq!(dawg.get(word.as_bytes()), None, "{word}");
        }
        assert_eq!(Dawg::new(&[]).get(b"a"), None);
    }
}
