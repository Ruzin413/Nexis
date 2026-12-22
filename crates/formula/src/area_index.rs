//! Finds areas by the cells they hold, without looking at all of them.
//!
//! An area is filed under blocks of about its own size: heights and widths
//! are rounded up to powers of two, so an area touches at most two blocks
//! each way. A lookup asks one block per size in use on the sheet, whether
//! the areas are single rows or whole columns.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::value::{Area, CellAddr};

/// Entries a [`Set`] keeps in a plain list.
const FEW: usize = 16;

/// An ordered set that is small most of the time.
#[derive(Clone, Debug)]
pub(crate) enum Set<T> {
    Few(Vec<T>),
    Many(BTreeSet<T>),
}

impl<T> Default for Set<T> {
    fn default() -> Self {
        Set::Few(Vec::new())
    }
}

impl<T: Ord + Copy> Set<T> {
    pub fn insert(&mut self, v: T) {
        match self {
            Set::Few(list) => {
                if list.contains(&v) {
                    return;
                }
                if list.is_empty() {
                    list.reserve_exact(1);
                }
                list.push(v);
                if list.len() > FEW {
                    *self = Set::Many(list.iter().copied().collect());
                }
            }
            Set::Many(set) => {
                set.insert(v);
            }
        }
    }

    pub fn remove(&mut self, v: &T) {
        match self {
            Set::Few(list) => list.retain(|x| x != v),
            Set::Many(set) => {
                set.remove(v);
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        match self {
            Set::Few(list) => list.is_empty(),
            Set::Many(set) => set.is_empty(),
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = T> + '_ {
        let (few, many) = match self {
            Set::Few(list) => (Some(list), None),
            Set::Many(set) => (None, Some(set)),
        };
        let few = few.into_iter().flatten();
        few.chain(many.into_iter().flatten()).copied()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Block {
    sheet: u32,
    /// Powers of two: the block's height and width.
    size: (u8, u8),
    row: u32,
    col: u32,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct AreaIndex {
    blocks: HashMap<Block, Set<Area>>,
    /// Block sizes in use on each sheet, with how many blocks have them.
    sizes: HashMap<u32, BTreeMap<(u8, u8), usize>>,
}

fn size_of(a: &Area) -> (u8, u8) {
    let level = |n: u32| n.next_power_of_two().trailing_zeros() as u8;
    (level(a.rows()), level(a.cols()))
}

fn block_at(sheet: u32, size: (u8, u8), row: u32, col: u32) -> Block {
    Block {
        sheet,
        size,
        row: row >> size.0,
        col: col >> size.1,
    }
}

fn own_blocks(a: &Area) -> impl Iterator<Item = Block> {
    let size = size_of(a);
    let first = block_at(a.sheet, size, a.first_row, a.first_col);
    let last = block_at(a.sheet, size, a.last_row, a.last_col);
    (first.row..=last.row)
        .flat_map(move |row| (first.col..=last.col).map(move |col| Block { row, col, ..first }))
}

/// True for the one block of `a` that holds the first cell `a` and `b` share.
fn first_shared(block: &Block, a: &Area, b: &Area) -> bool {
    let row = a.first_row.max(b.first_row);
    let col = a.first_col.max(b.first_col);
    *block == block_at(a.sheet, block.size, row, col)
}

impl AreaIndex {
    pub fn insert(&mut self, a: Area) {
        for b in own_blocks(&a) {
            let set = self.blocks.entry(b).or_default();
            if set.is_empty() {
                let sizes = self.sizes.entry(b.sheet).or_default();
                *sizes.entry(b.size).or_default() += 1;
            }
            set.insert(a);
        }
    }

    pub fn remove(&mut self, a: Area) {
        for b in own_blocks(&a) {
            let Some(set) = self.blocks.get_mut(&b) else {
                continue;
            };
            set.remove(&a);
            if set.is_empty() {
                self.blocks.remove(&b);
                if let Some(sizes) = self.sizes.get_mut(&b.sheet)
                    && let Some(n) = sizes.get_mut(&b.size)
                {
                    *n -= 1;
                    if *n == 0 {
                        sizes.remove(&b.size);
                    }
                }
            }
        }
    }

    fn sizes(&self, sheet: u32) -> impl Iterator<Item = (u8, u8)> + '_ {
        let sizes = self.sizes.get(&sheet).into_iter();
        sizes.flat_map(|s| s.keys().copied())
    }

    /// The areas that hold a cell.
    pub fn holding(&self, c: CellAddr) -> impl Iterator<Item = Area> + '_ {
        self.sizes(c.sheet)
            .filter_map(move |size| self.blocks.get(&block_at(c.sheet, size, c.row, c.col)))
            .flat_map(Set::iter)
            .filter(move |a| a.contains(c))
    }

    /// The areas that share a cell with `area`.
    pub fn touching(&self, area: Area) -> Vec<Area> {
        let mut out = Vec::new();
        let mut take = |b: &Block, set: &Set<Area>| {
            let hits = set.iter();
            out.extend(hits.filter(|a| a.intersects(&area) && first_shared(b, a, &area)));
        };
        for size in self.sizes(area.sheet) {
            let first = block_at(area.sheet, size, area.first_row, area.first_col);
            let last = block_at(area.sheet, size, area.last_row, area.last_col);
            let count = u64::from(last.row - first.row + 1) * u64::from(last.col - first.col + 1);
            if count > self.blocks.len() as u64 {
                for (b, set) in &self.blocks {
                    if b.sheet == area.sheet && b.size == size {
                        take(b, set);
                    }
                }
                continue;
            }
            for row in first.row..=last.row {
                for col in first.col..=last.col {
                    let b = Block { row, col, ..first };
                    if let Some(set) = self.blocks.get(&b) {
                        take(&b, set);
                    }
                }
            }
        }
        out.sort();
        out
    }
}

/// Finds areas cell by cell, each area only once. Areas found leave the
/// lists, so asking for every cell of a column stays cheap when thousands of
/// ranges overlap there.
pub(crate) struct Once<'a> {
    index: &'a AreaIndex,
    left: HashMap<Block, Vec<Area>>,
    found: std::collections::HashSet<Area>,
}

impl<'a> Once<'a> {
    pub fn new(index: &'a AreaIndex) -> Self {
        Once {
            index,
            left: HashMap::new(),
            found: Default::default(),
        }
    }

    /// Areas that hold the cell and were not found before.
    pub fn holding(&mut self, c: CellAddr) -> Vec<Area> {
        let mut out = Vec::new();
        for size in self.index.sizes(c.sheet) {
            let b = block_at(c.sheet, size, c.row, c.col);
            let Some(set) = self.index.blocks.get(&b) else {
                continue;
            };
            let found = &mut self.found;
            match set {
                Set::Few(list) => {
                    out.extend(list.iter().filter(|a| a.contains(c) && found.insert(**a)))
                }
                Set::Many(set) => {
                    let left = self.left.entry(b);
                    let left = left.or_insert_with(|| set.iter().copied().collect());
                    left.retain(|a| {
                        let hit = a.contains(c);
                        if hit && found.insert(*a) {
                            out.push(*a);
                        }
                        !hit
                    });
                }
            }
        }
        out
    }

    /// Areas that share a cell with `area` and were not found before.
    pub fn touching(&mut self, area: Area) -> Vec<Area> {
        let mut out = self.index.touching(area);
        out.retain(|a| self.found.insert(*a));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(first_row: u32, first_col: u32, last_row: u32, last_col: u32) -> Area {
        Area {
            sheet: 0,
            first_row,
            first_col,
            last_row,
            last_col,
        }
    }

    /// Compares every lookup with a plain search through all areas.
    #[test]
    fn finds_what_a_plain_search_finds() {
        // A fixed pseudo-random sequence.
        let mut seed = 12345u32;
        let mut next = |limit: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 8) % limit
        };
        let mut index = AreaIndex::default();
        let mut all = BTreeSet::new();
        for i in 0..400 {
            let (r, c) = (next(60), next(60));
            let (h, w) = match i % 4 {
                0 => (next(4), next(4)),
                1 => (next(60), 0),
                2 => (0, next(60)),
                _ => (next(1000), next(300)),
            };
            let a = area(r, c, r + h, c + w);
            index.insert(a);
            all.insert(a);
            if i % 3 == 0 {
                let gone = *all.iter().nth(next(all.len() as u32) as usize).unwrap();
                index.remove(gone);
                all.remove(&gone);
            }
        }
        let mut once = Once::new(&index);
        let mut seen = BTreeSet::new();
        for i in 0..70 {
            let cell = CellAddr::new(0, next(100), next(100));
            let mut got: Vec<Area> = index.holding(cell).collect();
            got.sort();
            let want: Vec<Area> = all.iter().filter(|a| a.contains(cell)).copied().collect();
            assert_eq!(got, want);

            let mut got = once.holding(cell);
            got.sort();
            let new = want.into_iter().filter(|a| seen.insert(*a));
            assert_eq!(got, new.collect::<Vec<_>>());

            let (r, c) = (next(80), next(80));
            let wanted = if i == 0 {
                area(0, 0, 1_048_575, 16_383)
            } else {
                area(r, c, r + next(50), c + next(50))
            };
            let want: Vec<Area> = all
                .iter()
                .filter(|a| a.intersects(&wanted))
                .copied()
                .collect();
            assert_eq!(index.touching(wanted), want);
        }
        for a in all {
            index.remove(a);
        }
        assert!(index.blocks.is_empty() && index.sizes.values().all(BTreeMap::is_empty));
    }
}
