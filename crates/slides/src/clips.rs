//! Videos and sounds on slides: putting one there, and changing how it
//! looks and plays.

use std::sync::Arc;

use ed_model::doc::Media;
use ed_model::slide_ops::SlideOp;
use ed_model::slides::{
    Animation, Clip, ClipSource, ClipStart, Picture, Shape, ShapeId, ShapeKind, SlideError,
    SlideId, Transform,
};
use ed_text::Shaper;

use crate::editor::{SlideEditor, View};
use crate::png;
use crate::text::EMU_PER_PX;

/// A larger file is not taken into the presentation but stays where it is:
/// a presentation is held in memory whole.
pub const LARGEST_INSIDE: u64 = 128 << 20;

/// The files taken: the end of the name, whether it is a sound, the type.
const KINDS: [(&str, bool, &str); 17] = [
    ("aac", true, "audio/aac"),
    ("aiff", true, "audio/aiff"),
    ("flac", true, "audio/flac"),
    ("m4a", true, "audio/mp4"),
    ("mid", true, "audio/mid"),
    ("mp3", true, "audio/mpeg"),
    ("wav", true, "audio/x-wav"),
    ("wma", true, "audio/x-ms-wma"),
    ("avi", false, "video/avi"),
    ("m4v", false, "video/mp4"),
    ("mkv", false, "video/x-matroska"),
    ("mov", false, "video/quicktime"),
    ("mp4", false, "video/mp4"),
    ("mpeg", false, "video/mpeg"),
    ("mpg", false, "video/mpeg"),
    ("webm", false, "video/webm"),
    ("wmv", false, "video/x-ms-wmv"),
];

fn ending(name: &str) -> String {
    let end = name.rsplit_once('.').map_or("", |n| n.1);
    end.to_lowercase()
}

/// Whether the file with this name is a sound or a video; `None` when it is
/// neither.
pub fn is_sound(name: &str) -> Option<bool> {
    let end = ending(name);
    KINDS.iter().find(|k| k.0 == end).map(|k| k.1)
}

/// The end of a file's name and the type of what is in it.
pub(crate) fn ending_and_type(name: &str) -> Option<(String, &'static str)> {
    let end = ending(name);
    let kind = KINDS.iter().find(|k| k.0 == end)?.2;
    Some((end, kind))
}

/// A file for a slide.
pub struct NewClip {
    /// The file's name.
    pub name: String,
    /// What is in it, or where it stays.
    pub from: Result<Vec<u8>, String>,
    /// Milliseconds.
    pub length: u32,
    /// Its picture as a PNG file, and how large the video is.
    pub picture: Option<(Vec<u8>, (u32, u32))>,
}

impl<S: Shaper> SlideEditor<S> {
    fn here(&self) -> Result<SlideId, SlideError> {
        self.deck.view.slide.ok_or(SlideError::NoSlide(SlideId(0)))
    }

    /// Media is not an edit: what is not used is left out when saving.
    pub(crate) fn keep(&mut self, bytes: Vec<u8>, end: &str, content_type: &str) -> String {
        let all = &mut self.deck.pres.media;
        if let Some((key, _)) = all.iter().find(|(_, m)| *m.bytes == *bytes) {
            return key.clone();
        }
        let key = (1..)
            .map(|n| format!("/ppt/media/media{n}.{end}"))
            .find(|k| !all.contains_key(k));
        let key = key.unwrap_or_default();
        let new = Media {
            content_type: content_type.into(),
            bytes: bytes.into(),
        };
        all.insert(key.clone(), new);
        key
    }

