//! A photo album: slides made of many pictures.

use ed_model::doc::{Align, Color, Emu};
use ed_model::slide_ops::SlideOp;
use ed_model::slides::{
    Background, Fill, LayoutId, Outline, Picture, PlaceholderKind, Shadow, ShadowSetting, Shape,
    ShapeKind, SlideError, SlideId, SlideSize, TextBody, TextLoc, Transform, slide_char,
};
use ed_text::Shaper;

use crate::editor::{SlideEditor, View};
use crate::shapes::picture_size;

/// So many pictures one album takes.
pub const MOST_PICTURES: usize = 1000;
const MARGIN: Emu = 457_200;
/// The height of a line of 18 points in a box.
const CAPTION: Emu = 369_332;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AlbumFrame {
    #[default]
    None,
    White,
    Black,
    Shadow,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Album {
    /// Stands on the first slide.
    pub title: String,
    /// 1, 2 or 4 pictures on a slide; 0 is one that fills it.
    pub on_slide: usize,
    /// The slides have titles to type.
    pub titles: bool,
    pub frame: AlbumFrame,
    /// The names of the files stand below the pictures.
    pub captions: bool,
}

/// The places for the pictures of one slide.
fn places(size: SlideSize, how: &Album) -> Vec<Transform> {
    if how.on_slide == 0 {
        return vec![Transform::new(0, 0, size.width, size.height)];
    }
    let (columns, rows) = match how.on_slide {
        1 => (1, 1),
        2 => (2, 1),
        _ => (2, 2),
    };
    let top = if how.titles { size.height / 4 } else { MARGIN };
    let width = ((size.width - MARGIN * (columns + 1)) / columns).max(1);
    let height = ((size.height - top - MARGIN * rows) / rows).max(1);
    let at = |r: Emu, c: Emu| {
        let (x, y) = (MARGIN + c * (width + MARGIN), top + r * (height + MARGIN));
        Transform::new(x, y, width, height)
    };
    (0..rows)
        .flat_map(|r| (0..columns).map(move |c| at(r, c)))
        .collect()
}

/// As large as fits into `room`, in its middle.
fn fitted((w, h): (u32, u32), room: Transform) -> Transform {
    let (w, h) = (w.max(1) as f64, h.max(1) as f64);
    let scale = (room.width as f64 / w).min(room.height as f64 / h);
    let width = ((w * scale).round() as Emu).max(1);
    let height = ((h * scale).round() as Emu).max(1);
    let x = room.x + (room.width - width) / 2;
    let y = room.y + (room.height - height) / 2;
    Transform::new(x, y, width, height)
}

fn without_ending(name: &str) -> String {
    let name = name.rsplit_once('.').map_or(name, |n| n.0);
    name.chars().filter(|c| slide_char(*c)).collect()
}

fn frame(s: &mut Shape, frame: AlbumFrame) {
    let line = |color, width| {
        Some(Outline {
            width: Some(width),
            fill: Some(Fill::Solid(Color::Rgb(color))),
            ..Outline::default()
        })
    };
    match frame {
        AlbumFrame::None => {}
        AlbumFrame::White => s.outline = line(0xFF_FFFF, 88_900),
        AlbumFrame::Black => s.outline = line(0, 38_100),
        AlbumFrame::Shadow => s.shadow = Some(ShadowSetting::On(Shadow::default())),
    }
}

impl<S: Shaper> SlideEditor<S> {
    /// Puts slides with the pictures behind the others; the first slide gets
    /// the title. `pictures` are the bytes and names of files. Gives the
    /// names of those that are no pictures.
    pub fn make_album(
        &mut self,
        pictures: Vec<(Vec<u8>, String)>,
        how: &Album,
    ) -> Result<Vec<String>, SlideError> {
        let kind = if how.titles { "titleOnly" } else { "blank" };
        let layouts = &self.deck.pres.layouts;
        let named = layouts.iter().find(|l| l.1.kind.as_deref() == Some(kind));
        let layout = named.or(layouts.iter().next()).map(|l| *l.0);
        let layout = layout.ok_or(SlideError::NoLayout(LayoutId(0)))?;

        let (mut good, mut bad) = (Vec::new(), Vec::new());
        for (bytes, name) in pictures.into_iter().take(MOST_PICTURES) {
            let size = picture_size(&bytes).unwrap_or((400, 300));
            match self.add_media(bytes, &name) {
                Ok(media) => good.push((media, size, without_ending(&name))),
                Err(_) => bad.push(name),
            }
        }
        let room = places(self.deck.pres.size, how);
        let words = how.captions && how.on_slide > 0;
        let mut ops: Vec<SlideOp> = self.album_title(&how.title).into_iter().collect();
        let end = self.slide_count();
        for (i, group) in good.chunks(room.len()).enumerate() {
            let mut shapes = Vec::new();
            for ((media, size, name), place) in group.iter().zip(&room) {
                let mut place = *place;
                if words {
                    place.height = (place.height - CAPTION).max(1);
                }
                let id = self.deck.pres.new_shape_id();
                let picture = Picture {
                    media: media.clone(),
                    crop: Default::default(),
                    clip: None,
                };
                let title = format!("Picture {}", id.0);
                let mut s = Shape::new(id, &title, ShapeKind::Picture(picture));
                s.description = name.clone();
                s.transform = Some(fitted(*size, place));
                frame(&mut s, how.frame);
                shapes.push(s);
                if words {
                    let y = place.y + place.height;
                    let below = Transform::new(place.x, y, place.width, CAPTION);
                    let mut s = Shape::text_box(self.deck.pres.new_shape_id(), below, name);
                    if let ShapeKind::Auto(a) = &mut s.kind {
                        for p in a.text.iter_mut().flat_map(|t| &mut t.paragraphs) {
                            p.format.align = Some(Align::Center);
                        }
                    }
                    shapes.push(s);
                }
            }
            let mut op = self.deck.pres.add_slide(layout, end)?;
            if let SlideOp::InsertSlide { index, slide, .. } = &mut op {
                *index = end + i;
                slide.shapes.extend(shapes);
                if how.on_slide == 0 {
                    // Around pictures of another shape.
                    slide.background = Background::Solid(Color::Rgb(0));
                }
            }
            ops.push(op);
        }
        self.history.end_merge();
        self.edit("Photo Album", None, ops, |pres, _| View {
            slide: pres.slide_ids().first().copied(),
            ..View::default()
        })?;
        Ok(bad)
    }

    /// The title into the first slide, where it has a place for one.
    fn album_title(&self, title: &str) -> Option<SlideOp> {
        let pres = &self.deck.pres;
        let id: SlideId = pres.slide_ids().first().copied()?;
        let s = pres.slide(id)?.shapes.iter().find(|s| {
            let kind = s.placeholder.as_ref().map(|p| &p.kind);
            matches!(
                kind,
                Some(PlaceholderKind::Title | PlaceholderKind::CenteredTitle)
            )
        })?;
        let clean: String = title.chars().filter(|c| slide_char(*c)).collect();
        let body = TextBody {
            paragraphs: TextBody::plain(&clean).paragraphs,
            ..s.text().cloned().unwrap_or_default()
        };
        Some(SlideOp::SetText {
            loc: TextLoc::shape(id, s.id),
            body: Some(Box::new(body)),
        })
    }
}

#[cfg(test)]
mod tests {
    use ed_text::FakeShaper;

    use super::*;

    /// The head of a PNG file, which is all that its size needs.
    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut out = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        out.extend(w.to_be_bytes());
        out.extend(h.to_be_bytes());
        out.extend([8, 2, 0, 0, 0, 0, 0, 0, 0]);
        out
    }

    fn album(how: Album, count: usize) -> SlideEditor<FakeShaper> {
        let mut e = SlideEditor::new(FakeShaper, ed_pptx::blank().unwrap().0);
        let mut all: Vec<_> = (0..count)
            .map(|i| (png(400, 200), format!("तस्बिर {i}.png")))
            .collect();
        all.push((b"no picture".to_vec(), "notes.txt".into()));
        assert_eq!(e.make_album(all, &how).unwrap(), ["notes.txt"]);
        e
    }

    fn shapes(e: &SlideEditor<FakeShaper>, slide: usize) -> Vec<Shape> {
        let pres = e.presentation();
        let id = pres.slide_ids()[slide];
        pres.slide(id).unwrap().shapes.clone()
    }

    fn pictures(e: &SlideEditor<FakeShaper>, slide: usize) -> Vec<Transform> {
        let all = shapes(e, slide).into_iter();
        all.filter(|s| matches!(s.kind, ShapeKind::Picture(_)))
            .filter_map(|s| s.transform)
            .collect()
    }

    #[test]
    fn pictures_are_spread_over_slides() {
        let e = album(
            Album {
                title: "Holidays".into(),
                on_slide: 4,
                titles: true,
                frame: AlbumFrame::Black,
                captions: true,
            },
            5,
        );
        assert_eq!(e.slide_count(), 3);
        assert_eq!(shapes(&e, 0)[0].text().unwrap().to_plain(), "Holidays");
        assert_eq!((pictures(&e, 1).len(), pictures(&e, 2).len()), (4, 1));
        // Twice as wide as high, inside the slide and apart from each other.
        let all = pictures(&e, 1);
        let size = e.presentation().size;
        for t in &all {
            assert!((t.width - 2 * t.height).abs() <= 2);
            assert!(t.x > 0 && t.x + t.width < size.width);
            assert!(t.y > 0 && t.y + t.height < size.height);
        }
        assert!(all[0].x + all[0].width < all[1].x);
        assert!(all[0].y + all[0].height < all[2].y);
        let words: Vec<String> = shapes(&e, 1)
            .iter()
            .filter_map(|s| Some(s.text()?.to_plain()))
            .filter(|t| !t.is_empty())
            .collect();
        assert_eq!(words, ["तस्बिर 0", "तस्बिर 1", "तस्बिर 2", "तस्बिर 3"]);
    }

    #[test]
    fn one_picture_can_fill_the_slide() {
        let mut e = album(Album::default(), 2);
        assert_eq!(e.slide_count(), 3);
        let t = pictures(&e, 1)[0];
        let size = e.presentation().size;
        assert_eq!((t.x, t.width), (0, size.width));
        assert!((t.y * 2 + t.height - size.height).abs() <= 1);
        e.undo();
        assert_eq!(e.slide_count(), 1);
    }
}
