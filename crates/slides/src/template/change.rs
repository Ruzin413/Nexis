//! Another design for a presentation that is there. Its words, pictures,
//! tables and charts stay.

use std::collections::BTreeMap;

use ed_model::doc::Media;
use ed_model::history::Document;
use ed_model::slide_ops::{MasterPages, SlideOp};
use ed_model::slides::{Presentation, SlideError};
use ed_pptx::PptxFile;
use ed_text::Shaper;

use super::{Recipe, TemplateError, make_with};
use crate::SlideEditor;
use crate::design::Colors;
use crate::editor::View;

fn failed(e: impl std::fmt::Display) -> TemplateError {
    TemplateError::Failed(e.to_string())
}

/// The operations that give all slides the layouts of the master in `new`
/// and take the masters away that were there.
fn ops(pres: &mut Presentation, new: MasterPages) -> Result<Vec<SlideOp>, SlideError> {
    let Some(master) = new.added.first().map(|m| m.0) else {
        return Ok(Vec::new());
    };
    let gone = MasterPages {
        layouts: pres.layouts.keys().map(|id| (*id, None)).collect(),
        removed: pres.masters.keys().copied().collect(),
        ..MasterPages::default()
    };
    // Done here for a moment: each step is made for what those before leave.
    let mut back = Vec::new();
    let mut all = Vec::new();
    let done = steps(pres, new, gone, master, &mut |pres, op| {
        back.push(pres.apply(&op)?);
        all.push(op);
        Ok(())
    });
    for op in back.iter().rev() {
        pres.apply(op)?;
    }
    done.map(|()| all)
}

fn steps(
    pres: &mut Presentation,
    new: MasterPages,
    gone: MasterPages,
    master: ed_model::slides::MasterId,
    step: &mut impl FnMut(&mut Presentation, SlideOp) -> Result<(), SlideError>,
) -> Result<(), SlideError> {
    step(pres, SlideOp::SetPages(Box::new(new)))?;
    for id in pres.slide_ids().to_vec() {
        let own = pres.slide(id).and_then(|s| pres.layouts.get(&s.layout));
        let to = own.and_then(|l| pres.layout_like(l, master));
        let to = to.ok_or(SlideError::NoMaster(master))?;
        for op in pres.moving_ops(id, to)? {
            step(pres, op)?;
        }
    }
    step(pres, SlideOp::SetPages(Box::new(gone)))
}

/// Another design as operations, for a suggestion.
pub struct Redesign {
    pub ops: Vec<SlideOp>,
    /// The presentation is saved from this one from now on, whether the
    /// operations are done or not.
    pub file: PptxFile,
    /// Pictures the design needs, to be there before the operations are done.
    pub media: BTreeMap<String, Media>,
}

/// What gives all slides the design of the presentation in the file `like`.
/// `file` is the package `pres` is saved from. `pres` gets the pictures of
/// the design and stays as it is otherwise.
pub fn design_ops(
    pres: &mut Presentation,
    file: &PptxFile,
    like: &[u8],
) -> Result<Redesign, TemplateError> {
    let taken = file.reuse(pres, like, &[0], true, None).map_err(failed)?;
    let pages = taken
        .pages
        .ok_or_else(|| failed("The design has no layouts."))?;
    // Media is not an edit: what is not used is left out when saving.
    pres.media.extend(taken.media.clone());
    Ok(Redesign {
        ops: ops(pres, pages).map_err(failed)?,
        file: taken.file,
        media: taken.media,
    })
}

impl<S: Shaper> SlideEditor<S> {
    /// Pictures that operations to come need. It is no edit.
    pub fn bring_media(&mut self, media: BTreeMap<String, Media>) {
        self.deck.pres.media.extend(media);
    }

    /// Gives all slides the design of a recipe in one of its sets of colors,
    /// as one step to undo. `file` is the package the presentation is saved
    /// from; it is saved from the one returned from now on, also after an
    /// undo.
    pub fn change_design(
        &mut self,
        file: &PptxFile,
        recipe: &Recipe,
        set: usize,
    ) -> Result<PptxFile, TemplateError> {
        let made = make_with(recipe, set, None)?;
        let bytes = made.file.save(&made.pres).map_err(failed)?;
        let Redesign { ops, file, .. } = design_ops(&mut self.deck.pres, file, &bytes)?;
        self.end_merge();
        self.edit("Design", None, ops, |_, v| View {
            slide: v.slide,
            ..View::default()
        })
        .map_err(failed)?;
        Ok(file)
    }

