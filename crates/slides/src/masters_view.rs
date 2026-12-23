//! The Slide Master view: an editor of its own shows the masters and layouts
//! as slides, and every change made there goes at once into the
//! presentation, whose editor waits behind it and keeps the undo steps.

use ed_model::slide_ops::{LayoutPage, MasterPage, MasterPages, SlideOp};
use ed_model::slides::{
    AutoShape, Background, Geometry, Layout, LayoutId, Master, MasterId, Placeholder,
    PlaceholderKind, Presentation, Shape, ShapeId, ShapeKind, SlideError, SlideId, TextBody,
    Transform,
};
use ed_render::Rect;
use ed_text::Shaper;

use crate::editor::{SlideEditor, View};
use crate::text::EMU_PER_PX;

/// Changes that go on with the one before join its undo step, as they did in
/// the editor shown.
const MERGE: u64 = 0x6d61_7374_6572;

pub struct MasterView<S: Shaper> {
    /// The editor of the presentation itself.
    pub real: SlideEditor<S>,
    /// The undo steps and changes of the shown editor that are in the
    /// presentation.
    steps: usize,
    changes: u64,
}

/// What the ribbon shows of the page that is open.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PageState {
    pub master: bool,
    /// Masters often have none.
    pub name: String,
    /// How many slides have this layout; for a master, any of its layouts.
    pub used: usize,
    pub title: bool,
    pub footers: bool,
    /// The master's own pictures and shapes are hidden here.
    pub hidden_shapes: bool,
}

fn is_title(s: &Shape) -> bool {
    let kind = s.placeholder.as_ref().map(|p| p.kind.master_kind());
    kind == Some(PlaceholderKind::Title)
}

fn is_footer(s: &Shape) -> bool {
    s.placeholder.as_ref().is_some_and(|p| p.kind.is_footer())
}

/// The master's placeholder as a layout has it: it takes its place and look
/// from there.
fn from_master(pres: &mut Presentation, s: &Shape) -> Shape {
    let text = s.text().map(|t| TextBody {
        paragraphs: t.paragraphs.clone(),
        ..TextBody::default()
    });
    let kind = ShapeKind::Auto(AutoShape {
        geometry: Geometry::Rect,
        text,
        text_box: false,
        connector: false,
    });
    let mut out = Shape::new(pres.new_shape_id(), &s.name, kind);
    out.placeholder = s.placeholder.clone();
    out
}

fn copies(pres: &mut Presentation, m: &Master, which: fn(&Shape) -> bool) -> Vec<Shape> {
    let mut all: Vec<Shape> = m
        .shapes
        .iter()
        .filter(|s| which(s))
        .map(|s| from_master(pres, s))
        .collect();
    // Numbers as PowerPoint gives them; the title has none.
    for (s, index) in all.iter_mut().filter(|s| is_footer(s)).zip(10..) {
        if let Some(p) = &mut s.placeholder {
            p.index = index;
        }
    }
    all
}

impl<S: Shaper> MasterView<S> {
    /// Opens the view in `editor`, at the layout of the slide it shows. The
    /// new shaper is for the pages.
    pub fn open(editor: &mut SlideEditor<S>, shaper: S) -> MasterView<S> {
        let pres = editor.presentation();
        let layout = editor.layout();
        let mut pages = SlideEditor::new(shaper, pres.master_deck());
        let deck = pages.presentation();
        let at = layout.and_then(|l| deck.slide_index(SlideId(l.0)));
        pages.go_to(at.unwrap_or(0));
        let real = std::mem::replace(editor, pages);
        MasterView {
            real,
            steps: editor.history.steps(),
            changes: editor.changes(),
        }
    }

    /// Ends the view: `editor` is that of the presentation again.
    pub fn close(mut self, editor: &mut SlideEditor<S>) {
        self.sync(editor);
        self.real.end_merge();
        *editor = self.real;
    }

    /// Takes what changed in the shown editor over into the presentation.
    pub fn sync(&mut self, shown: &mut SlideEditor<S>) {
        if shown.changes() == self.changes {
            return;
        }
        let steps = shown.history.steps();
        for (key, m) in &shown.deck.pres.media {
            if !self.real.deck.pres.media.contains_key(key) {
                self.real.deck.pres.media.insert(key.clone(), m.clone());
            }
        }
        let op = self.real.deck.pres.take_master_deck(&shown.deck.pres);
        if let Some(op) = op {
            if steps != self.steps {
                self.real.end_merge();
            }
            let label = shown.history.undo_label().unwrap_or("Slide Master");
            let r = self
                .real
                .edit(label, Some(MERGE), vec![op], |_, v| v.clone());
            if let Err(e) = r {
                eprintln!("slide master edit failed: {e}");
            }
        }
        self.steps = steps;
        self.show(shown, None);
    }

