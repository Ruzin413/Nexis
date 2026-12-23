//! Whole slides on the Home tab: their layout, and sections with their names
//! in the list of slides.

use std::rc::Rc;

use ed_model::slides::{Placeholder, PlaceholderKind, Presentation, SlideError, SlideId};
use ed_render::{Color, DisplayList, Item, Point, Rect};
use ed_text::Shaper;
use ed_ui::actions::{SectionCommand, SlideLayoutPicture, SlidePageCommand, SlidePageState};
use ed_ui::dialog::{Dialog, Input, Row};
use gpui::{Context, Window};

use super::{
    ACCENT, Geometry, Layers, NUMBERS, STRIP, STRIP_TOP, SlidesView, THUMB_GAP, drop_index,
    number_color,
};

/// Height of a section's name in the list.
const HEAD: f32 = 26.0;
const SIZE: f32 = 12.0;
const HEAD_ON: Color = Color(0xE1DEDDFF);
const UNTITLED: &str = "Untitled Section";

#[derive(Default)]
pub(super) struct Sections {
    /// Ids of the sections whose slides are not listed.
    folded: Vec<String>,
    /// Where a dragged slide would go.
    over: Option<usize>,
}

#[cfg(test)]
impl Sections {
    pub(super) fn count_folded(&self) -> usize {
        self.folded.len()
    }
}

/// Consecutive slides in the list, with the name of their section above.
#[derive(Clone, Debug, PartialEq)]
struct Run {
    /// Where it starts, not scrolled.
    top: f32,
    head: f32,
    first: usize,
    count: usize,
    folded: bool,
}

/// Where the thumbnails are, with sections among them.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Strip {
    runs: Vec<Run>,
    geometry: Geometry,
    height: f32,
}

impl Strip {
    /// `sections` have this many slides each and are folded or not; none for
    /// a presentation without them.
    fn new(geometry: Geometry, slides: usize, sections: &[(usize, bool)]) -> Strip {
        let plain = [(slides, false)];
        let (all, head) = match sections.is_empty() {
            true => (&plain[..], 0.0),
            false => (sections, HEAD),
        };
        let (mut top, mut first) = (STRIP_TOP, 0);
        let mut runs = Vec::with_capacity(all.len());
        for &(count, folded) in all {
            runs.push(Run {
                top,
                head,
                first,
                count,
                folded,
            });
            let shown = if folded { 0 } else { count };
            top += head + shown as f32 * geometry.stride();
            first += count;
        }
        Strip {
            runs,
            geometry,
            height: top + STRIP_TOP,
        }
    }

    pub(super) fn height(&self) -> f32 {
        self.height
    }

    fn run_of(&self, slide: usize) -> Option<&Run> {
        self.runs
            .iter()
            .find(|r| (r.first..r.first + r.count).contains(&slide))
    }

    /// Thumbnail `slide`, unless its section is folded.
    pub(super) fn thumb(&self, slide: usize, scroll: f32) -> Option<Rect> {
        let r = self.run_of(slide).filter(|r| !r.folded)?;
        let y = r.top + r.head + (slide - r.first) as f32 * self.geometry.stride();
        Some(Rect {
            y: y - scroll,
            ..self.geometry.thumb(0, 0.0)
        })
    }

    /// The slides seen in a list this high.
    pub(super) fn seen(&self, scroll: f32, height: f32) -> Vec<usize> {
        let stride = self.geometry.stride();
        let mut all = Vec::new();
        for r in self.runs.iter().filter(|r| !r.folded) {
            let from = ((scroll - r.top - r.head) / stride).floor().max(0.0) as usize;
            let to = ((scroll + height - r.top - r.head) / stride)
                .ceil()
                .max(0.0) as usize;
            all.extend((from.min(r.count)..to.min(r.count)).map(|i| r.first + i));
        }
        all
    }

    pub(super) fn thumb_at(&self, p: Point, scroll: f32) -> Option<usize> {
        if p.x >= STRIP {
            return None;
        }
        let y = p.y + scroll;
        let r = self.runs.iter().rfind(|r| r.top + r.head <= y)?;
        let i = ((y - r.top - r.head) / self.geometry.stride()) as usize;
        (!r.folded && i < r.count).then_some(r.first + i)
    }

    fn head(&self, section: usize, scroll: f32) -> Option<Rect> {
        let r = self.runs.get(section).filter(|r| r.head > 0.0)?;
        Some(Rect::new(
            4.0,
            r.top - scroll - 4.0,
            STRIP - 12.0,
            r.head - 4.0,
        ))
    }

