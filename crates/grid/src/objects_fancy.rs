//! Fancy Text and diagrams over the cells. `ed-slides` makes and draws
//! them; here they get a place on the sheet.

use ed_model::doc::Theme;
use ed_model::sheet::{Anchor, CellRef, Corner, SheetDrawing};
use ed_model::slides::{LetterLook, Shape, ShapeId, SlideError, Transform};
use ed_shapes::Diagram;
use ed_slides::diagram::DiagramList;
use ed_slides::fancy::FancyStyle;
use gpui::{Bounds, Context, point, px, size};

use crate::objects::{Lend, MediaMap, Stage, emu, kind_of, stage, staged};
use crate::view::{SheetEvent, SheetView};

/// A new diagram is as large as in Excel, in pixels.
const DIAGRAM: (f32, f32) = (480.0, 288.0);
/// What the name of a diagram starts with. Its kind follows, so nobody
/// gives it a number.
pub(crate) const DIAGRAM_NAME: &str = "Diagram: ";

/// The letters of the selected shape or of the text being written.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LetterState {
    pub look: LetterLook,
    /// The text can be bent, and the form it is bent into.
    pub bends: bool,
    pub form: Option<String>,
}

impl LetterState {
    pub(crate) fn of<L: Lend>(stage: &Stage<L>) -> Self {
        LetterState {
            look: stage.letter_look(),
            bends: stage.can_bend(),
            form: stage.warp().map(str::to_owned),
        }
    }
}

fn new_fancy<L: Lend>(style: &FancyStyle, theme: &Theme, fonts: L) -> Option<Shape> {
    let (mut stage, _) = stage(fonts, theme, Vec::new(), MediaMap::new());
    stage.insert_fancy(style).ok()?;
    staged(&stage).first().cloned()
}

/// The list goes into a box of text, which then becomes the diagram.
fn new_diagram<L: Lend>(kind: Diagram, theme: &Theme, fonts: L) -> Option<Shape> {
    let place = Transform::new(0, 0, emu(DIAGRAM.0), emu(DIAGRAM.1));
    let text = "First point\nSecond point\nThird point";
    let list = Shape::text_box(ShapeId(0), place, text);
    let (mut stage, _) = stage(fonts, theme, vec![list], MediaMap::new());
    stage.text_to_diagram(kind).ok()?;
    staged(&stage).first().cloned()
}

impl SheetView {
    /// Puts a shape in the middle of the cells that are seen, selected, and
    /// says which drawing it is.
    fn put_in_sight(
        &mut self,
        label: &str,
        mut shape: Shape,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        let (_, clip) = self.layout.as_ref()?.split_up().pop()?;
        let zoom = self.zoom();
        let t = shape.transform.unwrap_or_default();
        let side = |v: i64| v as f32 / 9525.0 * zoom;
        let (w, h) = (side(t.width), side(t.height));
        let step = 20.0 * (self.book.drawings(self.sheet).len() % 8) as f32;
        let at = clip.center() + point(px(step - w / 2.0), px(step - h / 2.0));
        // Its corner stays in sight.
        let at = point(at.x.max(clip.left()), at.y.max(clip.top()));
        let area = Bounds::new(at, size(px(w), px(h)));
        let zero = Corner {
            cell: CellRef { row: 0, col: 0 },
            dx: 0,
            dy: 0,
        };
        let like = Anchor::Cells {
            from: zero,
            to: zero,
            sized: true,
        };
        let pane = self.pane_at(at)?;
        let anchor = self.anchor_at(&pane, &like, area)?;
        let (x, y) = self.absolute(&anchor);
        shape.transform = Some(Transform { x, y, ..t });
        let theme = &self.book.object_theme();
        let kind = kind_of(&shape, None, theme, &MediaMap::new()).ok()?;
        let mut new = SheetDrawing::new(shape.name, anchor, kind);
        new.description = shape.description;
        self.add_objects(label, vec![new], cx);
        self.drawings.picked
    }

    /// Whether some of the text of a shape is selected for a change.
    fn has_marked_text(&self) -> bool {
        let typing = self.drawings.objects.typing.as_ref();
        typing
            .and_then(|t| t.stage.text_selection())
            .is_some_and(|(a, h)| a != h)
    }

    /// Puts Fancy Text on the sheet, ready to be typed over, or gives the
    /// marked text of a shape this look.
    pub fn insert_fancy(&mut self, style: &FancyStyle, cx: &mut Context<Self>) {
        if self.has_marked_text() {
            return self.typed(cx, |e| e.set_fancy(style));
        }
        if !self.finish_edit(cx) {
            return;
        }
        let theme = self.book.object_theme();
        let painter = self.drawings.painter.clone();
        let shape = painter.and_then(|p| new_fancy(style, &theme, p));
        let new = shape.and_then(|s| self.put_in_sight("Insert Fancy Text", s, cx));
        if let Some(i) = new
            && self.start_typing(i, None)
            && let Some(t) = &mut self.drawings.objects.typing
        {
            t.stage.select_all_text();
        }
        self.done(cx);
    }

    /// Gives the text of the selected shapes, or the marked text, this look.
    pub fn restyle_letters(&mut self, style: &FancyStyle, cx: &mut Context<Self>) {
        self.edit_objects("Fancy Text", cx, |e| e.set_fancy(style));
    }

    pub fn change_letters(&mut self, f: impl FnOnce(&mut LetterLook), cx: &mut Context<Self>) {
        self.edit_objects("Text effects", cx, |e| e.change_look(f));
    }

    /// Bends the text of the selected shape, or lets it be straight again.
    pub fn bend_text(&mut self, form: Option<&str>, cx: &mut Context<Self>) {
        self.change_objects("Bend text", cx, |e| e.set_warp(form));
    }