    /// Shows the pages as the presentation has them by now.
    fn show(&mut self, shown: &mut SlideEditor<S>, page: Option<SlideId>) {
        let deck = self.real.deck.pres.master_deck();
        if let Some(i) = page.and_then(|p| deck.slide_index(p)) {
            shown.set_pages(deck);
            shown.go_to(i);
        } else {
            shown.set_pages(deck);
        }
        self.changes = shown.changes();
    }

    /// Undoes the last change of the presentation and shows the page it was
    /// on.
    pub fn undo(&mut self, shown: &mut SlideEditor<S>) -> bool {
        self.sync(shown);
        let done = self.real.undo();
        self.after_history(shown, done)
    }

    pub fn redo(&mut self, shown: &mut SlideEditor<S>) -> bool {
        self.sync(shown);
        let done = self.real.redo();
        self.after_history(shown, done)
    }

    fn after_history(&mut self, shown: &mut SlideEditor<S>, done: bool) -> bool {
        if done {
            let deck = self.real.deck.pres.master_deck();
            let old = &shown.deck.pres;
            // The name of a layout and what it hides are not on its page.
            let changed = |id: &SlideId| {
                let l = LayoutId(id.0);
                old.slide(*id) != deck.slide(*id) || old.layouts.get(&l) != deck.layouts.get(&l)
            };
            // The style of a master's text is not on its page.
            let restyled = |id: &SlideId| {
                let m = MasterId(id.0);
                old.masters.get(&m) != deck.masters.get(&m)
            };
            let here = shown.current_slide().filter(changed);
            let page = here
                .or_else(|| deck.slide_ids().iter().copied().find(changed))
                .or_else(|| deck.slide_ids().iter().copied().find(restyled));
            shown.end_merge();
            self.show(shown, page);
        }
        done
    }

    fn page(&self, shown: &SlideEditor<S>) -> Option<MasterPage> {
        self.real.deck.pres.master_page(shown.current_slide()?)
    }

    /// The master the page shown is or belongs to.
    fn master(&self, shown: &SlideEditor<S>) -> Option<(MasterId, Master)> {
        let pres = &self.real.deck.pres;
        let id = match self.page(shown)? {
            MasterPage::Master(m) => m,
            MasterPage::Layout(l) => pres.layouts.get(&l)?.master,
        };
        Some((id, pres.masters.get(&id)?.clone()))
    }

    fn layout(&self, shown: &SlideEditor<S>) -> Option<(LayoutId, LayoutPage)> {
        let Some(MasterPage::Layout(id)) = self.page(shown) else {
            return None;
        };
        let pres = &self.real.deck.pres;
        let page = LayoutPage {
            layout: pres.layouts.get(&id)?.clone(),
            background: pres.layout_backgrounds.get(&id).cloned(),
        };
        Some((id, page))
    }

    pub fn state(&self, shown: &SlideEditor<S>) -> PageState {
        let pres = &self.real.deck.pres;
        let slides = pres.slide_ids().iter().filter_map(|id| pres.slide(*id));
        if let Some((id, page)) = self.layout(shown) {
            let l = page.layout;
            return PageState {
                master: false,
                used: slides.filter(|s| s.layout == id).count(),
                title: l.shapes.iter().any(is_title),
                footers: l.shapes.iter().any(is_footer),
                hidden_shapes: !l.show_master_shapes,
                name: l.name,
            };
        }
        let Some((_, m)) = self.master(shown) else {
            return PageState::default();
        };
        PageState {
            master: true,
            used: slides.filter(|s| m.layouts.contains(&s.layout)).count(),
            title: m.shapes.iter().any(is_title),
            footers: m.shapes.iter().any(is_footer),
            hidden_shapes: false,
            name: m.name,
        }
    }

