//! Changing masters and layouts. For that they are shown as slides of a
//! second presentation, the master deck: one slide for each master, then
//! one for each of its layouts. What changes there comes back as one
//! operation.

use super::SlideOp;
use crate::doc::{CharFormat, CharProp};
use crate::slides::*;

/// Layouts and masters as they will be.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct MasterPages {
    pub masters: Vec<(MasterId, Master)>,
    /// `None` takes the layout away.
    pub layouts: Vec<(LayoutId, Option<LayoutPage>)>,
    /// Masters that were not there, with their layouts in `layouts`.
    pub added: Vec<(MasterId, Master)>,
    /// Masters taken away, with their layouts in `layouts`.
    pub removed: Vec<MasterId>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LayoutPage {
    pub layout: Layout,
    /// The gradient or picture of its background.
    pub background: Option<FillDetail>,
}

/// What a slide of the master deck stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MasterPage {
    Master(MasterId),
    Layout(LayoutId),
}

/// The character properties that go from the text of a master to all text
/// made from it; the values do not matter.
const LIFTED: [CharProp; 18] = [
    CharProp::Bold(None),
    CharProp::BoldCs(None),
    CharProp::Italic(None),
    CharProp::ItalicCs(None),
    CharProp::Underline(None),
    CharProp::Strike(None),
    CharProp::DoubleStrike(None),
    CharProp::Font(None),
    CharProp::FontEastAsia(None),
    CharProp::FontCs(None),
    CharProp::Size(None),
    CharProp::SizeCs(None),
    CharProp::Color(None),
    CharProp::Highlight(None),
    CharProp::Vertical(None),
    CharProp::Kern(None),
    CharProp::Ligatures(None),
    CharProp::Spacing(None),
];

fn formats(p: &SlidePara) -> impl Iterator<Item = &CharFormat> {
    p.text
        .spans
        .iter()
        .map(|s| &s.format)
        .chain(std::iter::once(&p.end))
}

/// Takes what is new in the formatting of `now` off its text and puts it in
/// `level`.
fn lift_chars(before: &SlidePara, now: &mut SlidePara, level: &mut LevelStyle) -> bool {
    let nothing = CharFormat::default();
    let mut found = false;
    for prop in &LIFTED {
        let none = prop.of(&nothing);
        let is_new = |v: &CharProp| *v != none && formats(before).all(|f| prop.of(f) != *v);
        let Some(value) = formats(now).map(|f| prop.of(f)).find(is_new) else {
            continue;
        };
        level.chars.apply(&value);
        for s in &mut now.text.spans {
            s.format.apply(&none);
        }
        now.end.apply(&none);
        found = true;
    }
    if found {
        now.text.normalize();
    }
    found
}

fn lift_para(before: &SlideParaFormat, now: &mut SlideParaFormat, level: &mut LevelStyle) -> bool {
    let mut found = false;
    macro_rules! lift {
        ($($field:ident)*) => {$(
            if now.$field.is_some() && now.$field != before.$field {
                level.para.$field = now.$field.take();
                found = true;
            }
        )*};
    }
    lift!(align margin_left indent space_before space_after line_spacing bullet);
    found
}

/// Moves formatting just given to the text of a placeholder into the styles
/// of its levels, which is where slides look for it.
fn lift(before: &Shape, now: &mut Shape, styles: Option<&mut Master>) {
    let class = now.placeholder.as_ref().map(|p| p.kind.text_class());
    let (Some(class), Some(old)) = (class, before.text()) else {
        return;
    };
    let ShapeKind::Auto(a) = &mut now.kind else {
        return;
    };
    let Some(text) = &mut a.text else { return };
    if old.paragraphs.len() != text.paragraphs.len() {
        return;
    }
    let style = match (styles, class) {
        (Some(m), TextClass::Title) => &mut m.title_style,
        (Some(m), TextClass::Body) => &mut m.body_style,
        _ => &mut text.list_style,
    };
    for (before, p) in old.paragraphs.iter().zip(&mut text.paragraphs) {
        if before == p {
            continue;
        }
        let n = p.format.level.unwrap_or(0).min(8);
        let same_level = before.format.level.unwrap_or(0).min(8) == n;
        let mut level = style.level(n).cloned().unwrap_or_default();
        let mut found = lift_chars(before, p, &mut level);
        if same_level {
            found |= lift_para(&before.format, &mut p.format, &mut level);
        }
        if found {
            style.levels[usize::from(n)] = Some(level);
        }
    }
}

