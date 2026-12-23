//! What was said while a show was recorded: a sound on each slide, and the
//! time the slide stays.

use std::sync::Arc;

use ed_model::slide_ops::SlideOp;
use ed_model::slides::{
    Animation, AnimationStart, Clip, ClipSource, Picture, Shape, ShapeId, ShapeKind, SlideError,
    SlideId, Transform,
};
use ed_text::Shaper;

use crate::SlideEditor;
use crate::clips::ending_and_type;
use crate::png;
use crate::text::EMU_PER_PX;

/// One slide of a recorded show.
pub struct Said {
    pub slide: SlideId,
    /// Milliseconds the slide was there.
    pub time: u32,
    /// The sound file: its name and what is in it.
    pub sound: Option<(String, Vec<u8>)>,
}

/// Pixels of the speaker in the corner.
const SIDE: f32 = 48.0;

fn narration(s: &Shape) -> bool {
    s.clip().is_some_and(|c| c.narration)
}

impl<S: Shaper> SlideEditor<S> {
    /// Whether anything was said on the slides, or on this one.
    pub fn has_narration(&self, only: Option<SlideId>) -> bool {
        let p = self.presentation();
        let on = |id: &SlideId| p.slide(*id).is_some_and(|s| s.shapes.iter().any(narration));
        match only {
            Some(id) => on(&id),
            None => p.slide_ids().iter().any(on),
        }
    }

    /// Keeps a recording, in the place of the one before on these slides.
    pub fn keep_recording(&mut self, all: Vec<Said>) -> Result<(), SlideError> {
        let times: Vec<_> = all.iter().map(|s| (s.slide, s.time)).collect();
        let mut ops = Vec::new();
        for said in all {
            let slide = said.slide;
            let Some((name, bytes)) = said.sound else {
                continue;
            };
            ops.extend(self.silence(slide)?);
            let Some((end, kind)) = ending_and_type(&name) else {
                return Err(SlideError::NoMedia(name));
            };
            let source = ClipSource::Inside(self.keep(bytes, &end, kind));
            let media = self.keep(png::speaker(), "png", "image/png");
            let clip = Clip {
                narration: true,
                hide: true,
                ..Clip::new(true, source)
            };
            let picture = Picture {
                media,
                crop: Default::default(),
                clip: Some(Arc::new(clip)),
            };
            let id = self.deck.pres.new_shape_id();
            let mut shape = Shape::new(id, "Narration", ShapeKind::Picture(picture));
            let (w, h) = self.slide_size();
            let emu = |v: f32| (f64::from(v) * f64::from(EMU_PER_PX)).round() as i64;
            let at = |long: f32| emu(long - SIDE * 1.25);
            shape.transform = Some(Transform::new(at(w), at(h), emu(SIDE), emu(SIDE)));
            let s = self.deck.pres.slide(slide);
            let s = s.ok_or(SlideError::NoSlide(slide))?;
            let old: Vec<ShapeId> = s
                .shapes
                .iter()
                .filter(|s| narration(s))
                .map(|s| s.id)
                .collect();
            let mut animations = s.animations.clone();
            animations.retain(|a| !old.contains(&a.shape));
            // With the first effects, which do not wait for its end.
            animations.insert(0, Animation::play(id, AnimationStart::WithPrevious, 1));
            ops.push(SlideOp::InsertShape {
                slide,
                index: s.shapes.len() - old.len(),
                shape: Box::new(shape),
            });
            ops.push(SlideOp::SetAnimations { slide, animations });
        }
        ops.extend(self.timings(&times));
        self.change("Record", ops)
    }

    /// Takes away what was said on all slides, or on this one.
    pub fn clear_narration(&mut self, only: Option<SlideId>) -> Result<(), SlideError> {
        let all = match only {
            Some(id) => vec![id],
            None => self.presentation().slide_ids().to_vec(),
        };
        let mut ops = Vec::new();
        for slide in all {
            ops.extend(self.silence(slide)?);
        }
        self.change("Clear Narration", ops)
    }

    fn silence(&self, slide: SlideId) -> Result<Vec<SlideOp>, SlideError> {
        let p = self.presentation();
        let s = p.slide(slide).ok_or(SlideError::NoSlide(slide))?;
        let old: Vec<ShapeId> = s
            .shapes
            .iter()
            .filter(|s| narration(s))
            .map(|s| s.id)
            .collect();
        if old.is_empty() {
            return Ok(Vec::new());
        }
        let mut ops = p.delete_shapes(slide, &old)?;
        // The effect that plays it goes too.
        let mut animations = s.animations.clone();
        animations.retain(|a| !old.contains(&a.shape));
        ops.push(SlideOp::SetAnimations { slide, animations });
        Ok(ops)
    }
}

#[cfg(test)]
mod tests {
    use ed_text::FakeShaper;

    use super::*;

    #[test]
    fn a_recording_comes_goes_and_is_replaced() {
        let mut e = SlideEditor::new(FakeShaper, ed_pptx::blank().unwrap().0);
        let slide = e.presentation().slide_ids()[0];
        let before = e.presentation().slide(slide).unwrap().clone();
        let said = |text: &str, time| {
            let sound = Some(("a.wav".to_string(), text.as_bytes().to_vec()));
            vec![Said { slide, time, sound }]
        };
        e.keep_recording(said("one", 2500)).unwrap();
        let s = e.presentation().slide(slide).unwrap();
        assert_eq!(s.transition.as_ref().unwrap().after, Some(2500));
        assert_eq!(s.shapes.len(), before.shapes.len() + 1);
        assert!(e.has_narration(None) && e.has_narration(Some(slide)));
        e.keep_recording(said("two", 4000)).unwrap();
        let s = e.presentation().slide(slide).unwrap();
        assert_eq!(s.shapes.len(), before.shapes.len() + 1);
        assert_eq!(s.animations.len(), 1);
        let key = s.shapes.last().unwrap().clip().unwrap().media().unwrap();
        assert_eq!(&*e.presentation().media[key].bytes, b"two");
        e.clear_narration(None).unwrap();
        let s = e.presentation().slide(slide).unwrap();
        assert_eq!(s.shapes, before.shapes);
        assert!(s.animations.is_empty() && !e.has_narration(None));
        // Its time stays.
        assert_eq!(s.transition.as_ref().unwrap().after, Some(4000));
        for _ in 0..3 {
            e.undo();
        }
        assert_eq!(e.presentation().slide(slide), Some(&before));
    }
}
