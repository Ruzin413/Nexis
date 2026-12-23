//! A placeholder taken out of its slide, with the look it has there.

use super::*;

impl Presentation {
    /// A copy of a shape that looks the same without its placeholder: what
    /// it inherits from the layout and the master is its own.
    pub fn apart(&self, slide: SlideId, shape: ShapeId) -> Option<Shape> {
        let mut s = self.shape(slide, shape)?.clone();
        if s.placeholder.is_none() {
            return Some(s);
        }
        let from = self.inherited(slide, shape);
        if s.fill.is_none()
            && let Some(x) = from.iter().find(|x| x.fill.is_some())
        {
            (s.fill, s.fill_detail) = (x.fill.clone(), x.fill_detail.clone());
        }
        for line in from.iter().filter_map(|x| x.outline.as_ref()) {
            let own = s.outline.get_or_insert_default();
            own.width = own.width.or(line.width);
            own.fill = own.fill.take().or_else(|| line.fill.clone());
            own.dash = own.dash.take().or_else(|| line.dash.clone());
        }
        s.style = s
            .style
            .or_else(|| from.iter().find_map(|x| x.style.clone()));
        let loc = TextLoc::shape(slide, shape);
        let props = self.body_props(slide, shape);
        let levels = [0u8, 1, 2, 3, 4, 5, 6, 7, 8].map(|level| {
            let mut all = LevelStyle::default();
            for l in self.level_chain(loc, level) {
                all.para = all.para.overlay(&l.para);
                all.chars = all.chars.overlay(&l.chars);
            }
            (all.para.origin, all.chars.origin) = (None, None);
            Some(all)
        });
        if let ShapeKind::Auto(a) = &mut s.kind
            && let Some(t) = &mut a.text
        {
            t.props = props;
            t.list_style = ListStyle {
                levels: Box::new(levels),
            };
        }
        Some(s)
    }
}