    /// Gives all slides these colors: dark 1, light 1, dark 2, light 2,
    /// accents 1 to 6, link, followed link.
    pub fn change_colors(&mut self, name: &str, colors: &Colors) -> Result<(), SlideError> {
        self.end_merge();
        self.change_theme("Theme Colors", |t| {
            (t.colors, t.color_name) = (*colors, name.to_string());
        })
    }
}

#[cfg(test)]
mod tests {
    use ed_model::slides::SlideId;
    use ed_text::FakeShaper;

    use super::super::{make, ours};
    use super::*;

    fn words(pres: &Presentation, id: SlideId) -> Vec<String> {
        let shapes = &pres.slide(id).unwrap().shapes;
        let mut all: Vec<String> = shapes
            .iter()
            .filter_map(|s| Some(s.text()?.to_plain()))
            // A page without a place for the slide's number has none.
            .filter(|t| !t.trim_matches(['\u{fffc}', ' ']).is_empty())
            .collect();
        all.sort();
        all
    }

    #[test]
    fn every_design_goes_on_the_next_ones_slides() {
        let all = ours::all();
        for (i, from) in all.iter().enumerate() {
            let to = &all[(i + 1) % all.len()].recipe;
            let made = make(&from.recipe).unwrap();
            let before = made.pres.clone();
            let mut e = SlideEditor::new(FakeShaper, made.pres);
            let file = e.change_design(&made.file, to, 1).unwrap();
            let now = e.presentation();
            assert_eq!(now.masters.len(), 1, "{}", from.id);
            let theme = &now.masters.values().next().unwrap().theme;
            assert_eq!(theme.colors, super::super::color_sets(to)[1].1);
            for id in before.slide_ids() {
                assert_eq!(words(&before, *id), words(now, *id), "{}", from.id);
            }
            // Only the new master is in the file.
            let bytes = file.save(now).unwrap();
            let (back, _) = ed_pptx::open(&bytes).unwrap();
            assert_eq!(back.masters.len(), 1, "{}", from.id);
            assert_eq!(back.layouts.len(), now.layouts.len());
            for (a, b) in now.slide_ids().iter().zip(back.slide_ids()) {
                assert_eq!(words(now, *a), words(&back, *b), "{}", from.id);
            }
            // One undo, and the old one is saved again.
            assert!(e.undo());
            assert_eq!(e.presentation().masters, before.masters, "{}", from.id);
            assert_eq!(e.presentation().layouts, before.layouts, "{}", from.id);
            let (back, _) = ed_pptx::open(&file.save(&before).unwrap()).unwrap();
            assert_eq!(back.masters.len(), 1);
            let same = |p: &Presentation| p.masters.values().next().unwrap().theme.clone();
            assert_eq!(same(&back), same(&before), "{}", from.id);
        }
    }

    #[test]
    fn a_design_after_a_design_leaves_nothing_behind() {
        let all = ours::all();
        let made = make(&all[0].recipe).unwrap();
        let mut e = SlideEditor::new(FakeShaper, made.pres);
        let mut file = made.file;
        for o in &all[1..4] {
            file = e.change_design(&file, &o.recipe, 0).unwrap();
        }
        let bytes = file.save(e.presentation()).unwrap();
        let package = ed_opc::Package::open(&bytes).unwrap();
        let names = package.part_names();
        let count = |start: &str| names.iter().filter(|n| n.starts_with(start)).count();
        assert_eq!(count("/ppt/slideMasters/slideMaster"), 1, "{names:?}");
        let layouts = e.presentation().layouts.len();
        assert_eq!(count("/ppt/slideLayouts/slideLayout"), layouts);
    }

    #[test]
    fn colors_alone_change() {
        let recipe = &ours::all()[0].recipe;
        let made = make(recipe).unwrap();
        let mut e = SlideEditor::new(FakeShaper, made.pres);
        let (name, colors) = super::super::color_sets(recipe).swap_remove(2);
        e.change_colors(&name, &colors).unwrap();
        let theme = &e.presentation().masters.values().next().unwrap().theme;
        assert_eq!((theme.colors, &theme.color_name), (colors, &name));
    }
}
