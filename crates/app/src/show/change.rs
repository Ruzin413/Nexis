//! Paints a transition: pieces of the pictures of two slides.

use std::sync::Arc;

use ed_slides::transitions::{Of, Piece, pieces};
use gpui::{
    Bounds, ContentMask, Corners, Div, Pixels, RenderImage, Window, div, fill, point, prelude::*,
    px, rgb, rgba, size,
};

use super::fit;

/// The two slides as they were when the change began.
#[derive(Clone, Default)]
pub struct Stills {
    /// `None` is black.
    pub old: Option<Arc<RenderImage>>,
    pub new: Option<Arc<RenderImage>>,
}

impl Stills {
    /// Frees what the window keeps of them.
    pub fn drop_from(self, window: &mut Window) {
        for image in [self.old, self.new].into_iter().flatten() {
            window.drop_image(image).ok();
        }
    }
}

/// `r` in fractions of `of`.
pub fn within(of: Bounds<Pixels>, r: ed_render::Rect) -> Bounds<Pixels> {
    Bounds::new(
        point(
            of.origin.x + of.size.width * r.x,
            of.origin.y + of.size.height * r.y,
        ),
        size(of.size.width * r.w, of.size.height * r.h),
    )
}

/// Where the whole picture lies when its part `from` fills `to`.
pub fn whole_of(from: ed_render::Rect, to: ed_render::Rect) -> ed_render::Rect {
    let (sx, sy) = (to.w / from.w.max(1e-6), to.h / from.h.max(1e-6));
    ed_render::Rect::new(to.x - from.x * sx, to.y - from.y * sy, sx, sy)
}

fn paint(piece: &Piece, stills: &Stills, page: Bounds<Pixels>, window: &mut Window) {
    let to = within(page, piece.to);
    let image = match piece.of {
        Of::Old => stills.old.as_ref(),
        Of::New => stills.new.as_ref(),
        Of::Color(c) => {
            window.paint_quad(fill(to, rgb(c)));
            None
        }
    };
    if let Some(image) = image {
        let whole = within(page, whole_of(piece.from, piece.to));
        window
            .paint_image(to, whole, Corners::default(), image.clone(), 0, false)
            .ok();
    } else if !matches!(piece.of, Of::Color(_)) {
        window.paint_quad(fill(to, rgb(0)));
    }
    if piece.shade > 0.0 {
        let dark = (piece.shade.min(1.0) * 255.0) as u32;
        window.paint_quad(fill(to, rgba(dark)));
    }
}

/// The transition `key` at `k` from 0 to 1, for a page this wide and high,
/// fitted into the parent.
pub fn layers(key: &str, k: f32, page: (f32, f32), chance: u64, stills: &Stills) -> Vec<Div> {
    let mut all = pieces(key, k, page.0 / page.1.max(1.0), chance);
    all.retain(|p| p.alpha > 0.0 && p.to.w > 0.0 && p.to.h > 0.0);
    // What is see-through to the same degree is one layer.
    all.chunk_by(|a, b| a.alpha == b.alpha)
        .map(|run| {
            let (run, stills) = (run.to_vec(), stills.clone());
            let alpha = run[0].alpha;
            let painted = gpui::canvas(
                |_, _, _| {},
                move |b, _, window, _| {
                    let (w, h) = (b.size.width.as_f32(), b.size.height.as_f32());
                    let (s, corner) = fit(w, h, page.0, page.1);
                    let page = Bounds::new(
                        point(b.origin.x + px(corner.x), b.origin.y + px(corner.y)),
                        size(px(page.0 * s), px(page.1 * s)),
                    );
                    window.with_content_mask(Some(ContentMask { bounds: page }), |window| {
                        for piece in &run {
                            paint(piece, &stills, page, window);
                        }
                    });
                },
            );
            let layer = div().absolute().size_full().opacity(alpha);
            layer.child(painted.size_full())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed_render::Rect;

    #[test]
    fn a_part_is_where_it_belongs_in_the_whole() {
        let from = Rect::new(0.5, 0.25, 0.25, 0.5);
        // In place it is the page itself.
        assert_eq!(whole_of(from, from), Rect::new(0.0, 0.0, 1.0, 1.0));
        // Twice as large, its corner in the corner.
        let to = Rect::new(0.0, 0.0, 0.5, 1.0);
        assert_eq!(whole_of(from, to), Rect::new(-1.0, -0.5, 2.0, 2.0));
    }
}
