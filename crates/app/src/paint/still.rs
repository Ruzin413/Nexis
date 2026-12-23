//! A picture of a whole page, to move it as one.

use super::*;

impl Painter {
    /// `items` on `color`, `scale` times as large, `across` and `down`
    /// pixels of it. The one who asks for it has to drop it from the window.
    pub fn still<S: Shaper>(
        &mut self,
        items: &[Item],
        scale: f32,
        (across, down): (usize, usize),
        color: Color,
        with: (&S, Option<&BTreeMap<String, Media>>),
    ) -> Option<Arc<RenderImage>> {
        let area = Area {
            left: 0,
            top: 0,
            width: across,
            height: down,
        };
        self.drawn_on(items, scale, area, color, with).image()
    }

    /// The pixels of `area` of `items`, `scale` times as large.
    pub fn drawn_on<S: Shaper>(
        &mut self,
        items: &[Item],
        scale: f32,
        area: Area,
        color: Color,
        with: (&S, Option<&BTreeMap<String, Media>>),
    ) -> Canvas {
        let map = Affine([scale, 0.0, 0.0, scale, 0.0, 0.0]);
        self.drawn_by(items, &map, area, color, with)
    }

    /// The pixels of `area` of `items` as `map` puts them.
    pub fn drawn_by<S: Shaper>(
        &mut self,
        items: &[Item],
        map: &Affine,
        area: Area,
        color: Color,
        (shaper, media): (&S, Option<&BTreeMap<String, Media>>),
    ) -> Canvas {
        let mut canvas = Canvas::new(area, color);
        let mut artist = std::mem::take(&mut self.artist);
        let mut sources = FromPainter {
            painter: self,
            shaper,
            media,
        };
        artist.draw(items, map, &mut canvas, &mut sources);
        self.artist = artist;
        canvas
    }
}
