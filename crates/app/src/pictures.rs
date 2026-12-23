//! The pictures of documents, decoded away from the window's thread, kept
//! about as large as they are shown and within a limit.
//!
//! A picture that is not there yet is asked for and drawn as an empty box;
//! the window is drawn again when it has come. One that is shown much larger
//! than before is asked for again and shown coarse until then.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::sync::{Arc, Weak};

use ed_model::doc::Media;
use gpui::{App, Image, ImageFormat, RenderImage, SvgRenderer, Window};

use crate::canvas::Picture;
use crate::paint::image_format;

/// Bytes of decoded pictures kept.
const MOST: usize = 192 << 20;
/// Pictures decoded at a time: a photo takes a hundred megabytes meanwhile.
const AT_ONCE: usize = 2;
/// A file this small is decoded at once, so that it never flashes.
const SMALL: usize = 48 << 10;

/// A picture with fewer pixels than this along a side is made larger before it
/// is drawn, to at least so many.
const FEW: usize = 32;
const MANY: usize = 256;

/// Where the bytes of a picture are, and how many: another file under the
/// same name is another picture.
type Key = (usize, usize);

#[derive(Clone)]
struct Ready {
    image: Arc<RenderImage>,
    /// Pixels it has, and whether these are all there are.
    size: (usize, usize),
    whole: bool,
}

impl Ready {
    fn bytes(&self) -> usize {
        self.size.0 * self.size.1 * 4
    }

    fn enough(&self, width: f32, height: f32) -> bool {
        self.whole || (self.size.0 as f32 >= width - 1.0 && self.size.1 as f32 >= height - 1.0)
    }
}

#[derive(Default)]
struct Entry {
    ready: Option<Ready>,
    /// It cannot be read, or is of a kind that cannot be shown.
    bad: bool,
    busy: bool,
    /// The frame it was last needed in.
    used: u64,
    /// While this is here no other file can be in the same place.
    bytes: Option<Weak<[u8]>>,
}

struct Want {
    key: Key,
    format: ImageFormat,
    bytes: Arc<[u8]>,
    size: (f32, f32),
}

#[derive(Default)]
struct Store {
    entries: HashMap<Key, Entry>,
    wanted: Vec<Want>,
    working: usize,
    frame: u64,
    /// Taken out, still to be taken from the graphics memory.
    gone: Vec<Arc<RenderImage>>,
}

/// The pictures of one view.
#[derive(Clone, Default)]
pub struct Pictures {
    store: Rc<RefCell<Store>>,
    /// Decode at once instead: for a slide show, where nothing may flash.
    pub at_once: bool,
}

/// Decodes a picture and makes it smaller by halves, but not smaller than
/// asked for.
fn decode(format: ImageFormat, bytes: Vec<u8>, size: (f32, f32)) -> Option<Ready> {
    // Only SVG pictures use the renderer.
    let image = Image::from_bytes(format, bytes)
        .to_image_data(SvgRenderer::new(Arc::new(())))
        .ok()?;
    let have = image.size(0);
    let (w, h) = (have.width.0.max(0) as usize, have.height.0.max(0) as usize);
    let by = halves(w, h, size);
    if by == 1 {
        let image = match w.min(h) {
            1..FEW => render(&enlarged(&Picture::from_image(&image)?))?,
            _ => image,
        };
        return Some(Ready {
            image,
            size: (w, h),
            whole: true,
        });
    }
    let small = Picture::from_image(&image)?.reduced(w.div_ceil(by) as f32, h.div_ceil(by) as f32);
    drop(image);
    Some(Ready {
        image: render(&small)?,
        size: (small.width, small.height),
        whole: false,
    })
}

/// All pixels of a picture in a file.
pub fn decoded(bytes: &[u8], format: ImageFormat) -> Option<Picture> {
    let image = Image::from_bytes(format, bytes.to_vec())
        .to_image_data(SvgRenderer::new(Arc::new(())))
        .ok()?;
    Picture::from_image(&image)
}