    /// "Two Content layout, used by 3 slides".
    pub fn status(&self, shown: &SlideEditor<S>) -> String {
        let s = self.state(shown);
        let what = if s.master { "Slide Master" } else { "layout" };
        let used = match s.used {
            0 => "used by no slide".to_string(),
            1 => "used by 1 slide".to_string(),
            n => format!("used by {n} slides"),
        };
        // "Custom Layout" says it already.
        if !s.master && s.name.to_lowercase().ends_with(what) {
            return format!("{}, {used}", s.name);
        }
        format!("{} {what}, {used}", s.name)
            .trim_start()
            .to_string()
    }

    fn change(
        &mut self,
        shown: &mut SlideEditor<S>,
        label: &str,
        to: MasterPages,
        page: Option<SlideId>,
    ) -> Result<(), SlideError> {
        self.real.end_merge();
        let op = SlideOp::SetPages(Box::new(to));
        self.real.edit(label, None, vec![op], |_, v| v.clone())?;
        self.real.end_merge();
        shown.end_merge();
        self.show(shown, page);
        Ok(())
    }

    /// Adds a layout with a title and footers after the page shown.
    pub fn insert_layout(&mut self, shown: &mut SlideEditor<S>) -> Result<(), SlideError> {
        self.sync(shown);
        let Some((id, mut m)) = self.master(shown) else {
            return Ok(());
        };
        let at = match self.page(shown) {
            Some(MasterPage::Layout(l)) => m.layouts.iter().position(|x| *x == l),
            _ => None,
        };
        let pres = &mut self.real.deck.pres;
        let mut shapes = copies(pres, &m, is_title);
        shapes.extend(copies(pres, &m, is_footer));
        let name = pres.free_layout_name(&m, "Custom Layout");
        let new = LayoutId(pres.new_slide_id().0);
        let layout = Layout {
            name,
            kind: None,
            master: id,
            background: Background::Inherit,
            shapes,
            show_master_shapes: true,
            color_map: None,
            source: None,
        };
        m.layouts.insert(at.map_or(0, |i| i + 1), new);
        let page = LayoutPage {
            layout,
            background: None,
        };
        let to = MasterPages {
            masters: vec![(id, m)],
            layouts: vec![(new, Some(page))],
            ..MasterPages::default()
        };
        self.change(shown, "Insert layout", to, Some(SlideId(new.0)))
    }

    /// Whether the page shown can go: a layout that no slide has.
    pub fn can_delete(&self, shown: &SlideEditor<S>) -> bool {
        let page = self.page(shown);
        matches!(page, Some(MasterPage::Layout(l)) if !self.real.deck.pres.layout_used(l))
    }

    pub fn delete(&mut self, shown: &mut SlideEditor<S>) -> Result<(), SlideError> {
        self.sync(shown);
        if !self.can_delete(shown) {
            return Ok(());
        }
        let Some(((id, mut m), (l, _))) = self.master(shown).zip(self.layout(shown)) else {
            return Ok(());
        };
        let at = m.layouts.iter().position(|x| *x == l).unwrap_or(0);
        m.layouts.retain(|x| *x != l);
        let next = m.layouts.get(at).or(m.layouts.last());
        let page = next.map_or(SlideId(id.0), |l| SlideId(l.0));
        let to = MasterPages {
            masters: vec![(id, m)],
            layouts: vec![(l, None)],
            ..MasterPages::default()
        };
        self.change(shown, "Delete layout", to, Some(page))
    }

    /// Changes something of the layout shown that is not on the page itself.
    fn change_layout(
        &mut self,
        shown: &mut SlideEditor<S>,
        label: &str,
        change: impl FnOnce(&mut Layout),
    ) -> Result<(), SlideError> {
        self.sync(shown);
        let Some((id, mut page)) = self.layout(shown) else {
            return Ok(());
        };
        change(&mut page.layout);
        let to = MasterPages {
            layouts: vec![(id, Some(page))],
            ..MasterPages::default()
        };
        self.change(shown, label, to, None)
    }

    pub fn rename(&mut self, shown: &mut SlideEditor<S>, name: &str) -> Result<(), SlideError> {
        let name = name.trim();
        if name.is_empty() {
            return Ok(());
        }
        if let Some(MasterPage::Master(_)) = self.page(shown) {
            self.sync(shown);
            let Some((id, mut m)) = self.master(shown) else {
                return Ok(());
            };
            m.name = name.to_string();
            let to = MasterPages {
                masters: vec![(id, m)],
                ..MasterPages::default()
            };
            return self.change(shown, "Rename master", to, None);
        }
        self.change_layout(shown, "Rename layout", |l| l.name = name.to_string())
    }

