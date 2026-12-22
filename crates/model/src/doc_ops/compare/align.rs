//! Which paragraphs, rows and words of two versions belong together.

use std::collections::HashMap;
use std::ops::Range;

/// Paragraphs that share less than this are not versions of each other.
const ALIKE: f32 = 0.5;
/// Gaps of up to this many pairs are searched completely.
const SMALL: usize = 20_000;
/// A word in more items than this says nothing about which belong together.
const COMMON: usize = 8;
/// More differences than this between two texts are not looked for one by
/// one: hardly anything is left of the old text then.
const MOST_EDITS: usize = 1_200;

/// Something to align: a paragraph, table or table row.
#[derive(Clone, Debug, Default)]
pub(super) struct Item {
    /// Equal for equal content.
    pub key: u64,
    /// Only items of one sort are paired.
    pub sort: u8,
    /// The words, sorted.
    pub words: Vec<u32>,
    /// Nothing in it, so that finding it again means little.
    pub blank: bool,
}

/// The share of words two items have in common, 0 to 1.
pub(super) fn alike(a: &[u32], b: &[u32]) -> f32 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let (mut i, mut j, mut same) = (0, 0, 0usize);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                same += 1;
                i += 1;
                j += 1;
            }
        }
    }
    2.0 * same as f32 / (a.len() + b.len()) as f32
}

fn score(a: &Item, b: &Item) -> f32 {
    if a.sort != b.sort {
        0.0
    } else if a.key == b.key {
        // An empty line is no reason to tear others apart.
        if a.blank { 0.1 } else { 1.0 }
    } else {
        Some(alike(&a.words, &b.words))
            .filter(|s| *s >= ALIKE)
            .unwrap_or(0.0)
    }
}

/// The pairs of `old` and `new` items that are versions of each other, in
/// order; both numbers of a pair grow.
pub(super) fn align(old: &[Item], new: &[Item]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut gaps = vec![(0..old.len(), 0..new.len())];
    while let Some((mut a, mut b)) = gaps.pop() {
        while !a.is_empty() && !b.is_empty() && old[a.start].key == new[b.start].key {
            out.push((a.start, b.start));
            a.start += 1;
            b.start += 1;
        }
        while !a.is_empty() && !b.is_empty() && old[a.end - 1].key == new[b.end - 1].key {
            a.end -= 1;
            b.end -= 1;
            out.push((a.end, b.end));
        }
        if a.is_empty() || b.is_empty() {
            continue;
        }
        let mut found = same_once(old, new, &a, &b);
        if found.is_empty() {
            if a.len() * b.len() <= SMALL {
                out.extend(best(old, new, &a, &b));
                continue;
            }
            found = by_rare_words(old, new, &a, &b);
            if found.is_empty() {
                continue;
            }
        }
        let mut at = (a.start, b.start);
        for (i, j) in found {
            out.push((i, j));
            gaps.push((at.0..i, at.1..j));
            at = (i + 1, j + 1);
        }
        gaps.push((at.0..a.end, at.1..b.end));
    }
    out.sort_unstable();
    out
}

/// Pairs of equal items that are there only once in each range.
fn same_once(
    old: &[Item],
    new: &[Item],
    a: &Range<usize>,
    b: &Range<usize>,
) -> Vec<(usize, usize)> {
    let mut places: HashMap<u64, (usize, usize, usize, usize)> = HashMap::new();
    for i in a.clone().filter(|i| !old[*i].blank) {
        let p = places.entry(old[i].key).or_default();
        (p.0, p.1) = (p.0 + 1, i);
    }
    for j in b.clone() {
        if let Some(p) = places.get_mut(&new[j].key) {
            (p.2, p.3) = (p.2 + 1, j);
        }
    }
    let once = places.into_values().filter(|p| p.0 == 1 && p.2 == 1);
    in_order(once.map(|p| (p.1, p.3)).collect())
}

/// Pairs found by the words that only few items have.
fn by_rare_words(
    old: &[Item],
    new: &[Item],
    a: &Range<usize>,
    b: &Range<usize>,
) -> Vec<(usize, usize)> {
    let mut places: HashMap<u32, Vec<usize>> = HashMap::new();
    for j in b.clone() {
        let mut last = None;
        for w in &new[j].words {
            if last != Some(w) {
                let p = places.entry(*w).or_default();
                if p.len() <= COMMON {
                    p.push(j);
                }
            }
            last = Some(w);
        }
    }
    let mut out = Vec::new();
    let mut votes: HashMap<usize, u32> = HashMap::new();
    for i in a.clone() {
        votes.clear();
        for w in &old[i].words {
            if let Some(p) = places.get(w).filter(|p| p.len() <= COMMON) {
                p.iter().for_each(|j| *votes.entry(*j).or_default() += 1);
            }
        }
        let top = votes
            .iter()
            .max_by_key(|(j, n)| (**n, std::cmp::Reverse(**j)));
        if let Some((&j, _)) = top
            && score(&old[i], &new[j]) > 0.0
        {
            out.push((i, j));
        }
    }
    in_order(out)
}