/// A picture of few pixels with more of them, blended as they are when it is
/// shown large. Where it is drawn its edge takes in half a pixel of what lies
/// beside it in the memory of the graphics card: that has to be a small part.
fn enlarged(p: &Picture) -> Picture {
    let more = |side: usize| match side {
        1..FEW => MANY.div_ceil(side) * side,
        _ => side,
    };
    let (w, h) = (more(p.width), more(p.height));
    // The two pixels that a new one lies between, and how near the second.
    let between = |i: usize, new: usize, old: usize| {
        let at = ((i as f32 + 0.5) * old as f32 / new as f32 - 0.5).clamp(0.0, (old - 1) as f32);
        let first = at as usize;
        (first, (first + 1).min(old - 1), at - first as f32)
    };
    let columns: Vec<_> = (0..w).map(|x| between(x, w, p.width)).collect();
    let mut pixels = Vec::with_capacity(w * h);
    for y in 0..h {
        let (top, below, down) = between(y, h, p.height);
        pixels.extend(columns.iter().map(|&(left, right, across)| {
            let mut sum = [0.0f32; 4];
            for (row, share) in [(top, 1.0 - down), (below, down)] {
                for (column, part) in [(left, 1.0 - across), (right, across)] {
                    let c = p.pixels[row * p.width + column];
                    // What cannot be seen has no color to give.
                    let alpha = f32::from(c[3]) * share * part;
                    for k in 0..3 {
                        sum[k] += f32::from(c[k]) * alpha;
                    }
                    sum[3] += alpha;
                }
            }
            let color = |v: f32| (v / sum[3].max(1e-6)).round() as u8;
            [
                color(sum[0]),
                color(sum[1]),
                color(sum[2]),
                sum[3].round() as u8,
            ]
        }));
    }
    Picture {
        width: w,
        height: h,
        pixels: Arc::new(pixels),
    }
}

fn render(p: &Picture) -> Option<Arc<RenderImage>> {
    let header = format!(
        "P7\nWIDTH {}\nHEIGHT {}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n",
        p.width, p.height
    );
    let bytes = [header.as_bytes(), p.pixels.as_flattened()].concat();
    Image::from_bytes(ImageFormat::Pnm, bytes)
        .to_image_data(SvgRenderer::new(Arc::new(())))
        .ok()
}

/// 1, 2, 4 or more: the largest part of a picture that still has a pixel for
/// each one shown.
fn halves(w: usize, h: usize, size: (f32, f32)) -> usize {
    let fits = |by: usize| (w / by) as f32 >= size.0 && (h / by) as f32 >= size.1;
    let mut by = 1;
    while by < 256 && fits(by * 2) {
        by *= 2;
    }
    by
}

impl Pictures {
    /// To be called before the items of a frame are painted.
    pub fn begin(&self) {
        let mut s = self.store.borrow_mut();
        s.frame += 1;
        s.wanted.clear();
    }

    /// The picture under `key`, to be shown `width` by `height` device
    /// pixels large.
    pub fn get(
        &self,
        media: Option<&BTreeMap<String, Media>>,
        key: &str,
        width: f32,
        height: f32,
    ) -> Option<Arc<RenderImage>> {
        let m = media?.get(key)?;
        let key = (m.bytes.as_ptr() as usize, m.bytes.len());
        let mut s = self.store.borrow_mut();
        let frame = s.frame;
        let entry = s.entries.entry(key).or_default();
        entry.used = frame;
        entry.bytes.get_or_insert_with(|| Arc::downgrade(&m.bytes));
        if entry.bad {
            return None;
        }
        let ready = entry.ready.clone();
        if ready.as_ref().is_some_and(|r| r.enough(width, height)) || entry.busy {
            return ready.map(|r| r.image);
        }
        let Some(format) = image_format(&m.content_type) else {
            entry.bad = true;
            return None;
        };
        if self.at_once || m.bytes.len() <= SMALL {
            let new = decode(format, m.bytes.to_vec(), (width, height));
            entry.bad = new.is_none();
            let old = std::mem::replace(&mut entry.ready, new);
            let image = entry.ready.as_ref().map(|r| r.image.clone());
            s.gone.extend(old.map(|r| r.image));
            return image;
        }
        match s.wanted.iter_mut().find(|w| w.key == key) {
            Some(w) => w.size = (w.size.0.max(width), w.size.1.max(height)),
            None => s.wanted.push(Want {
                key,
                format,
                bytes: m.bytes.clone(),
                size: (width, height),
            }),
        }
        ready.map(|r| r.image)
    }

