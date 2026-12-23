//! What the chat needs of the open presentation's file to give it another
//! design, and what it gives back.

use std::sync::Arc;

use ed_pptx::PptxFile;

use super::Files;
use crate::ai::shelf::Place;

impl Files {
    pub fn template_place(&self) -> Place {
        Place {
            folder: super::own::folder(&self.prefs),
            base: self.deck.base(),
        }
    }

    /// Saves the presentation from `new` from now on, if it still is saved
    /// from `old`.
    pub fn take_design(&mut self, old: &Arc<PptxFile>, new: Arc<PptxFile>) -> bool {
        let same = self.deck.base().is_some_and(|now| Arc::ptr_eq(&now, old));
        if same {
            self.deck.set_base(new);
        }
        same
    }
}
