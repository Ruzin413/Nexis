//! Prefix sums with point updates in O(log n): paragraph byte lengths, UTF-16
//! lengths and heights, so an offset or a y maps to its paragraph without
//! scanning the document.

use std::ops::{Add, Sub};

#[derive(Clone, Debug, Default)]
pub(crate) struct Fenwick<T> {
    vals: Vec<T>,
    /// 1-based: `tree[k]` sums `vals[k - lowbit(k) .. k]`.
    tree: Vec<T>,
}

impl<T> Fenwick<T>
where
    T: Copy + Default + Add<Output = T> + Sub<Output = T> + PartialOrd,
{
    pub fn new(vals: Vec<T>) -> Self {
        let n = vals.len();
        let mut tree = vec![T::default(); n + 1];
        for k in 1..=n {
            tree[k] = tree[k] + vals[k - 1];
            let parent = k + k.isolate_lowest_one();
            if parent <= n {
                tree[parent] = tree[parent] + tree[k];
            }
        }
        Self { vals, tree }
    }

    pub fn vals(&self) -> &[T] {
        &self.vals
    }

    pub fn get(&self, i: usize) -> T {
        self.vals[i]
    }

    pub fn set(&mut self, i: usize, v: T) {
        let d = v - self.vals[i];
        self.vals[i] = v;
        let mut k = i + 1;
        while k < self.tree.len() {
            self.tree[k] = self.tree[k] + d;
            k += k.isolate_lowest_one();
        }
    }

    /// Sum of the first `i` values.
    pub fn prefix(&self, i: usize) -> T {
        let mut s = T::default();
        let mut k = i.min(self.vals.len());
        while k > 0 {
            s = s + self.tree[k];
            k &= k - 1;
        }
        s
    }

    pub fn total(&self) -> T {
        self.prefix(self.vals.len())
    }

    /// The element containing `target`: the number of leading elements whose
    /// sum is at most `target`, capped at the last index. Values must be
    /// positive.
    pub fn find(&self, target: T) -> usize {
        let n = self.vals.len();
        let mut pos = 0;
        let mut rem = target;
        let mut step = if n == 0 {
            0
        } else {
            1 << (usize::BITS - 1 - n.leading_zeros())
        };
        while step > 0 {
            if pos + step <= n && self.tree[pos + step] <= rem {
                pos += step;
                rem = rem - self.tree[pos];
            }
            step >>= 1;
        }
        pos.min(n.saturating_sub(1))
    }
}

#[cfg(test)]
mod tests {
    use super::Fenwick;

    #[test]
    fn prefix_set_and_find() {
        let mut f = Fenwick::new(vec![3i64, 1, 4, 1, 5]);
        assert_eq!(f.prefix(0), 0);
        assert_eq!(f.prefix(3), 8);
        assert_eq!(f.total(), 14);
        assert_eq!(f.find(0), 0);
        assert_eq!(f.find(2), 0);
        assert_eq!(f.find(3), 1);
        assert_eq!(f.find(4), 2);
        assert_eq!(f.find(13), 4);
        assert_eq!(f.find(100), 4);
        f.set(1, 10);
        assert_eq!(f.total(), 23);
        assert_eq!(f.find(12), 1);
        assert_eq!(f.find(13), 2);
    }
}