    /// Another number whenever the picture looks different, for what is
    /// drawn once and kept. It counts as needed in this frame.
    pub fn version(&self, media: Option<&BTreeMap<String, Media>>, key: &str) -> u32 {
        let Some(m) = media.and_then(|m| m.get(key)) else {
            return 0;
        };
        let mut s = self.store.borrow_mut();
        let frame = s.frame;
        let key = (m.bytes.as_ptr() as usize, m.bytes.len());
        let Some(entry) = s.entries.get_mut(&key) else {
            return 0;
        };
        entry.used = frame;
        entry.ready.as_ref().map_or(0, |r| r.size.0 as u32)
    }

    /// To be called when the frame is painted: starts to decode what was
    /// missing in it, and forgets what has not been needed for longest.
    pub fn end(&self, window: &mut Window, cx: &App) {
        self.start(window, cx);
        let gone = {
            let mut s = self.store.borrow_mut();
            s.forget();
            std::mem::take(&mut s.gone)
        };
        for image in gone {
            window.drop_image(image).ok();
        }
    }

    fn start(&self, window: &Window, cx: &App) {
        loop {
            let want = {
                let mut s = self.store.borrow_mut();
                if s.working >= AT_ONCE || s.wanted.is_empty() {
                    return;
                }
                s.working += 1;
                let want = s.wanted.remove(0);
                if let Some(e) = s.entries.get_mut(&want.key) {
                    e.busy = true;
                }
                want
            };
            let key = want.key;
            let task = cx.background_executor().spawn(async move {
                // The bytes stay alive, so that their place means them.
                (
                    decode(want.format, want.bytes.to_vec(), want.size),
                    want.bytes,
                )
            });
            let store = self.store.clone();
            window
                .spawn(cx, async move |cx| {
                    let (new, _bytes) = task.await;
                    store.borrow_mut().came(key, new);
                    // The next frame asks for what is still missing.
                    cx.update(|window, _| window.refresh()).ok();
                })
                .detach();
        }
    }
}

impl Store {
    fn came(&mut self, key: Key, new: Option<Ready>) {
        self.working -= 1;
        let Some(e) = self.entries.get_mut(&key) else {
            return;
        };
        e.busy = false;
        match new {
            Some(new) => self.gone.extend(e.ready.replace(new).map(|old| old.image)),
            None => e.bad = true,
        }
    }

