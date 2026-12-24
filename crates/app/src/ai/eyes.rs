//! What the chat model sees of slides: they are drawn into memory as the
//! window would show them, and checked for what looks wrong.

use std::collections::HashMap;
use std::sync::Arc;

use ed_ai_tools::{Seen, SlideEyes};
use ed_model::slides::{Presentation, SlideId};
use ed_render::{Affine, Color};
use ed_slides::Renderer;
use ed_slides::check::{Finding, check};
use ed_text::TextShaper;
use ed_ui::chat::Drawing;
use gpui::{Image, ImageFormat};

use crate::canvas::{Area, Artist, Canvas};
use crate::print::source::FromMedia;
use crate::view::objects_drawn::png;

/// Width of the picture of one slide, and of each when there are several.
const ALONE: usize = 1000;
const BESIDE: usize = 640;
/// Of one slide in the chat, for screens of twice the density.
pub(super) const SMALL: usize = 544;
const GAP: usize = 12;
const COLUMNS: usize = 2;
pub(super) const BETWEEN: Color = Color(0x8080_80FF);
pub(super) const WHITE: Color = Color(0xFFFF_FFFF);
/// Problems told of one slide; more would only cost.
const MOST_PROBLEMS: usize = 8;

/// Keeps fonts and laid-out slides from one look to the next.
#[derive(Default)]
pub struct Eyes {
    tools: Option<(Renderer<TextShaper>, TextShaper)>,
    artist: Artist,
}

impl Eyes {
    fn ready(&mut self) {
        if self.tools.is_none() {
            let shapers = crate::fonts::shaper().and_then(|a| Ok((a, crate::fonts::shaper()?)));
            self.tools = shapers.ok().map(|(a, b)| (Renderer::new(a), b));
        }
    }

    /// Slides for the chat, small.
    pub fn drawing(&mut self, pres: &Presentation, slides: &[SlideId]) -> Option<Drawing> {
        self.ready();
        let (renderer, shaper) = self.tools.as_mut()?;
        card_picture(draw(
            renderer,
            shaper,
            &mut self.artist,
            pres,
            slides,
            SMALL,
        )?)
    }
}

/// A PNG for a card in the chat.
pub(super) fn card_picture(png: Vec<u8>) -> Option<Drawing> {
    let size = ed_editor::picture::picture_size(&png)?;
    Some(Drawing {
        image: Arc::new(Image::from_bytes(ImageFormat::Png, png)),
        size,
    })
}

impl SlideEyes for Eyes {
    fn look(&mut self, pres: &Presentation, slides: &[SlideId], picture: bool) -> Seen {
        self.ready();
        let Some((renderer, shaper)) = &mut self.tools else {
            return Seen::default();
        };
        let (mut problems, mut advice) = (Vec::new(), Vec::new());
        for id in slides {
            let found = check(renderer, pres, *id);
            let (soft, hard): (Vec<_>, Vec<_>) = found.iter().partition(|f| f.is_advice());
            let words = |all: Vec<&Finding>| -> Vec<String> {
                all.iter().take(MOST_PROBLEMS).map(|f| f.words()).collect()
            };
            problems.push(words(hard));
            advice.push(words(soft));
        }
        let picture = picture
            .then(|| draw(renderer, shaper, &mut self.artist, pres, slides, ALONE))
            .flatten();
        Seen {
            picture,
            problems,
            advice,
        }
    }
}

/// The slides in one picture, row by row.
fn draw(
    renderer: &mut Renderer<TextShaper>,
    shaper: &TextShaper,
    artist: &mut Artist,
    pres: &Presentation,
    slides: &[SlideId],
    alone: usize,
) -> Option<Vec<u8>> {
    let first = renderer.scene(pres, *slides.first()?)?;
    let (columns, wide) = match slides.len() {
        1 => (1, alone),
        _ => (COLUMNS, alone * BESIDE / ALONE),
    };
    let scale = wide as f32 / first.width.max(1.0);
    let high = ((first.height * scale).round() as usize).clamp(1, 4 * wide);
    let rows = slides.len().div_ceil(columns);
    let whole = Area {
        left: 0,
        top: 0,
        width: columns * wide + (columns - 1) * GAP,
        height: rows * high + (rows - 1) * GAP,
    };
    let mut canvas = Canvas::new(whole, BETWEEN);
    let mut pictures = HashMap::new();
    for (i, id) in slides.iter().enumerate() {
        let Some(scene) = renderer.scene(pres, *id) else {
            continue;
        };
        let at = Area {
            left: (i % columns * (wide + GAP)) as i32,
            top: (i / columns * (high + GAP)) as i32,
            width: wide,
            height: high,
        };
        // On a canvas of its own: what leaves the slide is cut.
        let mut part = Canvas::new(at, WHITE);
        let map = Affine([scale, 0.0, 0.0, scale, at.left as f32, at.top as f32]);
        let mut sources = FromMedia {
            media: &pres.media,
            pictures: &mut pictures,
            shaper,
        };
        artist.draw(&scene.items, &map, &mut part, &mut sources);
        canvas.paint(&part);
    }
    let dots: Vec<u8> = canvas
        .pixels
        .iter()
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    Some(png(whole.width, whole.height, &dots))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed_editor::picture::picture_size;

    #[test]
    fn slides_are_seen_as_one_picture() {
        let (pres, _) = ed_pptx::blank().unwrap();
        let id = pres.slide_ids()[0];
        let mut eyes = Eyes::default();
        let one = eyes.look(&pres, &[id], true);
        // Sixteen to nine.
        assert_eq!(picture_size(&one.picture.unwrap()), Some((1000, 563)));
        // Both places of a new title slide are empty.
        assert_eq!(one.problems.len(), 1);
        assert_eq!(one.problems[0].len(), 2, "{:?}", one.problems);
        let three = eyes.look(&pres, &[id, id, id], true).picture.unwrap();
        assert_eq!(picture_size(&three), Some((1292, 732)));
        assert!(eyes.look(&pres, &[id], false).picture.is_none());
    }
}