fn shape_with(shapes: &[Shape], id: ShapeId) -> Option<&Shape> {
    shapes.iter().find(|s| s.id == id)
}

impl Presentation {
    /// Goes up when a layout or a master changes. Counts only for this copy
    /// of the presentation.
    pub fn pages_revision(&self) -> u64 {
        self.pages_revision
    }

    /// What a slide of [`Presentation::master_deck`] stands for here.
    pub fn master_page(&self, slide: SlideId) -> Option<MasterPage> {
        let (m, l) = (MasterId(slide.0), LayoutId(slide.0));
        if self.masters.contains_key(&m) {
            return Some(MasterPage::Master(m));
        }
        let found = self.layouts.contains_key(&l);
        found.then_some(MasterPage::Layout(l))
    }

    fn slide_of_master(&self, id: MasterId) -> Option<Slide> {
        let m = self.masters.get(&id)?;
        let mut s = Slide::new(LayoutId(id.0));
        s.background = m.background.clone();
        s.background_detail = m.background_detail.clone();
        s.shapes = m.shapes.clone();
        s.source = m.source.clone();
        Some(s)
    }

    fn slide_of_layout(&self, id: LayoutId) -> Option<Slide> {
        let l = self.layouts.get(&id)?;
        let mut s = Slide::new(id);
        s.background = l.background.clone();
        s.background_detail = self.layout_backgrounds.get(&id).cloned();
        s.shapes = l.shapes.clone();
        s.color_map = l.color_map;
        s.source = l.source.clone();
        Some(s)
    }

    /// Masters and layouts as the slides of a presentation. Each slide has
    /// the id its master or layout has here, and a layout of its own that
    /// lets it take after the master.
    pub fn master_deck(&self) -> Presentation {
        let mut deck = Presentation {
            size: self.size,
            masters: self.masters.clone(),
            default_text: self.default_text.clone(),
            media: self.media.clone(),
            next_id: self.next_id,
            pages_revision: self.pages_revision,
            ..Presentation::default()
        };
        let stand_in = |s: &Shape| {
            s.placeholder.as_ref()?;
            Some(Shape {
                transform: None,
                fill: None,
                fill_detail: None,
                outline: None,
                shadow: None,
                origin: None,
                kind: ShapeKind::Auto(AutoShape {
                    geometry: Geometry::Rect,
                    text: None,
                    text_box: false,
                    connector: false,
                }),
                ..s.clone()
            })
        };
        for (id, m) in &self.masters {
            let page = self.slide_of_master(*id).map(|s| (id.0, s));
            let layouts = m.layouts.iter();
            let layouts = layouts.filter_map(|l| Some((l.0, self.slide_of_layout(*l)?)));
            for (n, slide) in page.into_iter().chain(layouts) {
                let own = self.layouts.get(&LayoutId(n));
                deck.layouts.insert(
                    LayoutId(n),
                    Layout {
                        name: own.map_or(&m.name, |l| &l.name).clone(),
                        kind: own.and_then(|l| l.kind.clone()),
                        master: *id,
                        background: Background::Inherit,
                        shapes: own
                            .map(|l| l.shapes.iter().filter_map(stand_in).collect())
                            .unwrap_or_default(),
                        show_master_shapes: own.is_some_and(|l| l.show_master_shapes),
                        color_map: None,
                        source: None,
                    },
                );
                deck.order.push(SlideId(n));
                deck.slides.insert(SlideId(n), slide);
            }
        }
        deck
    }

    /// A name for a layout that no other of these has.
    pub fn free_layout_name(&self, master: &Master, name: &str) -> String {
        let taken = |n: &str| {
            let mut all = master.layouts.iter().filter_map(|l| self.layouts.get(l));
            all.any(|l| l.name == n)
        };
        let numbered = (1..).map(|n| format!("{n}_{name}"));
        std::iter::once(name.to_string())
            .chain(numbered)
            .find(|n| !taken(n))
            .unwrap_or_default()
    }