    fn head_at(&self, p: Point, scroll: f32) -> Option<usize> {
        (0..self.runs.len()).find(|i| self.head(*i, scroll).is_some_and(|r| r.contains(p)))
    }

    /// Where a slide dropped at `y` goes: before which slide, and into which
    /// section.
    fn gap_at(&self, y: f32, scroll: f32) -> (usize, usize) {
        let y = y + scroll;
        let i = self
            .runs
            .iter()
            .rposition(|r| r.top - 4.0 <= y)
            .unwrap_or(0);
        let Some(r) = self.runs.get(i) else {
            return (0, 0);
        };
        if r.folded {
            return (r.first + r.count, i);
        }
        let g = ((y - r.top - r.head + THUMB_GAP / 2.0) / self.geometry.stride()).round();
        (r.first + (g.max(0.0) as usize).min(r.count), i)
    }

    /// The line that shows such a place.
    fn gap_y(&self, gap: usize, section: usize, scroll: f32) -> f32 {
        let Some(r) = self.runs.get(section) else {
            return 0.0;
        };
        let after = if r.folded {
            0
        } else {
            gap.saturating_sub(r.first)
        };
        r.top + r.head + after as f32 * self.geometry.stride() - THUMB_GAP / 2.0 - scroll
    }
}

/// The layouts as small pictures, in the order of the lists.
fn pictures(pres: &Presentation) -> Vec<SlideLayoutPicture> {
    let (w, h) = (
        pres.size.width.max(1) as f32,
        pres.size.height.max(1) as f32,
    );
    let mut all = Vec::new();
    for m in pres.masters.values() {
        for l in m.layouts.iter().filter_map(|id| pres.layouts.get(id)) {
            let place = |s: &ed_model::slides::Shape| {
                let p: &Placeholder = s.placeholder.as_ref()?;
                if p.kind.is_footer() {
                    return None;
                }
                let above = || pres.master_placeholder(m, p)?.transform;
                let t = s.transform.or_else(above)?;
                let part = |v: i64, of: f32| (v as f32 / of).clamp(0.0, 1.0);
                let at = [
                    part(t.x, w),
                    part(t.y, h),
                    part(t.width, w),
                    part(t.height, h),
                ];
                Some((at, p.kind.master_kind() == PlaceholderKind::Title))
            };
            all.push(SlideLayoutPicture {
                name: l.name.clone().into(),
                places: l.shapes.iter().filter_map(place).collect(),
            });
        }
    }
    all
}

impl SlidesView {
    /// The slides a command for whole slides is for.
    fn chosen_slides(&self) -> Vec<SlideId> {
        let sorted = self.sorted();
        match sorted.is_empty() {
            true => self.editor.current_slide().into_iter().collect(),
            false => sorted,
        }
    }

    pub(super) fn page_state(&self) -> SlidePageState {
        let e = &self.editor;
        let sections = e.presentation().sections();
        let current = e.current();
        let starts = sections
            .iter()
            .any(|(_, r)| r.start == current && !r.is_empty());
        let layout = e.layout();
        SlidePageState {
            layouts: Rc::new(pictures(e.presentation())),
            layout: layout.and_then(|l| e.layouts().iter().position(|x| x.0 == l)),
            section: e.section(),
            sections: sections.len(),
            can_add: e.slide_count() > 0 && !starts,
        }
    }

    pub(super) fn page_command(
        &mut self,
        command: SlidePageCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let r = match command {
            SlidePageCommand::Layout(i) => match self.editor.layouts().get(i) {
                Some((layout, _)) => {
                    let slides = self.chosen_slides();
                    self.editor.set_layout(&slides, *layout)
                }
                None => Ok(()),
            },
            SlidePageCommand::Reset => {
                let slides = self.chosen_slides();
                self.editor.reset_slides(&slides)
            }
            SlidePageCommand::Section(c) => self.section_command(c, window, cx),
        };
        self.report(r, window, cx);
    }

    fn section_command(
        &mut self,
        command: SectionCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), SlideError> {
        use SectionCommand as S;
        let e = &mut self.editor;
        if command == S::Add {
            self.ask_section(None, window, cx);
            return Ok(());
        }
        if command == S::RemoveAll {
            return e.remove_all_sections();
        }
        let Some(at) = e.section() else {
            return Ok(());
        };
        match command {
            S::Add | S::RemoveAll => Ok(()),
            S::Rename => {
                self.ask_section(Some(at), window, cx);
                Ok(())
            }
            S::Remove => e.remove_section(at),
            S::DeleteWithSlides => e.delete_section(at),
            S::Move { up: true } if at == 0 => Ok(()),
            S::Move { up } => {
                self.followed = None;
                e.move_section(at, if up { at - 1 } else { at + 1 })
            }
            S::FoldAll(fold) => {
                self.sections.folded = match fold {
                    true => {
                        let all = e.presentation().sections().into_iter();
                        all.map(|(s, _)| s.id.clone()).collect()
                    }
                    false => Vec::new(),
                };
                self.scroll_strip(0.0);
                Ok(())
            }
        }
    }

