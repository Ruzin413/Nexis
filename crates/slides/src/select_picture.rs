//! Another file for a picture, and a picture as it was in its file.

use ed_model::slide_ops::SlideOp;
use ed_model::slides::{Picture, Shape, ShapeId, ShapeKind, SlideError, SlideId, Transform};
use ed_text::Shaper;

use crate::SlideEditor;
use crate::shapes::{emu, picture_size};
use crate::text::px;

impl<S: Shaper> SlideEditor<S> {
    fn picture(&self) -> Option<(SlideId, ShapeId, &Shape, &Picture)> {
        let (slide, id) = (self.current_slide()?, self.selected_picture()?);
        let shape = self.deck.pres.shape(slide, id)?;
        match &shape.kind {
            ShapeKind::Picture(p) => Some((slide, id, shape, p)),
            _ => None,
        }
    }

    /// The bytes of another file in the same place, as wide as the picture
    /// is now.
    pub fn replace_picture(&mut self, bytes: Vec<u8>, name: &str) -> Result<(), SlideError> {
        if self.picture().is_none() {
            return Ok(());
        }
        let size = picture_size(&bytes);
        let media = self.add_media(bytes, name)?;
        let Some((slide, shape, _, old)) = self.picture() else {
            return Ok(());
        };
        let picture = Box::new(Picture {
            media,
            crop: Default::default(),
            ..old.clone()
        });
        let mut ops = vec![SlideOp::SetPicture {
            slide,
            shape,
            picture,
        }];
        let pres = &self.deck.pres;
        if let (Some(mut t), Some((w, h))) = (pres.placed_transform(slide, shape), size) {
            let high = (t.width as i128 * i128::from(h) / i128::from(w.max(1))) as i64;
            t.y += (t.height - high) / 2;
            t.height = high;
            ops.extend(pres.place_shapes(slide, &[(shape, t)])?);
        }
        self.history.end_merge();
        self.edit_keeping_view("Change Picture", ops)
    }

    /// Whole, upright, without line and shadow, in the size of the file.
    pub fn reset_picture(&mut self) -> Result<(), SlideError> {
        let Some((slide, shape, own, picture)) = self.picture() else {
            return Ok(());
        };
        let pres = &self.deck.pres;
        let mut ops = vec![SlideOp::SetCrop {
            slide,
            shape,
            crop: Default::default(),
        }];
        if own.outline.is_some() {
            ops.push(SlideOp::SetOutline {
                slide,
                shape,
                outline: None,
            });
        }
        if own.shadow.is_some() {
            ops.push(SlideOp::SetShadow {
                slide,
                shape,
                shadow: None,
            });
        }
        let size = pres.media.get(&picture.media);
        let size = size.and_then(|m| picture_size(&m.bytes));
        if let (Some(t), Some((w, h))) = (pres.placed_transform(slide, shape), size) {
            let (sw, sh) = (px(pres.size.width), px(pres.size.height));
            let fit = (sw / w.max(1) as f32).min(sh / h.max(1) as f32).min(1.0);
            let (width, height) = (emu(w as f32 * fit), emu(h as f32 * fit));
            let t = Transform::new(t.x, t.y, width, height);
            ops.extend(pres.place_shapes(slide, &[(shape, t)])?);
        }
        self.history.end_merge();
        self.edit_keeping_view("Reset Picture", ops)
    }
}