/// The longest choice of pairs in which both numbers grow.
fn in_order(mut pairs: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    pairs.sort_unstable();
    // For each length the pair with the smallest end, and what came before.
    let mut ends: Vec<usize> = Vec::new();
    let mut before: Vec<Option<usize>> = Vec::with_capacity(pairs.len());
    for (k, p) in pairs.iter().enumerate() {
        let n = ends.partition_point(|e| pairs[*e].1 < p.1);
        before.push(n.checked_sub(1).map(|n| ends[n]));
        match ends.get_mut(n) {
            Some(e) => *e = k,
            None => ends.push(k),
        }
    }
    let mut out = Vec::new();
    let mut at = ends.last().copied();
    while let Some(k) = at {
        out.push(pairs[k]);
        at = before[k];
    }
    out.reverse();
    out
}

/// The pairs that are most alike in all, by trying every way.
fn best(old: &[Item], new: &[Item], a: &Range<usize>, b: &Range<usize>) -> Vec<(usize, usize)> {
    let wide = b.len() + 1;
    let mut sums = vec![0f32; (a.len() + 1) * wide];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            let s = score(&old[a.start + i], &new[b.start + j]);
            let skip = sums[(i + 1) * wide + j].max(sums[i * wide + j + 1]);
            let pair = match s > 0.0 {
                true => s + sums[(i + 1) * wide + j + 1],
                false => 0.0,
            };
            sums[i * wide + j] = skip.max(pair);
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    while i < a.len() && j < b.len() {
        let here = sums[i * wide + j];
        if here == 0.0 {
            break;
        }
        if here == sums[(i + 1) * wide + j] {
            i += 1;
        } else if here == sums[i * wide + j + 1] {
            j += 1;
        } else {
            out.push((a.start + i, b.start + j));
            i += 1;
            j += 1;
        }
    }
    out
}

/// A stretch that both texts have: where it is in each, and its length.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Same {
    pub old: usize,
    pub new: usize,
    pub len: usize,
}