    /// Asks for the name of a section, or of a new one at the shown slide.
    fn ask_section(&mut self, section: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let all = self.editor.presentation().sections();
        let old = section.and_then(|i| Some(all.get(i)?.0.name.clone()));
        let (title, word) = match section {
            Some(_) => ("Rename Section", "Rename"),
            None => ("Add Section", "Add"),
        };
        let view = cx.entity();
        Dialog::new(title)
            .rows([Row::new(
                "Name",
                Input::text("name", old.unwrap_or_else(|| UNTITLED.into())),
            )])
            .confirm(word)
            .on_ok(move |form, window, cx| {
                let name = form.text("name").trim().to_string();
                if name.is_empty() {
                    return Err("Give the section a name.".into());
                }
                view.update(cx, |v, cx| {
                    let r = match section {
                        Some(i) => v.editor.rename_section(i, &name),
                        None => v.editor.add_section(&name).map(|_| ()),
                    };
                    v.report(r, window, cx);
                });
                Ok(())
            })
            .open(window, cx);
    }

    pub(super) fn strip(&self, g: &Geometry) -> Strip {
        let pres = self.editor.presentation();
        let sections: Vec<(usize, bool)> = pres
            .sections()
            .into_iter()
            .map(|(s, r)| (r.len(), self.sections.folded.contains(&s.id)))
            .collect();
        Strip::new(*g, self.editor.slide_count(), &sections)
    }

    /// A press on the name of a section: the arrow folds it, the name shows
    /// its first slide, and two clicks rename it.
    pub(super) fn press_section(
        &mut self,
        g: &Geometry,
        at: Point,
        clicks: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(i) = self.strip(g).head_at(at, self.strip_scroll) else {
            return false;
        };
        let pres = self.editor.presentation();
        let Some((id, range)) = pres
            .sections()
            .get(i)
            .map(|(s, r)| (s.id.clone(), r.clone()))
        else {
            return false;
        };
        if at.x < NUMBERS - 8.0 {
            let folded = &mut self.sections.folded;
            match folded.iter().position(|f| *f == id) {
                Some(n) => drop(folded.remove(n)),
                None => folded.push(id),
            }
            self.scroll_strip(0.0);
        } else if clicks == 2 {
            self.ask_section(Some(i), window, cx);
        } else if !range.is_empty() {
            self.editor.go_to(range.start);
        }
        self.changed(window, cx);
        true
    }

    /// The gap a slide dragged to `y` would go to.
    pub(super) fn drop_gap(&mut self, g: &Geometry, y: f32) -> usize {
        let (gap, section) = self.strip(g).gap_at(y, self.strip_scroll);
        self.sections.over = Some(section);
        gap
    }

    pub(super) fn drop_slide(&mut self, from: usize, gap: usize) -> Result<(), SlideError> {
        let over = self.sections.over.take();
        self.editor.move_slide_into(drop_index(from, gap), over)
    }

    /// Unfolds the section of a slide that is to be seen.
    pub(super) fn unfold(&mut self, slide: usize) {
        let pres = self.editor.presentation();
        let id = pres
            .section_of(slide)
            .and_then(|i| Some(pres.sections().get(i)?.0.id.clone()));
        if let Some(id) = id {
            self.sections.folded.retain(|f| *f != id);
        }
    }

