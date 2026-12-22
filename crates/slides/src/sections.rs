//! The editor's commands for sections: named runs of slides.

use ed_model::slide_ops::SlideOp;
use ed_model::slides::{SlideError, SlideId};
use ed_text::Shaper;

use crate::editor::{SlideEditor, View};

impl<S: Shaper> SlideEditor<S> {
    /// The section of the shown slide.
    pub fn section(&self) -> Option<usize> {
        self.presentation().section_of(self.current())
    }

    /// Starts a section with the shown slide. Whether it could: a section
    /// may start there already.
    pub fn add_section(&mut self, name: &str) -> Result<bool, SlideError> {
        match self.presentation().add_section(self.current(), name) {
            Some(op) => self.edit_sections("Add section", vec![op]).map(|_| true),
            None => Ok(false),
        }
    }

    pub fn rename_section(&mut self, section: usize, name: &str) -> Result<(), SlideError> {
        let op = self.presentation().rename_section(section, name);
        self.edit_sections("Rename section", op.into_iter().collect())
    }

    /// Takes a section away and keeps its slides.
    pub fn remove_section(&mut self, section: usize) -> Result<(), SlideError> {
        let op = self.presentation().remove_section(section);
        self.edit_sections("Remove section", op.into_iter().collect())
    }

    pub fn remove_all_sections(&mut self) -> Result<(), SlideError> {
        if self.presentation().sections().is_empty() {
            return Ok(());
        }
        let op = SlideOp::SetSections(Vec::new());
        self.edit_sections("Remove all sections", vec![op])
    }

    /// Takes a section away with its slides.
    pub fn delete_section(&mut self, section: usize) -> Result<(), SlideError> {
        let ops = self.presentation().delete_section(section);
        self.edit_sections("Delete section", ops.unwrap_or_default())
    }

    /// Moves a section with its slides to the place of the one at `to`.
    pub fn move_section(&mut self, section: usize, to: usize) -> Result<(), SlideError> {
        let ops = self.presentation().move_section(section, to);
        self.edit_sections("Move section", ops.unwrap_or_default())
    }

    /// Moves the shown slide to `index`, at the start or the end of `section`
    /// when it is between two.
    pub fn move_slide_into(
        &mut self,
        index: usize,
        section: Option<usize>,
    ) -> Result<(), SlideError> {
        let Some(id) = self.current_slide() else {
            return Ok(());
        };
        let section = section.filter(|_| self.section().is_some());
        if index >= self.slide_count() || (index, section) == (self.current(), self.section()) {
            return Ok(());
        }
        let Some(section) = section else {
            return self.move_slide(index);
        };
        let op = SlideOp::MoveSlide {
            id,
            index,
            section: Some(section),
        };
        self.edit("Move slide", None, vec![op], |_, v| v.clone())
    }

    fn edit_sections(&mut self, label: &str, ops: Vec<SlideOp>) -> Result<(), SlideError> {
        let index = self.current();
        self.end_merge();
        self.edit(label, None, ops, move |pres, v| {
            let there = |id: &SlideId| pres.slide(*id).is_some();
            let ids = pres.slide_ids();
            let near = ids.get(index.min(ids.len().saturating_sub(1))).copied();
            View {
                slide: v.slide.filter(there).or(near),
                ..v.clone()
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use ed_text::FakeShaper;

    use crate::SlideEditor;

    fn editor() -> SlideEditor<FakeShaper> {
        let bytes = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../pptx/tests/data/powerpoint.pptx"
        ))
        .unwrap();
        let mut pres = ed_pptx::open(&bytes).unwrap().0;
        pres.set_sections(Vec::new());
        SlideEditor::new(FakeShaper, pres)
    }

    fn lens(e: &SlideEditor<FakeShaper>) -> Vec<(String, usize)> {
        let all = e.presentation().sections().into_iter();
        all.map(|(s, r)| (s.name.clone(), r.len())).collect()
    }

    #[test]
    fn sections_follow_the_shown_slide_and_undo_in_one_step() {
        let mut e = editor();
        e.go_to(2);
        assert!(e.add_section("Two").unwrap());
        assert!(!e.add_section("again").unwrap());
        assert_eq!(lens(&e), [("Default Section".into(), 2), ("Two".into(), 2)]);
        assert_eq!(e.section(), Some(1));
        let shown = e.current_slide();
        e.move_section(1, 0).unwrap();
        assert_eq!((e.current(), e.current_slide()), (0, shown));
        e.undo();
        assert_eq!((e.current(), e.current_slide()), (2, shown));
        e.delete_section(1).unwrap();
        assert_eq!((e.slide_count(), e.current()), (2, 1));
        e.undo();
        assert_eq!((e.slide_count(), e.current()), (4, 2));
        e.remove_all_sections().unwrap();
        assert_eq!(lens(&e), []);
        // Every slide deleted leaves nothing shown, and undo brings all back.
        e.add_section("x").unwrap();
        e.delete_section(1).unwrap();
        e.delete_section(0).unwrap();
        assert_eq!((e.slide_count(), e.current_slide()), (0, None));
        e.undo();
        assert_eq!(e.slide_count(), 2);
    }

    #[test]
    fn a_slide_between_two_sections_is_in_the_one_it_was_put_in() {
        let mut e = editor();
        e.go_to(2);
        e.add_section("Two").unwrap();
        // The third slide to the end of the first section: it stays in its
        // place among the slides.
        e.move_slide_into(2, Some(0)).unwrap();
        assert_eq!((e.current(), e.section()), (2, Some(0)));
        assert_eq!(lens(&e)[0].1, 3);
        e.move_slide_into(2, Some(1)).unwrap();
        assert_eq!((e.current(), e.section()), (2, Some(1)));
        e.move_slide_into(0, Some(0)).unwrap();
        assert_eq!((e.current(), lens(&e)[0].1), (0, 3));
    }

    #[test]
    fn a_layout_for_several_slides_is_one_step() {
        let mut e = editor();
        let ids = e.presentation().slide_ids().to_vec();
        let layouts = e.layouts();
        let two = layouts.iter().find(|l| l.1 == "Two Content").unwrap().0;
        let before = e.presentation().clone();
        e.set_layout(&ids, two).unwrap();
        assert_eq!(e.layout(), Some(two));
        let p = e.presentation();
        assert!(ids.iter().all(|id| p.slide(*id).unwrap().layout == two));
        e.undo();
        assert_eq!(*e.presentation(), before);
        e.reset_slides(&ids).unwrap();
        e.undo();
        assert_eq!(*e.presentation(), before);
    }
}
