//! Slides of other presentations put after the one shown.

use std::collections::BTreeMap;

use ed_model::doc::Media;
use ed_model::slide_ops::{MasterPages, SlideOp};
use ed_model::slides::{Slide, SlideError, SlideId};
use ed_text::Shaper;

use crate::editor::{SlideEditor, View};

/// Where slides from elsewhere go.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SlidePlace {
    /// After the one shown.
    #[default]
    Here,
    First,
    After(SlideId),
    /// Where this one is, which goes.
    Instead(SlideId),
}

impl<S: Shaper> SlideEditor<S> {
    /// Puts these slides there, with the masters and media they
    /// bring, as one undo step. The last of them is shown then.
    pub fn insert_slides(
        &mut self,
        slides: Vec<(SlideId, Slide)>,
        pages: Option<MasterPages>,
        media: BTreeMap<String, Media>,
        place: SlidePlace,
    ) -> Result<(), SlideError> {
        let Some(last) = slides.last().map(|s| s.0) else {
            return Ok(());
        };
        let label = match (place, slides.len()) {
            (SlidePlace::Instead(_), _) => "Accept Change",
            (_, 1) => "Reuse slide",
            _ => "Reuse slides",
        };
        // Media is not an edit: what is not used is left out when saving.
        self.deck.pres.media.extend(media);
        let after = |id| self.deck.pres.slide_index(id).map(|i| i + 1);
        let at = match place {
            _ if self.slide_count() == 0 => 0,
            SlidePlace::First => 0,
            SlidePlace::Here => self.current() + 1,
            SlidePlace::After(id) | SlidePlace::Instead(id) => {
                after(id).ok_or(SlideError::NoSlide(id))?
            }
        };
        let section = match place {
            SlidePlace::Instead(_) => self.deck.pres.section_of(at - 1),
            _ => self.deck.pres.section_for_insert(at),
        };
        let mut ops: Vec<SlideOp> = pages
            .map(|p| SlideOp::SetPages(Box::new(p)))
            .into_iter()
            .collect();
        for (n, (id, slide)) in slides.into_iter().enumerate() {
            ops.push(SlideOp::InsertSlide {
                index: at + n,
                section,
                id,
                slide: Box::new(slide),
            });
        }
        if let SlidePlace::Instead(id) = place {
            ops.push(SlideOp::DeleteSlide { id });
        }
        self.end_merge();
        self.edit(label, None, ops, move |_, _| View {
            slide: Some(last),
            ..View::default()
        })
    }
}