    /// Puts a video or sound on the slide. It plays in its turn, and a click
    /// on it pauses it.
    pub fn insert_clip(&mut self, new: NewClip) -> Result<ShapeId, SlideError> {
        let slide = self.here()?;
        let end = ending(&new.name);
        let Some((_, sound, content_type)) = KINDS.iter().find(|k| k.0 == end).copied() else {
            return Err(SlideError::NoMedia(new.name));
        };
        let source = match new.from {
            Ok(bytes) => ClipSource::Inside(self.keep(bytes, &end, content_type)),
            Err(path) => ClipSource::Linked(path),
        };
        let (sw, sh) = self.slide_size();
        let (poster, (w, h)) = match new.picture.filter(|_| !sound) {
            Some((png, (w, h))) => {
                let (w, h) = (w.max(1) as f32, h.max(1) as f32);
                let fit = (sw * 0.8 / w).min(sh * 0.8 / h).min(1.0);
                (png, (w * fit, h * fit))
            }
            None if sound => (png::speaker(), (64.0, 64.0)),
            // Black until it plays.
            None => (
                png::png(2, 2, &[0; 12], false),
                (sw * 0.5, sw * 0.5 * 9.0 / 16.0),
            ),
        };
        let media = self.keep(poster, "png", "image/png");
        let picture = Picture {
            media,
            crop: Default::default(),
            clip: Some(Arc::new(Clip::new(sound, source))),
        };
        let id = self.deck.pres.new_shape_id();
        let name = new.name.rsplit_once('.').map_or(&*new.name, |n| n.0);
        let mut shape = Shape::new(id, name, ShapeKind::Picture(picture));
        let emu = |v: f32| (f64::from(v) * f64::from(EMU_PER_PX)).round() as i64;
        shape.transform = Some(Transform::new(
            emu((sw - w) / 2.0),
            emu((sh - h) / 2.0),
            emu(w),
            emu(h),
        ));
        let s = self.deck.pres.slide(slide);
        let s = s.ok_or(SlideError::NoSlide(slide))?;
        let mut animations = s.with_clip_start(id, ClipStart::InTurn, new.length);
        animations.push(Animation::pause(id));
        ed_model::slides::sort_by_trigger(&mut animations);
        let ops = vec![
            SlideOp::InsertShape {
                slide,
                index: s.shapes.len(),
                shape: Box::new(shape),
            },
            SlideOp::SetAnimations { slide, animations },
        ];
        self.history.end_merge();
        let label = if sound {
            "Insert audio"
        } else {
            "Insert video"
        };
        self.edit(label, None, ops, move |_, v| View {
            shapes: vec![id],
            text: None,
            ..v.clone()
        })?;
        Ok(id)
    }

    /// The selected video or sound.
    pub fn selected_clip(&self) -> Option<(ShapeId, &Picture, &Clip)> {
        let [id] = self.deck.view.shapes[..] else {
            return None;
        };
        let shape = self
            .deck
            .pres
            .slide(self.deck.view.slide?)?
            .find_shape(id)?;
        match &shape.kind {
            ShapeKind::Picture(p) => Some((id, p, p.clip.as_deref()?)),
            _ => None,
        }
    }

    pub fn change_clip(
        &mut self,
        label: &str,
        change: impl FnOnce(&mut Clip),
    ) -> Result<(), SlideError> {
        let Some((shape, picture, clip)) = self.selected_clip() else {
            return Ok(());
        };
        let mut new = clip.clone();
        change(&mut new);
        if new == *clip {
            return Ok(());
        }
        let picture = Picture {
            clip: Some(Arc::new(new)),
            ..picture.clone()
        };
        self.set_picture(label, shape, picture)
    }

    /// Another picture stands for the selected video while it does not play.
    pub fn set_poster(&mut self, bytes: Vec<u8>, name: &str) -> Result<(), SlideError> {
        let media = self.add_media(bytes, name)?;
        let Some((shape, picture, _)) = self.selected_clip() else {
            return Ok(());
        };
        let picture = Picture {
            media,
            crop: Default::default(),
            clip: picture.clip.clone(),
        };
        self.set_picture("Poster frame", shape, picture)
    }

    fn set_picture(
        &mut self,
        label: &str,
        shape: ShapeId,
        picture: Picture,
    ) -> Result<(), SlideError> {
        let op = SlideOp::SetPicture {
            slide: self.here()?,
            shape,
            picture: Box::new(picture),
        };
        self.change(label, vec![op])
    }

    /// Leaves out these milliseconds at the start and the end of the
    /// selected clip, whose file is `length` milliseconds long.
    pub fn trim_clip(&mut self, cut: [u32; 2], length: u32) -> Result<(), SlideError> {
        let slide = self.here()?;
        let (Some((shape, picture, clip)), Some(s)) =
            (self.selected_clip(), self.deck.pres.slide(slide))
        else {
            return Ok(());
        };
        if clip.cut == cut {
            return Ok(());
        }
        let new = Clip {
            cut,
            ..clip.clone()
        };
        let picture = Picture {
            clip: Some(Arc::new(new)),
            ..picture.clone()
        };
        let mut ops = vec![SlideOp::SetPicture {
            slide,
            shape,
            picture: Box::new(picture),
        }];
        // What comes after it does not wait for what is left out.
        let left = length.saturating_sub(cut[0]).saturating_sub(cut[1]);
        let animations = s.with_clip_start(shape, s.clip_start(shape), left.max(1));
        if animations != s.animations {
            ops.push(SlideOp::SetAnimations { slide, animations });
        }
        self.change("Trim", ops)
    }