/// What two sequences have in common, with as few differences as possible
/// (Myers' greedy algorithm).
pub(super) fn common(a: &[u32], b: &[u32]) -> Vec<Same> {
    let head = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let tail = a[head..]
        .iter()
        .rev()
        .zip(b[head..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let (x, y) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
    let mut out = Vec::new();
    let mut push = |old, new, len| {
        if len > 0 {
            match out.last_mut() {
                Some(Same {
                    old: o,
                    new: n,
                    len: l,
                }) if *o + *l == old && *n + *l == new => *l += len,
                _ => out.push(Same { old, new, len }),
            }
        }
    };
    push(0, 0, head);
    for (i, j) in edits(x, y) {
        push(head + i, head + j, 1);
    }
    push(a.len() - tail, b.len() - tail, tail);
    out
}

/// The equal places of two sequences, none when they differ too much.
fn edits(a: &[u32], b: &[u32]) -> Vec<(usize, usize)> {
    let (n, m) = (a.len() as isize, b.len() as isize);
    if n == 0 || m == 0 {
        return Vec::new();
    }
    let most = ((n + m) as usize).min(MOST_EDITS) as isize;
    let mid = most + 1;
    let mut far = vec![0isize; 2 * mid as usize + 1];
    let mut steps: Vec<Vec<isize>> = Vec::new();
    let mut found = None;
    'all: for d in 0..=most {
        steps.push(far[(mid - d) as usize..=(mid + d) as usize].to_vec());
        for k in (-d..=d).step_by(2) {
            let at = (mid + k) as usize;
            let down = k == -d || (k != d && far[at - 1] < far[at + 1]);
            let mut x = if down { far[at + 1] } else { far[at - 1] + 1 };
            let mut y = x - k;
            while x < n && y < m && a[x as usize] == b[y as usize] {
                x += 1;
                y += 1;
            }
            far[at] = x;
            if x >= n && y >= m {
                found = Some(d);
                break 'all;
            }
        }
    }
    let Some(last) = found else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let (mut x, mut y) = (n, m);
    for d in (0..=last).rev() {
        let row = &steps[d as usize];
        let get = |k: isize| row.get((k + d) as usize).copied().unwrap_or(0);
        let k = x - y;
        let down = k == -d || (k != d && get(k - 1) < get(k + 1));
        let from = if down { k + 1 } else { k - 1 };
        let (px, py) = match d {
            0 => (0, 0),
            _ => (get(from), get(from) - from),
        };
        while x > px && y > py && a[x as usize - 1] == b[y as usize - 1] {
            x -= 1;
            y -= 1;
            out.push((x as usize, y as usize));
        }
        (x, y) = (px, py);
    }
    out.reverse();
    out
}

/// Drops stretches that are the same by chance: shorter than what changed
/// before and after them. `size` is the length of a word on the old side.
pub(super) fn tidy(
    mut same: Vec<Same>,
    old: &[u32],
    new: &[u32],
    size: impl Fn(bool, usize) -> usize,
) -> Vec<Same> {
    let sum = |is_new: bool, r: Range<usize>| r.map(|i| size(is_new, i)).sum::<usize>();
    let mut k = 0;
    while k < same.len() {
        let s = same[k];
        let before = match k {
            0 => (0, 0),
            _ => (
                same[k - 1].old + same[k - 1].len,
                same[k - 1].new + same[k - 1].len,
            ),
        };
        let after = same
            .get(k + 1)
            .map_or((old.len(), new.len()), |n| (n.old, n.new));
        let left = sum(false, before.0..s.old).max(sum(true, before.1..s.new));
        let right = sum(false, s.old + s.len..after.0).max(sum(true, s.new + s.len..after.1));
        let len = sum(false, s.old..s.old + s.len);
        if len <= left && len <= right {
            same.remove(k);
            // What changed around the one before is more now.
            k = k.saturating_sub(1);
        } else {
            k += 1;
        }
    }
    same
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(words: &[u32]) -> Item {
        let mut sorted = words.to_vec();
        sorted.sort_unstable();
        Item {
            key: words
                .iter()
                .fold(7, |h: u64, w| h.wrapping_mul(1_000_003) + u64::from(*w)),
            sort: 0,
            blank: words.is_empty(),
            words: sorted,
        }
    }

    #[test]
    fn changed_new_and_missing_items_find_their_places() {
        let old: Vec<Item> = [&[1, 2, 3, 4][..], &[5, 6, 7], &[8, 9], &[], &[10, 11, 12]]
            .map(item)
            .to_vec();
        let new: Vec<Item> = [
            &[20, 21][..],
            &[1, 2, 3, 40],
            &[8, 9],
            &[],
            &[10, 11, 12],
            &[],
        ]
        .map(item)
        .to_vec();
        assert_eq!(align(&old, &new), [(0, 1), (2, 2), (3, 3), (4, 4)]);
        assert_eq!(align(&old, &old).len(), 5);
        assert!(align(&old, &[]).is_empty());
    }

    #[test]
    fn many_changed_items_are_paired_without_trying_every_pair() {
        // Every item is a little different, and some are new.
        let old: Vec<Item> = (0..2000u32)
            .map(|i| item(&[1, 2, 10 * i + 100, 10 * i + 101, 10 * i + 102, 3]))
            .collect();
        let mut new: Vec<Item> = (0..2000u32)
            .map(|i| item(&[1, 2, 10 * i + 100, 10 * i + 101, 10 * i + 109, 3]))
            .collect();
        new.insert(700, item(&[90_001, 90_002, 90_003]));
        let pairs = align(&old, &new);
        assert_eq!(pairs.len(), 2000);
        let wants = |i: usize| i + usize::from(i >= 700);
        assert!(pairs.iter().all(|(i, j)| *j == wants(*i)));
    }

    #[test]
    fn the_common_words_are_as_many_as_can_be() {
        let same = |a: &[u32], b: &[u32]| -> usize { common(a, b).iter().map(|s| s.len).sum() };
        // The example of Myers' paper: ABCABBA and CBABAC have 4 in common.
        assert_eq!(same(&[1, 2, 3, 1, 2, 2, 1], &[3, 2, 1, 2, 1, 3]), 4);
        assert_eq!(same(&[1, 2, 3], &[1, 2, 3]), 3);
        assert_eq!(same(&[1, 2, 3], &[4, 5]), 0);
        assert_eq!(same(&[], &[4, 5]), 0);
        let found = common(&[1, 2, 3, 4, 5], &[1, 9, 3, 4, 8, 5]);
        let stretch = |old, new, len| Same { old, new, len };
        assert_eq!(
            found,
            [stretch(0, 0, 1), stretch(2, 2, 2), stretch(4, 5, 1)]
        );
    }
}