    /// The operation that brings the changes made in a master deck of this
    /// presentation here. Layouts that slides use, and masters, cannot be
    /// taken away.
    pub fn take_master_deck(&self, deck: &Presentation) -> Option<SlideOp> {
        let mut to = MasterPages::default();
        let mut masters = self.masters.clone();
        let old_order: Vec<(MasterId, Vec<LayoutId>)> = masters
            .iter_mut()
            .map(|(id, m)| (*id, std::mem::take(&mut m.layouts)))
            .collect();
        for (id, m) in &deck.masters {
            if let Some(own) = masters.get_mut(id) {
                own.theme = m.theme.clone();
                own.title_style = m.title_style.clone();
                own.body_style = m.body_style.clone();
                own.other_style = m.other_style.clone();
            }
        }
        for &id in &deck.order {
            let Some(slide) = deck.slides.get(&id) else {
                continue;
            };
            let mut shapes = slide.shapes.clone();
            match self.master_page(id) {
                Some(MasterPage::Master(m)) => {
                    let Some(own) = masters.get_mut(&m) else {
                        continue;
                    };
                    let before = std::mem::take(&mut own.shapes);
                    for s in &mut shapes {
                        if let Some(old) = shape_with(&before, s.id).filter(|o| *o != s) {
                            lift(old, s, Some(own));
                        }
                    }
                    own.shapes = shapes;
                    own.background = slide.background.clone();
                    own.background_detail = slide.background_detail.clone();
                }
                Some(MasterPage::Layout(l)) => {
                    let Some(old) = self.layouts.get(&l) else {
                        continue;
                    };
                    for s in &mut shapes {
                        if let Some(before) = shape_with(&old.shapes, s.id).filter(|o| *o != s) {
                            lift(before, s, None);
                        }
                    }
                    let layout = Layout {
                        background: slide.background.clone(),
                        shapes,
                        color_map: slide.color_map,
                        ..old.clone()
                    };
                    if let Some(m) = masters.get_mut(&old.master) {
                        m.layouts.push(l);
                    }
                    let background = slide.background_detail.clone();
                    if layout != *old || background.as_ref() != self.layout_backgrounds.get(&l) {
                        let page = LayoutPage { layout, background };
                        to.layouts.push((l, Some(page)));
                    }
                }
                // A copy of a layout, or a new one.
                None => {
                    let Some(like) = deck.layouts.get(&slide.layout) else {
                        continue;
                    };
                    if self.masters.contains_key(&MasterId(slide.layout.0)) {
                        continue;
                    }
                    let Some(master) = self.masters.get(&like.master) else {
                        continue;
                    };
                    let layout = Layout {
                        name: self.free_layout_name(master, &like.name),
                        kind: like.kind.clone(),
                        master: like.master,
                        background: slide.background.clone(),
                        shapes,
                        show_master_shapes: like.show_master_shapes,
                        color_map: slide.color_map,
                        source: slide.source.clone(),
                    };
                    if let Some(m) = masters.get_mut(&like.master) {
                        m.layouts.push(LayoutId(id.0));
                    }
                    let background = slide.background_detail.clone();
                    let page = LayoutPage { layout, background };
                    to.layouts.push((LayoutId(id.0), Some(page)));
                }
            }
        }
        for (id, layouts) in old_order {
            let Some(m) = masters.get_mut(&id) else {
                continue;
            };
            for (i, l) in layouts.into_iter().enumerate() {
                if deck.slides.contains_key(&SlideId(l.0)) {
                    continue;
                }
                if self.layout_used(l) {
                    m.layouts.insert(i.min(m.layouts.len()), l);
                } else {
                    to.layouts.push((l, None));
                }
            }
        }
        to.masters = masters
            .into_iter()
            .filter(|(id, m)| self.masters.get(id) != Some(m))
            .collect();
        let changed = !to.masters.is_empty() || !to.layouts.is_empty();
        changed.then(|| SlideOp::SetPages(Box::new(to)))
    }

    /// Whether a slide has this layout.
    pub fn layout_used(&self, layout: LayoutId) -> bool {
        self.slides.values().any(|s| s.layout == layout)
    }