    pub fn clip_start(&self) -> Option<ClipStart> {
        let (id, ..) = self.selected_clip()?;
        let slide = self.deck.pres.slide(self.deck.view.slide?)?;
        Some(slide.clip_start(id))
    }

    /// `length` is how many milliseconds the clip takes, for the effects
    /// after it.
    pub fn set_clip_start(&mut self, start: ClipStart, length: u32) -> Result<(), SlideError> {
        let slide = self.here()?;
        let Some((id, ..)) = self.selected_clip() else {
            return Ok(());
        };
        let Some(s) = self.deck.pres.slide(slide) else {
            return Ok(());
        };
        let mut animations = s.with_clip_start(id, start, length);
        ed_model::slides::sort_by_trigger(&mut animations);
        if animations == s.animations {
            return Ok(());
        }
        self.change("Start", vec![SlideOp::SetAnimations { slide, animations }])
    }
}

#[cfg(test)]
mod tests {
    use ed_text::FakeShaper;

    use super::*;

    fn editor() -> SlideEditor<FakeShaper> {
        SlideEditor::new(FakeShaper, ed_pptx::blank().unwrap().0)
    }

    fn film() -> NewClip {
        NewClip {
            name: "मेरो film.MP4".into(),
            from: Ok(b"film".to_vec()),
            length: 6000,
            picture: Some((png::png(1, 1, &[1, 2, 3], false), (1920, 1080))),
        }
    }

    #[test]
    fn a_video_comes_and_goes_in_one_step() {
        let mut e = editor();
        let before = e.presentation().clone();
        let id = e.insert_clip(film()).unwrap();
        let slide = e.presentation().slide_ids()[0];
        let s = e.presentation().slide(slide).unwrap();
        assert_eq!(s.clip_start(id), ClipStart::InTurn);
        assert_eq!(s.animations.len(), 2);
        assert_eq!(s.animations[1].trigger, Some(id));
        let shape = s.find_shape(id).unwrap();
        assert_eq!(shape.name, "मेरो film");
        let clip = shape.clip().unwrap();
        let media = e.presentation().media.get(clip.media().unwrap()).unwrap();
        assert_eq!(media.content_type, "video/mp4");
        let t = shape.transform.unwrap();
        assert_eq!((t.width * 9 / 16 - t.height).abs() / 1000, 0);
        e.undo();
        let old = before.slide(slide).unwrap();
        assert_eq!(e.presentation().slide(slide).unwrap(), old);
    }

    #[test]
    fn a_clip_changes_with_undo() {
        let mut e = editor();
        e.insert_clip(film()).unwrap();
        e.change_clip("Trim", |c| c.cut = [100, 200]).unwrap();
        e.set_clip_start(ClipStart::Alone, 5700).unwrap();
        assert_eq!(e.clip_start(), Some(ClipStart::Alone));
        e.set_clip_start(ClipStart::Clicked, 5700).unwrap();
        assert_eq!(e.clip_start(), Some(ClipStart::Clicked));
        e.set_clip_start(ClipStart::Alone, 5700).unwrap();
        let before = e.animations().to_vec();
        e.trim_clip([1000, 0], 6000).unwrap();
        assert_eq!(e.animations()[0].duration, 5000);
        e.undo();
        assert_eq!(e.animations(), before);
        e.undo();
        // The click on it is still there.
        assert_eq!(e.animations().len(), 1);
        e.set_poster(png::speaker(), "p.png").unwrap();
        assert_eq!(e.selected_clip().unwrap().2.cut, [100, 200]);
        for _ in 0..4 {
            e.undo();
        }
        assert_eq!(e.selected_clip().unwrap().2.cut, [0, 0]);
        assert_eq!(e.clip_start(), Some(ClipStart::InTurn));
    }

    #[test]
    fn only_videos_and_sounds_are_taken() {
        assert_eq!(is_sound("a.b.Mp3"), Some(true));
        assert_eq!(is_sound("a.mov"), Some(false));
        assert_eq!(is_sound("mp3"), None);
        let bad = NewClip {
            name: "a.exe".into(),
            ..film()
        };
        assert!(editor().insert_clip(bad).is_err());
    }
}
