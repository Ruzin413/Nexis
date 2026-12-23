//! The spelling of what is written in the shapes and text boxes of a sheet.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

use ed_model::doc::Theme;
use ed_model::sheet::{DrawingKind, SheetDrawing};
use ed_slides::Found;

use crate::objects::{Lend, MediaMap, Stage, kind_of, shape_of, stage, staged};
use crate::objects_edit::corner_of;
use crate::objects_view::same;
use crate::proof::TextPlace;
use crate::view::SheetView;

/// The paragraphs of the objects that were read, by sheet and place in it.
pub(crate) type ReadObjects = std::collections::HashMap<(usize, usize), (DrawingKind, Paragraphs)>;
type Paragraphs = Arc<[Arc<str>]>;

fn on_stage<L: Lend>(d: &SheetDrawing, theme: &Theme, fonts: L) -> Stage<L> {
    let mut media = MediaMap::new();
    let shape = shape_of(d, theme, &mut media);
    stage(fonts, theme, vec![shape], media).0
}

/// The paragraphs with text, also those of shapes in a group.
fn paragraphs<L: Lend>(d: &SheetDrawing, theme: &Theme, fonts: L) -> Paragraphs {
    let has_text = matches!(&d.kind, DrawingKind::Shape(part) if part.xml.contains("<a:t>"));
    if !has_text || d.hidden {
        return Arc::new([]);
    }
    let stage = on_stage(d, theme, fonts);
    let all = stage.proof_order().into_iter();
    all.map(|(loc, para)| {
        let text = stage.proof_text(loc, para);
        text.unwrap_or_default().text.into()
    })
    .collect()
}

/// The object with another word in these places of its paragraphs.
fn corrected<L: Lend>(
    d: &SheetDrawing,
    theme: &Theme,
    fonts: L,
    words: &[(usize, Range<usize>)],
    with: &str,
) -> Result<DrawingKind, String> {
    let mut stage = on_stage(d, theme, fonts);
    let order = stage.proof_order();
    let found = words.iter().filter_map(|(k, range)| {
        let (loc, para) = *order.get(*k)?;
        let range = stage.proof_text(loc, para)?.range(range.clone());
        Some(Found { loc, para, range })
    });
    let found: Vec<Found> = found.collect();
    stage.correct_all(&found, with).map_err(|e| e.to_string())?;
    let shape = staged(&stage).first().ok_or("The object is gone.")?;
    kind_of(shape, Some(&d.kind), theme, &stage.presentation().media)
}

impl SheetView {
    /// The texts in the shapes of a sheet, paragraph by paragraph.
    pub fn object_texts(&self, sheet: usize) -> Vec<(TextPlace, Arc<str>)> {
        let Some(painter) = &self.drawings.painter else {
            return Vec::new();
        };
        let all = self.book.drawings(sheet);
        if all.is_empty() {
            return Vec::new();
        }
        let theme = self.book.object_theme();
        let mut read = self.drawings.objects.read.borrow_mut();
        let mut out = Vec::new();
        for (i, d) in all.iter().enumerate() {
            if !matches!(d.kind, DrawingKind::Shape(_)) {
                continue;
            }
            let known = read.get(&(sheet, i)).filter(|k| same(&k.0, &d.kind));
            let texts = match known {
                Some(k) => k.1.clone(),
                None => {
                    let texts = paragraphs(d, &theme, painter.clone());
                    read.insert((sheet, i), (d.kind.clone(), texts.clone()));
                    texts
                }
            };
            let at = corner_of(&d.anchor).cell;
            out.extend(texts.iter().enumerate().map(|(para, text)| {
                let place = TextPlace {
                    sheet,
                    object: Some((i, para)),
                    note: false,
                    at,
                };
                (place, text.clone())
            }));
        }
        out
    }

    /// The drawings of each sheet with the words in them corrected.
    pub(crate) fn objects_corrected(
        &self,
        words: &[(TextPlace, Range<usize>)],
        with: &str,
    ) -> Result<Vec<(usize, Vec<SheetDrawing>)>, String> {
        let mut of: BTreeMap<(usize, usize), Vec<(usize, Range<usize>)>> = BTreeMap::new();
        for (place, range) in words {
            if let Some((i, para)) = place.object {
                let here = of.entry((place.sheet, i)).or_default();
                here.push((para, range.clone()));
            }
        }
        let mut out: Vec<(usize, Vec<SheetDrawing>)> = Vec::new();
        let Some(painter) = self.drawings.painter.as_ref().filter(|_| !of.is_empty()) else {
            return Ok(out);
        };
        let theme = self.book.object_theme();
        for ((sheet, i), words) in of {
            if out.last().is_none_or(|l| l.0 != sheet) {
                out.push((sheet, self.book.drawings(sheet).to_vec()));
            }
            let list = out.last_mut().map(|l| &mut l.1);
            if let Some(d) = list.and_then(|l| l.get_mut(i)) {
                d.kind = corrected(d, &theme, painter.clone(), &words, with)?;
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use ed_model::sheet::{Anchor, CellRef, Corner};
    use ed_slides::NewShape;
    use ed_text::{FakeShaper, Shaper};

    use super::*;
    use crate::objects::new_shape;

    #[test]
    fn a_word_in_a_text_box_is_corrected() {
        let (theme, shaper) = (Theme::default(), FakeShaper);
        let fonts: &dyn Shaper = &shaper;
        let (shape, name) = new_shape(NewShape::TextBox, &theme, fonts).unwrap();
        let (mut s, ids) = stage(fonts, &theme, vec![shape], MediaMap::new());
        let loc = ed_model::slides::TextLoc::shape(s.current_slide().unwrap(), ids[0]);
        s.edit_text_at(loc.at(0, 0));
        s.type_text("teh चिया, teh end").unwrap();
        let kind = kind_of(&staged(&s)[0], None, &theme, &MediaMap::new()).unwrap();
        let zero = Corner {
            cell: CellRef::default(),
            dx: 0,
            dy: 0,
        };
        let anchor = Anchor::Cells {
            from: zero,
            to: zero,
            sized: true,
        };
        let mut d = SheetDrawing::new(name, anchor, kind);
        let texts = paragraphs(&d, &theme, fonts);
        assert_eq!(texts.len(), 1);
        let text = texts[0].clone();
        assert_eq!(&*text, "teh चिया, teh end");
        let words = text.match_indices("teh").map(|(i, _)| (0, i..i + 3));
        let words: Vec<_> = words.collect();
        d.kind = corrected(&d, &theme, fonts, &words, "the").unwrap();
        assert_eq!(&*paragraphs(&d, &theme, fonts)[0], "the चिया, the end");
        d.hidden = true;
        assert!(paragraphs(&d, &theme, fonts).is_empty());
    }
}
