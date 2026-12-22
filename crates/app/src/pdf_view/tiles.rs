//! Drawn parts of pages, kept up to a number of bytes.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui::RenderImage;

/// A part of a page at one scale.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    pub page: usize,
    /// The bits of the scale, in device pixels a point.
    pub scale: u32,
    pub column: usize,
    pub row: usize,
}

struct Tile {
    image: Arc<RenderImage>,
    bytes: usize,
    used: u64,
}

pub struct Tiles {
    tiles: HashMap<Key, Tile>,
    /// Parts that could not be drawn: they are not tried again.
    failed: HashSet<Key>,
    bytes: usize,
    limit: usize,
    /// Counts frames.
    now: u64,
    /// No longer kept; the window still has them as textures.
    dropped: Vec<Arc<RenderImage>>,
}

impl Tiles {
    pub fn new(limit: usize) -> Self {
        Self {
            tiles: HashMap::new(),
            failed: HashSet::new(),
            bytes: 0,
            limit,
            now: 1,
            dropped: Vec::new(),
        }
    }

    /// A new frame begins: what is taken from now on is in use.
    pub fn next_frame(&mut self) {
        self.now += 1;
    }

    pub fn take(&mut self, key: &Key) -> Option<Arc<RenderImage>> {
        let tile = self.tiles.get_mut(key)?;
        tile.used = self.now;
        Some(tile.image.clone())
    }

    /// Whether the part was drawn, or cannot be.
    pub fn done(&self, key: &Key) -> bool {
        self.tiles.contains_key(key) || self.failed.contains(key)
    }

    pub fn fail(&mut self, key: Key) {
        self.failed.insert(key);
    }

    pub fn insert(&mut self, key: Key, image: Arc<RenderImage>, bytes: usize) {
        let tile = Tile {
            image,
            bytes,
            used: self.now,
        };
        self.bytes += bytes;
        if let Some(old) = self.tiles.insert(key, tile) {
            self.bytes -= old.bytes;
            self.dropped.push(old.image);
        }
        self.shrink();
    }

    /// Drops the parts that were not used for longest, never those of this
    /// frame and the last.
    fn shrink(&mut self) {
        while self.bytes > self.limit {
            let old = self.tiles.iter().min_by_key(|(_, tile)| tile.used);
            let Some((key, _)) = old.filter(|(_, tile)| tile.used + 1 < self.now) else {
                break;
            };
            let key = *key;
            if let Some(tile) = self.tiles.remove(&key) {
                self.bytes -= tile.bytes;
                self.dropped.push(tile.image);
            }
        }
    }

    /// The parts of a page at other scales, for the time until it is drawn
    /// at `scale`: the last used scale only.
    pub fn others(&mut self, page: usize, scale: u32) -> Vec<(Key, Arc<RenderImage>)> {
        let of_page = |key: &Key| key.page == page && key.scale != scale;
        let last = self.tiles.iter().filter(|(key, _)| of_page(key));
        let Some(best) = last
            .max_by_key(|(_, tile)| tile.used)
            .map(|(key, _)| key.scale)
        else {
            return Vec::new();
        };
        let now = self.now;
        let same = self.tiles.iter_mut();
        same.filter(|(key, _)| of_page(key) && key.scale == best)
            .map(|(key, tile)| {
                tile.used = now;
                (*key, tile.image.clone())
            })
            .collect()
    }

    /// The images to take off the graphics card.
    pub fn dropped(&mut self) -> Vec<Arc<RenderImage>> {
        std::mem::take(&mut self.dropped)
    }

    /// Drops everything.
    pub fn clear(&mut self) {
        let all = self.tiles.drain().map(|(_, tile)| tile.image);
        self.dropped.extend(all);
        self.failed.clear();
        self.bytes = 0;
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::{Area, Canvas};
    use ed_render::Color;

    fn key(page: usize, scale: u32) -> Key {
        Key {
            page,
            scale,
            column: 0,
            row: 0,
        }
    }

    fn image() -> Arc<RenderImage> {
        let area = Area {
            left: 0,
            top: 0,
            width: 1,
            height: 1,
        };
        Canvas::new(area, Color(0xffffffff)).image().unwrap()
    }

    #[test]
    fn the_oldest_go_first_and_what_shows_stays() {
        let mut tiles = Tiles::new(100);
        for page in 0..3 {
            tiles.insert(key(page, 1), image(), 40);
            tiles.next_frame();
            tiles.next_frame();
            tiles.take(&key(0, 1));
        }
        // Page 0 is on the screen; page 1 is the one not used for longest.
        assert!(tiles.done(&key(0, 1)));
        assert!(!tiles.done(&key(1, 1)));
        assert!(tiles.done(&key(2, 1)));
        assert_eq!(tiles.bytes(), 80);
        assert_eq!(tiles.dropped().len(), 1);
        // All of these are in use, so the limit gives way.
        for page in 5..9 {
            tiles.insert(key(page, 1), image(), 40);
        }
        assert!((5..9).all(|page| tiles.done(&key(page, 1))));
        tiles.clear();
        assert_eq!(tiles.bytes(), 0);
    }

    #[test]
    fn another_scale_stands_in() {
        let mut tiles = Tiles::new(1000);
        tiles.insert(key(4, 1), image(), 10);
        tiles.next_frame();
        tiles.insert(key(4, 2), image(), 10);
        tiles.next_frame();
        let found = tiles.others(4, 3);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0.scale, 2);
        assert!(tiles.others(5, 3).is_empty());
        assert_eq!(tiles.others(4, 2)[0].0.scale, 1);
    }
}