    pub(super) fn section_heads(&mut self, g: &Geometry, layers: &mut Layers) {
        let strip = self.strip(g);
        let current = self.editor.section();
        let names: Vec<(String, usize)> = self
            .editor
            .presentation()
            .sections()
            .into_iter()
            .map(|(s, r)| (s.name.clone(), r.len()))
            .collect();
        for (i, (name, count)) in names.into_iter().enumerate() {
            let Some(r) = strip.head(i, self.strip_scroll) else {
                continue;
            };
            if r.y + r.h < 0.0 || r.y > g.height {
                continue;
            }
            let on = current == Some(i);
            let folded = strip.runs[i].folded;
            if on {
                layers.open().push(Item::Rect {
                    rect: r,
                    color: HEAD_ON,
                });
            }
            let (x, y) = (r.x + 12.0, r.y + r.h / 2.0);
            // An arrow to the right when folded, else down.
            let points = match folded {
                true => [(-2.0, -4.0), (2.0, 0.0), (-2.0, 4.0)],
                false => [(-4.0, -2.0), (0.0, 2.0), (4.0, -2.0)],
            };
            for p in points.windows(2) {
                layers.open().push(Item::Line {
                    from: Point::new(x + p[0].0, y + p[0].1),
                    to: Point::new(x + p[1].0, y + p[1].1),
                    width: 1.4,
                    color: number_color(),
                });
            }
            let color = if on { ACCENT } else { number_color() };
            let line = r.y + r.h / 2.0 + 4.0;
            let number = self.editor.shaper().shape(&count.to_string(), SIZE);
            let end = r.x + r.w - 6.0 - number.width;
            let text = self.editor.shaper().shape(&name, SIZE);
            let room = Rect::new(r.x + 24.0, r.y, end - r.x - 32.0, r.h);
            layers.clipped(
                room,
                DisplayList {
                    items: vec![Item::Glyphs {
                        origin: Point::new(room.x, line),
                        size: SIZE,
                        color,
                        glyphs: text.glyphs,
                    }],
                },
            );
            layers.open().push(Item::Glyphs {
                origin: Point::new(end, line),
                size: SIZE,
                color: number_color(),
                glyphs: number.glyphs,
            });
        }
    }

    /// The line where a dragged slide would go.
    pub(super) fn drop_mark(&self, g: &Geometry, gap: usize, layers: &mut Layers) {
        let section = self.sections.over.unwrap_or(0);
        let y = self.strip(g).gap_y(gap, section, self.strip_scroll);
        layers.open().push(Item::Rect {
            rect: Rect::new(NUMBERS - 4.0, y - 1.5, STRIP - NUMBERS - 8.0, 3.0),
            color: ACCENT,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(strip: &Strip, y: f32) -> Option<usize> {
        strip.thumb_at(Point::new(60.0, y), 0.0)
    }

    /// Thumbnails are 160 wide, so 90 high, with 14 between them.
    fn geometry() -> Geometry {
        let g = Geometry::new(1000.0, 600.0, 1280.0, 720.0);
        assert_eq!((g.thumb_h, g.stride()), (90.0, 104.0));
        g
    }

    #[test]
    fn without_sections_the_list_is_plain() {
        let s = Strip::new(geometry(), 5, &[]);
        assert_eq!(s.height(), 24.0 + 5.0 * 104.0);
        assert_eq!(s.thumb(2, 10.0).unwrap(), geometry().thumb(2, 10.0));
        assert_eq!(s.head(0, 0.0), None);
        assert_eq!((at(&s, 12.0), at(&s, 11.0)), (Some(0), None));
        assert_eq!((at(&s, 531.0), at(&s, 533.0)), (Some(4), None));
        assert_eq!(s.gap_at(0.0, 0.0), (0, 0));
        assert_eq!(s.gap_at(9999.0, 0.0), (5, 0));
        assert_eq!(s.seen(104.0, 208.0), [0, 1, 2]);
    }

    #[test]
    fn names_stand_above_their_slides() {
        // Two slides, then a folded section of three, then one slide.
        let s = Strip::new(geometry(), 6, &[(2, false), (3, true), (1, false)]);
        // 12, a name of 26 and two slides of 104.
        let second = 12.0 + 26.0 + 208.0;
        assert_eq!(s.thumb(0, 0.0).unwrap().y, 38.0);
        assert_eq!(s.thumb(1, 0.0).unwrap().y, 142.0);
        assert_eq!(s.thumb(3, 0.0), None);
        assert_eq!(s.thumb(5, 0.0).unwrap().y, second + 52.0);
        assert_eq!(s.height(), second + 52.0 + 104.0 + 12.0);
        let head = |y: f32| s.head_at(Point::new(50.0, y), 0.0);
        assert_eq!((head(20.0), head(40.0)), (Some(0), None));
        assert_eq!(
            (head(second + 5.0), head(second + 31.0)),
            (Some(1), Some(2))
        );
        assert_eq!((at(&s, 40.0), at(&s, second + 5.0)), (Some(0), None));
        assert_eq!(at(&s, second + 60.0), Some(5));
        assert_eq!(s.seen(0.0, 100.0), [0]);
        assert_eq!(s.seen(0.0, 1000.0), [0, 1, 5]);
        // The end of the first section and the start of the third are other
        // places than their slides' numbers can tell.
        assert_eq!(s.gap_at(second - 12.0, 0.0), (2, 0));
        assert_eq!(s.gap_at(second + 10.0, 0.0), (5, 1));
        assert_eq!(s.gap_at(second + 40.0, 0.0), (5, 2));
        assert_eq!(s.gap_y(5, 2, 0.0), second + 52.0 - 7.0);
    }
}