    fn check_page(&self, shapes: &[Shape], detail: Option<&FillDetail>) -> Result<(), SlideError> {
        let mut seen = std::collections::HashSet::new();
        for s in shapes {
            if !seen.insert(s.id) {
                return Err(SlideError::IdInUse(s.id.0));
            }
            self.check_shape(s)?;
        }
        detail.map_or(Ok(()), |d| self.check_detail(d))
    }

    /// Whether masters list their own layouts, all of them and once, and
    /// slides have layouts that exist.
    fn check_pages(&self) -> Result<(), SlideError> {
        let mut listed = 0;
        for (id, m) in &self.masters {
            let mut seen = std::collections::HashSet::new();
            for l in &m.layouts {
                let own = self.layouts.get(l).is_some_and(|x| x.master == *id);
                if !own || !seen.insert(*l) {
                    return Err(SlideError::NoLayout(*l));
                }
            }
            listed += seen.len();
        }
        if listed != self.layouts.len() {
            return Err(SlideError::BadIndex(listed));
        }
        let gone = |s: &&Slide| !self.layouts.contains_key(&s.layout);
        match self.slides.values().find(gone) {
            Some(s) => Err(SlideError::NoLayout(s.layout)),
            None => Ok(()),
        }
    }

    pub(super) fn set_pages(&mut self, to: &MasterPages) -> Result<SlideOp, SlideError> {
        for (id, m) in &to.masters {
            if !self.masters.contains_key(id) {
                return Err(SlideError::NoMaster(*id));
            }
            self.check_page(&m.shapes, m.background_detail.as_ref())?;
        }
        for (id, m) in &to.added {
            let used = self.masters.contains_key(id)
                || self.layouts.contains_key(&LayoutId(id.0))
                || self.slides.contains_key(&SlideId(id.0));
            if used {
                return Err(SlideError::IdInUse(id.0));
            }
            self.check_page(&m.shapes, m.background_detail.as_ref())?;
        }
        if let Some(id) = to.removed.iter().find(|m| !self.masters.contains_key(m)) {
            return Err(SlideError::NoMaster(*id));
        }
        for (id, l) in &to.layouts {
            let used = self.masters.contains_key(&MasterId(id.0))
                || self.slides.contains_key(&SlideId(id.0));
            if used {
                return Err(SlideError::IdInUse(id.0));
            }
            if let Some(l) = l {
                self.check_page(&l.layout.shapes, l.background.as_ref())?;
            }
        }
        let old = self.swap_pages(to.clone());
        if let Err(e) = self.check_pages() {
            self.swap_pages(old);
            return Err(e);
        }
        self.pages_revision += 1;
        for (id, m) in to.masters.iter().chain(&to.added) {
            self.reserve(id.0);
            m.shapes.iter().for_each(|s| self.reserve_shape(s));
        }
        for (id, l) in &to.layouts {
            self.reserve(id.0);
            let shapes = l.iter().flat_map(|l| &l.layout.shapes);
            shapes.for_each(|s| self.reserve_shape(s));
        }
        Ok(SlideOp::SetPages(Box::new(old)))
    }

    /// Puts these pages in and returns those that were there. In the other
    /// order, so that pages named twice go back as they were.
    fn swap_pages(&mut self, to: MasterPages) -> MasterPages {
        let mut old = MasterPages::default();
        for (id, m) in to.masters {
            if let Some(m) = self.masters.insert(id, m) {
                old.masters.push((id, m));
            }
        }
        for (id, m) in to.added {
            self.masters.insert(id, m);
            old.removed.push(id);
        }
        for id in to.removed {
            if let Some(m) = self.masters.remove(&id) {
                old.added.push((id, m));
            }
        }
        for (id, l) in to.layouts {
            let background = self.layout_backgrounds.remove(&id);
            let before = match l {
                Some(l) => {
                    if let Some(d) = l.background {
                        self.layout_backgrounds.insert(id, d);
                    }
                    self.layouts.insert(id, l.layout)
                }
                None => self.layouts.remove(&id),
            };
            old.layouts
                .push((id, before.map(|layout| LayoutPage { layout, background })));
        }
        old.masters.reverse();
        old.layouts.reverse();
        old
    }
}

#[cfg(test)]
#[path = "pages_tests.rs"]
mod tests;