    /// `None` when nothing with text is selected.
    pub fn letter_state(&self) -> Option<LetterState> {
        if let Some(t) = &self.drawings.objects.typing {
            return Some(LetterState::of(&t.stage));
        }
        let known = self.known_now(*self.chosen().first()?)?;
        let letters = known.letters.get().filter(|_| known.takes_text());
        letters.cloned()
    }

    // ---- Diagrams ----

    /// A new diagram, and its list to type in.
    pub fn insert_diagram(&mut self, kind: Diagram, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let theme = self.book.object_theme();
        let painter = self.drawings.painter.clone();
        let shape = painter.and_then(|p| new_diagram(kind, &theme, p));
        let new = shape.and_then(|s| self.put_in_sight("Insert diagram", s, cx));
        if let Some(i) = new {
            self.known(i);
            cx.emit(SheetEvent::Diagram { fresh: true });
        }
        self.done(cx);
    }

    /// The list of the selected diagram.
    pub fn diagram(&self) -> Option<DiagramList> {
        let [one] = self.chosen()[..] else {
            return None;
        };
        DiagramList::of(&self.known_now(one)?.shape)
    }

    /// Draws the selected diagram anew for this list. What was typed in one
    /// go is one step to undo.
    pub fn set_diagram(&mut self, list: &DiagramList, typing: bool, cx: &mut Context<Self>) {
        let before = self.book.steps();
        let joined = self.drawings.objects.listed;
        let joined = joined.filter(|n| typing && n.1 == before);
        self.change_objects("Diagram", cx, |e| -> Result<(), SlideError> {
            match e.diagram() {
                Some((id, _)) => e.set_diagram(id, list, typing),
                None => Ok(()),
            }
        });
        // The pane reads it before the next picture is drawn.
        if let [one] = self.chosen()[..] {
            self.known(one);
        }
        let first = joined.map_or(before, |n| n.0);
        if typing && self.book.steps() > before {
            self.book.join_steps(first, "Diagram");
            self.drawings.objects.listed = Some((first, self.book.steps()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::objects::shape_of;
    use ed_model::sheet::DrawingKind;
    use ed_text::{FakeShaper, Shaper};

    /// Written as in a workbook, and read back.
    fn kept(shape: &Shape, theme: &Theme) -> (String, Shape) {
        let kind = kind_of(shape, None, theme, &MediaMap::new()).unwrap();
        let DrawingKind::Shape(part) = &kind else {
            panic!("not a shape")
        };
        let xml = part.xml.to_string();
        let zero = Corner {
            cell: CellRef { row: 0, col: 0 },
            dx: 0,
            dy: 0,
        };
        let anchor = Anchor::Cells {
            from: zero,
            to: zero,
            sized: true,
        };
        let d = SheetDrawing::new(shape.name.clone(), anchor, kind);
        (xml, shape_of(&d, theme, &mut MediaMap::new()))
    }

    #[test]
    fn a_diagram_keeps_its_list_in_the_file() {
        let (theme, shaper) = (Theme::default(), FakeShaper);
        let fonts: &dyn Shaper = &shaper;
        for kind in Diagram::all() {
            let shape = new_diagram(kind, &theme, fonts).unwrap();
            let t = shape.transform.unwrap();
            // Five by three inches.
            assert_eq!((t.width, t.height), (4_572_000, 2_743_200));
            assert!(shape.name.starts_with(DIAGRAM_NAME));
            let (xml, back) = kept(&shape, &theme);
            assert!(xml.starts_with("<xdr:grpSp"), "{xml}");
            let list = DiagramList::of(&back).unwrap();
            assert_eq!(list.kind, kind);
            assert_eq!(list.to_text(), "First point\nSecond point\nThird point");
        }
    }

    #[test]
    fn a_diagram_takes_another_list() {
        let (theme, shaper) = (Theme::default(), FakeShaper);
        let fonts: &dyn Shaper = &shaper;
        let kind = Diagram::all().next().unwrap();
        let shape = new_diagram(kind, &theme, fonts).unwrap();
        let (mut stage, _) = stage(fonts, &theme, vec![shape], MediaMap::new());
        let (id, mut list) = stage.diagram().unwrap();
        list.entries = DiagramList::entries_of("पहिलो\n\tदोस्रो\nThird");
        stage.set_diagram(id, &list, true).unwrap();
        let (xml, back) = kept(&staged(&stage)[0], &theme);
        assert!(xml.contains("पहिलो"));
        assert_eq!(DiagramList::of(&back).unwrap().entries, list.entries);
    }

    #[test]
    fn fancy_text_keeps_its_look_and_form() {
        let (theme, shaper) = (Theme::default(), FakeShaper);
        let fonts: &dyn Shaper = &shaper;
        for style in ed_slides::fancy::styles() {
            let shape = new_fancy(&style, &theme, fonts).unwrap();
            let (mut stage, _) = stage(fonts, &theme, vec![shape], MediaMap::new());
            assert!(LetterState::of(&stage).bends);
            stage.set_warp(Some("textArchUp")).unwrap();
            let (xml, back) = kept(&staged(&stage)[0], &theme);
            assert!(xml.contains(r#"prst="textArchUp""#), "{xml}");
            assert!(xml.contains(r#"sz="5400""#), "{xml}");
            let (again, _) = super::stage(fonts, &theme, vec![back], MediaMap::new());
            let state = LetterState::of(&again);
            assert_eq!(state.form.as_deref(), Some("textArchUp"));
            assert_eq!(state.look, style.look, "{}", style.name);
        }
    }
}