    /// Whether the pictures and shapes of the master show on this layout.
    pub fn hide_shapes(&mut self, shown: &mut SlideEditor<S>) -> Result<(), SlideError> {
        self.change_layout(shown, "Hide background graphics", |l| {
            l.show_master_shapes = !l.show_master_shapes;
        })
    }

    pub fn toggle_title(&mut self, shown: &mut SlideEditor<S>) -> Result<(), SlideError> {
        self.toggle(shown, "Title", is_title)
    }

    pub fn toggle_footers(&mut self, shown: &mut SlideEditor<S>) -> Result<(), SlideError> {
        self.toggle(shown, "Footers", is_footer)
    }

    /// Takes these placeholders off the layout, or brings those of the
    /// master there.
    fn toggle(
        &mut self,
        shown: &mut SlideEditor<S>,
        label: &str,
        which: fn(&Shape) -> bool,
    ) -> Result<(), SlideError> {
        let Some((_, m)) = self.master(shown) else {
            return Ok(());
        };
        let new = copies(&mut self.real.deck.pres, &m, which);
        self.change_layout(shown, label, |l| {
            let before = l.shapes.len();
            l.shapes.retain(|s| !which(s));
            if l.shapes.len() == before {
                l.shapes.extend(new);
            }
        })
    }

    /// Adds a place for content to the layout shown, where `area` is or
    /// begins.
    pub fn insert_placeholder(
        &mut self,
        shown: &mut SlideEditor<S>,
        kind: PlaceholderKind,
        area: Rect,
    ) -> Result<(), SlideError> {
        let Some((_, m)) = self.master(shown) else {
            return Ok(());
        };
        let pres = &mut self.real.deck.pres;
        let size = pres.size;
        let id: ShapeId = pres.new_shape_id();
        let of_body = |s: &&Shape| {
            let kind = s.placeholder.as_ref().map(|p| p.kind.master_kind());
            kind == Some(PlaceholderKind::Body)
        };
        let prompt = m.shapes.iter().find(of_body).and_then(|s| s.text());
        let takes_text = matches!(kind, PlaceholderKind::Object | PlaceholderKind::Body);
        let paragraphs = prompt.filter(|_| takes_text).map(|t| t.paragraphs.clone());
        let text = TextBody {
            paragraphs: paragraphs.unwrap_or_else(|| TextBody::default().paragraphs),
            ..TextBody::default()
        };
        let name = match kind {
            PlaceholderKind::Object => "Content",
            PlaceholderKind::Body => "Text",
            PlaceholderKind::Picture => "Picture",
            PlaceholderKind::Chart => "Chart",
            PlaceholderKind::Table => "Table",
            PlaceholderKind::Media => "Media",
            _ => "Other",
        };
        self.change_layout(shown, "Insert placeholder", |l| {
            let used = |s: &Shape| s.placeholder.as_ref().map(|p| p.index);
            let last = l.shapes.iter().filter_map(used).max().unwrap_or(0);
            // Ten to twelve are the date, the footer and the number.
            let index = last.max(12).saturating_add(1);
            let auto = AutoShape {
                geometry: Geometry::Rect,
                text: Some(text),
                text_box: false,
                connector: false,
            };
            let name = format!("{name} Placeholder {index}");
            let mut s = Shape::new(id, &name, ShapeKind::Auto(auto));
            s.placeholder = Some(Placeholder { kind, index });
            let emu = |v: f32| (v * EMU_PER_PX).round() as i64;
            // A click without drawing.
            let small = area.w < 4.0 && area.h < 4.0;
            let (width, height) = match small {
                true => (size.width / 3, size.height / 3),
                false => (emu(area.w), emu(area.h)),
            };
            s.transform = Some(Transform::new(emu(area.x), emu(area.y), width, height));
            l.shapes.push(s);
        })?;
        shown.select_shapes(vec![id]);
        self.changes = shown.changes();
        Ok(())
    }
}

impl<S: Shaper> SlideEditor<S> {
    /// Shows other content of the same slides, with what is selected as it
    /// is.
    fn set_pages(&mut self, pres: Presentation) {
        let mut view: View = self.view().clone();
        let there = |id| pres.slide(id).is_some();
        if view.slide.is_some_and(|s| !there(s)) {
            view = View::default();
        }
        self.deck.pres = pres;
        self.deck.view = view;
        self.touched();
    }
}

#[cfg(test)]
#[path = "masters_view_tests.rs"]
mod tests;