    fn forget(&mut self) {
        // Pictures of a document that is closed, or taken out of it for good.
        let dead = |e: &Entry| e.bytes.as_ref().is_some_and(|b| b.strong_count() == 0);
        let (entries, gone) = (&mut self.entries, &mut self.gone);
        entries.retain(|_, e| {
            let dead = !e.busy && dead(e);
            if dead {
                gone.extend(e.ready.take().map(|r| r.image));
            }
            !dead
        });
        let ready = self.entries.values().filter_map(|e| e.ready.as_ref());
        let mut bytes: usize = ready.map(Ready::bytes).sum();
        if bytes <= MOST {
            return;
        }
        let frame = self.frame;
        let idle = self
            .entries
            .iter()
            .filter(|(_, e)| e.used != frame && !e.busy);
        let mut idle: Vec<(u64, Key)> = idle.map(|(k, e)| (e.used, *k)).collect();
        idle.sort_unstable();
        for (_, key) in idle {
            if bytes <= MOST {
                return;
            }
            if let Some(r) = self.entries.remove(&key).and_then(|e| e.ready) {
                bytes -= r.bytes();
                self.gone.push(r.image);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture file of one colour.
    fn file(w: usize, h: usize) -> Vec<u8> {
        let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
        out.extend(std::iter::repeat_n([10u8, 20, 30], w * h).flatten());
        out
    }

    #[test]
    fn a_picture_is_kept_as_large_as_it_is_shown() {
        // 4000 x 3000 shown 700 wide: a quarter has 1000, an eighth only 500.
        assert_eq!(halves(4000, 3000, (700.0, 525.0)), 4);
        assert_eq!(halves(4000, 3000, (500.0, 375.0)), 8);
        assert_eq!(halves(4000, 3000, (2100.0, 1575.0)), 1);
        assert_eq!(halves(10, 10, (100.0, 100.0)), 1);
        let r = decode(ImageFormat::Pnm, file(400, 300), (90.0, 60.0)).unwrap();
        assert_eq!((r.size, r.whole), ((100, 75), false));
        assert_eq!(r.image.size(0), gpui::size(100.into(), 75.into()));
        // Blue, green, red, alpha.
        assert_eq!(r.image.as_bytes(0).unwrap()[..4], [30, 20, 10, 255]);
        assert!(r.enough(100.0, 75.0) && !r.enough(140.0, 105.0));
        assert!(decode(ImageFormat::Png, b"no picture".to_vec(), (9.0, 9.0)).is_none());
    }

    #[test]
    fn tiny_pictures_get_more_pixels() {
        // Two pixels beside each other, red and blue.
        let two = Picture::from_rgba(2, 1, &[255, 0, 0, 255, 0, 0, 255, 255]).unwrap();
        let p = enlarged(&two);
        assert_eq!((p.width, p.height), (256, 256));
        let row = &p.pixels[256 * 100..256 * 101];
        // The outer quarters are as they were, and the middle is half each.
        assert!(row[..64].iter().all(|c| *c == [255, 0, 0, 255]));
        assert!(row[192..].iter().all(|c| *c == [0, 0, 255, 255]));
        assert_eq!((row[127][0], row[128][2]), (128, 128));
        // Next to a clear pixel a color fades and does not turn gray.
        let clear = Picture::from_rgba(2, 1, &[255, 0, 0, 255, 0, 0, 0, 0]).unwrap();
        let p = enlarged(&clear);
        assert!(p.pixels.iter().all(|c| c[3] == 0 || c[0] == 255));
        // It still counts as the file's own size.
        let r = decode(ImageFormat::Pnm, file(1, 4), (300.0, 300.0)).unwrap();
        assert_eq!((r.size, r.whole), ((1, 4), true));
        assert_eq!(r.image.size(0), gpui::size(256.into(), 256.into()));
    }

    #[test]
    fn what_is_not_needed_goes_first() {
        let mut s = Store {
            frame: 9,
            ..Store::default()
        };
        let image = decode(ImageFormat::Pnm, file(1, 1), (1.0, 1.0))
            .unwrap()
            .image;
        // Three times 100 MB.
        for (k, used) in [(1, 9), (2, 3), (3, 7)] {
            let ready = Some(Ready {
                image: image.clone(),
                size: (5000, 5000),
                whole: true,
            });
            let entry = Entry {
                ready,
                used,
                ..Entry::default()
            };
            s.entries.insert((k, 0), entry);
        }
        s.forget();
        // Two are within the limit.
        let mut left: Vec<usize> = s.entries.keys().map(|k| k.0).collect();
        left.sort_unstable();
        assert_eq!((left, s.gone.len()), (vec![1, 3], 1));
    }
}
