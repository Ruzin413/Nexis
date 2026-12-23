//! The slide show: full screen, one slide at a time, fitted on black. Hidden
//! slides are skipped. After the last slide a black screen says the show is
//! over. [`play`] knows what shows at a moment, [`window`] draws it, for the
//! audience and in the presenter view.

use ed_model::slides::{Presentation, ShowKind, ShowRange, SlideId};
use ed_render::Point;
use gpui::{App, KeyBinding, actions};

pub mod change;
pub mod clips;
mod ink;
pub mod morphing;
pub mod moved;
mod play;
mod rehearse;
mod times;
mod warp;
mod window;

pub use window::{elapsed, open, read};

pub const CONTEXT: &str = "SlideShow";

actions!(
    slide_show,
    [
        ShowNext,
        ShowPrev,
        ShowFirst,
        ShowLast,
        ShowExit,
        ShowPresenter,
        ShowBlack,
        ShowWhite,
        ShowSlides,
        ShowStop,
        ShowMenu,
        UseArrow,
        UseLaser,
        UsePen,
        UseHighlighter,
        UseEraser,
        EraseInk
    ]
);

pub fn key_bindings() -> Vec<KeyBinding> {
    let c = Some(CONTEXT);
    let mut v = Vec::new();
    for k in ["right", "down", "space", "enter", "pagedown", "n"] {
        v.push(KeyBinding::new(k, ShowNext, c));
    }
    for k in ["left", "up", "backspace", "pageup", "p"] {
        v.push(KeyBinding::new(k, ShowPrev, c));
    }
    v.push(KeyBinding::new("home", ShowFirst, c));
    v.push(KeyBinding::new("end", ShowLast, c));
    v.push(KeyBinding::new("escape", ShowExit, c));
    v.push(KeyBinding::new("v", ShowPresenter, c));
    for k in ["g", "-"] {
        v.push(KeyBinding::new(k, ShowSlides, c));
    }
    for k in ["s", "+"] {
        v.push(KeyBinding::new(k, ShowStop, c));
    }
    v.push(KeyBinding::new("shift-f10", ShowMenu, c));
    v.push(KeyBinding::new("ctrl-a", UseArrow, c));
    v.push(KeyBinding::new("ctrl-l", UseLaser, c));
    v.push(KeyBinding::new("ctrl-p", UsePen, c));
    v.push(KeyBinding::new("ctrl-i", UseHighlighter, c));
    v.push(KeyBinding::new("ctrl-e", UseEraser, c));
    v.push(KeyBinding::new("e", EraseInk, c));
    for k in ["b", "."] {
        v.push(KeyBinding::new(k, ShowBlack, c));
    }
    for k in ["w", ","] {
        v.push(KeyBinding::new(k, ShowWhite, c));
    }
    v
}

/// Gets the milliseconds each slide was shown.
pub type Rehearsed = Box<dyn FnOnce(Vec<(SlideId, u32)>, &mut App)>;

/// How a show begins.
pub struct Start {
    /// The slide to start at; the first one shown without.
    pub from: Option<usize>,
    pub range: ShowRange,
    pub kind: ShowKind,
    /// The presenter view opens on this screen when there is a second one.
    pub presenter: bool,
    /// The show is practiced, and this hears how long it took.
    pub rehearsed: Option<Rehearsed>,
    /// The folder of the presentation, for videos beside it.
    pub beside: Option<std::path::PathBuf>,
}

/// Where a show asked to start at slide `from` begins in `order`: that
/// slide, or the next one shown.
pub fn start_at(order: &[usize], from: usize) -> usize {
    order.iter().position(|&i| i >= from).unwrap_or(order.len())
}

/// The slide, fitted and centred in a `w` by `h` screen.
pub fn fit(w: f32, h: f32, sw: f32, sh: f32) -> (f32, Point) {
    let (w, h) = (w.max(1.0), h.max(1.0));
    let s = (w / sw.max(1.0)).min(h / sh.max(1.0));
    (s, Point::new((w - sw * s) / 2.0, (h - sh * s) / 2.0))
}

/// What moving through the show did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Shows the slide at this index in the presentation.
    Slide(usize),
    /// The black "end of slide show" screen.
    End,
    /// Nothing left: the show window closes.
    Close,
}

/// Where the show is: the slides it steps through, in order, and its place
/// in them. Position `order.len()` is the black end screen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Nav {
    order: Vec<usize>,
    at: usize,
    /// Begins again after the last slide.
    again: bool,
}

impl Nav {
    /// A show of `pres` starting at slide `from` (or the next slide shown).
    #[cfg(test)]
    pub fn new(pres: &Presentation, from: usize) -> Nav {
        Nav::of(pres, ShowRange::All, Some(from), false)
    }

    /// The slides of `range`, from the slide `from`. Everything is shown
    /// when that slide is not one of them.
    pub fn of(pres: &Presentation, range: ShowRange, from: Option<usize>, again: bool) -> Nav {
        let mut order = pres.show_order(range);
        let at = match from {
            None => 0,
            Some(from) => match order.iter().position(|i| *i == from) {
                Some(at) => at,
                None => {
                    order = pres.show_order(ShowRange::All);
                    start_at(&order, from)
                }
            },
        };
        Nav { order, at, again }
    }

    /// The slide index shown now, or `None` on the end screen.
    pub fn current(&self) -> Option<usize> {
        self.order.get(self.at).copied()
    }

    /// Slides the show passes through.
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.order.len()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    /// Whether the black end screen is showing.
    #[cfg(test)]
    pub fn ended(&self) -> bool {
        self.at >= self.order.len()
    }

    fn here(&self) -> Step {
        match self.current() {
            Some(i) => Step::Slide(i),
            None => Step::End,
        }
    }

    /// The slide after the one shown, if there is one.
    pub fn peek(&self) -> Option<usize> {
        let next = self.order.get(self.at + 1);
        next.or(self.order.first().filter(|_| self.again)).copied()
    }

    /// To the slide at this index, also a hidden one: it then comes after
    /// the one shown now.
    pub fn go_to(&mut self, index: usize) {
        self.at = match self.order.iter().position(|i| *i == index) {
            Some(at) => at,
            None => {
                let at = (self.at + 1).min(self.order.len());
                self.order.insert(at, index);
                at
            }
        };
    }

    /// Forward one: to the next slide, then the end screen, then close.
    pub fn next(&mut self) -> Step {
        if self.at < self.order.len() {
            self.at += 1;
            if self.again && self.at == self.order.len() {
                self.at = 0;
            }
            return self.here();
        }
        Step::Close
    }

    /// Back one: from the end screen to the last slide, never before the first.
    pub fn prev(&mut self) -> Step {
        self.at = self.at.saturating_sub(1).min(self.order.len());
        self.here()
    }

    /// Home: the first slide shown.
    pub fn first(&mut self) -> Step {
        self.at = 0;
        self.here()
    }

    /// End: the last slide shown.
    pub fn last(&mut self) -> Step {
        self.at = self.order.len().saturating_sub(1);
        self.here()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A blank presentation with `n` slides, slide 1 hidden when `hide_1`.
    fn deck(n: usize, hide_1: bool) -> Presentation {
        let (mut pres, _) = ed_pptx::blank().unwrap();
        let layout = *pres.layouts.keys().next().unwrap();
        for i in 1..n {
            let op = pres.add_slide(layout, i).unwrap();
            ed_model::history::Document::apply(&mut pres, &op).unwrap();
        }
        if hide_1 && n > 1 {
            let hide = ed_model::slide_ops::SlideOp::SetHidden {
                slide: pres.slide_ids()[1],
                hidden: true,
            };
            ed_model::history::Document::apply(&mut pres, &hide).unwrap();
        }
        pres
    }

    #[test]
    fn hidden_slides_are_skipped_and_the_start_moves_on() {
        let pres = deck(4, true);
        let order = pres.show_order(ShowRange::All);
        assert_eq!(order, vec![0, 2, 3]);
        // Shift+F5 on the hidden slide starts at the next one shown.
        assert_eq!(start_at(&order, 1), 1);
        assert_eq!(start_at(&order, 3), 2);
        assert_eq!(start_at(&order, 9), 3);
        assert_eq!(Nav::new(&pres, 1).current(), Some(2));
        assert_eq!(Nav::new(&pres, 0).current(), Some(0));
    }

    #[test]
    fn the_show_steps_forward_and_back_and_ends_on_black() {
        let pres = deck(4, true);
        let mut nav = Nav::new(&pres, 0);
        assert_eq!(nav.len(), 3);
        assert_eq!(nav.current(), Some(0));
        assert_eq!(nav.next(), Step::Slide(2));
        assert_eq!(nav.next(), Step::Slide(3));
        assert_eq!(nav.next(), Step::End);
        assert!(nav.ended());
        assert_eq!(nav.current(), None);
        // One more step past the end closes the show.
        assert_eq!(nav.next(), Step::Close);
        assert_eq!(nav.next(), Step::Close);
        // Back from the end screen returns to the last slide.
        assert_eq!(nav.prev(), Step::Slide(3));
        assert_eq!(nav.prev(), Step::Slide(2));
        assert_eq!(nav.prev(), Step::Slide(0));
        // Back at the first slide stays there.
        assert_eq!(nav.prev(), Step::Slide(0));
        assert_eq!(nav.current(), Some(0));
    }

    #[test]
    fn a_link_leads_to_a_hidden_slide_too() {
        let pres = deck(4, true);
        let mut nav = Nav::new(&pres, 2);
        nav.go_to(1);
        assert_eq!(nav.current(), Some(1));
        // On from there as if it had been in its order.
        assert_eq!(nav.next(), Step::Slide(3));
        nav.go_to(0);
        assert_eq!((nav.current(), nav.peek()), (Some(0), Some(2)));
    }

    #[test]
    fn a_show_that_loops_begins_again() {
        let pres = deck(4, true);
        let mut nav = Nav::of(&pres, ShowRange::Slides(1, 3), None, true);
        assert_eq!((nav.current(), nav.peek()), (Some(0), Some(2)));
        assert_eq!(nav.next(), Step::Slide(2));
        assert_eq!(nav.peek(), Some(0));
        assert_eq!(nav.next(), Step::Slide(0));
        // From a slide outside of the range: everything is shown.
        let nav = Nav::of(&pres, ShowRange::Slides(1, 2), Some(3), false);
        assert_eq!((nav.current(), nav.len()), (Some(3), 3));
    }

    #[test]
    fn home_and_end_jump_to_the_first_and_last_slide_shown() {
        let pres = deck(4, true);
        let mut nav = Nav::new(&pres, 0);
        assert_eq!(nav.last(), Step::Slide(3));
        assert_eq!(nav.first(), Step::Slide(0));
        assert_eq!(nav.last(), Step::Slide(3));
        nav.next();
        assert!(nav.ended());
        assert_eq!(nav.first(), Step::Slide(0));
        nav.next();
        nav.next();
        nav.next();
        assert!(nav.ended());
        assert_eq!(nav.last(), Step::Slide(3));
    }

    #[test]
    fn an_empty_presentation_shows_the_end_screen_without_crashing() {
        let (mut pres, _) = ed_pptx::blank().unwrap();
        for id in pres.slide_ids().to_vec() {
            let op = ed_model::slide_ops::SlideOp::DeleteSlide { id };
            ed_model::history::Document::apply(&mut pres, &op).unwrap();
        }
        assert_eq!(pres.slide_ids().len(), 0);
        let mut nav = Nav::new(&pres, 0);
        assert!(nav.is_empty() && nav.ended());
        assert_eq!(nav.current(), None);
        assert_eq!(nav.prev(), Step::End);
        assert_eq!(nav.first(), Step::End);
        assert_eq!(nav.last(), Step::End);
        assert_eq!(nav.next(), Step::Close);
        assert_eq!(nav.peek(), None);
        // Shift+F5 with nothing shown.
        assert_eq!(
            Nav::new(&pres, 3),
            Nav {
                order: vec![],
                at: 0,
                again: false
            }
        );
    }

    #[test]
    fn every_show_key_is_bound() {
        let bindings = key_bindings();
        let bound = |action: &str, keys: &[&'static str]| {
            for k in keys {
                let want: String = gpui::Keystroke::parse(k)
                    .unwrap_or_else(|_| panic!("{k} is not a key"))
                    .unparse(gpui::OperatingSystem::Windows);
                let found = bindings.iter().any(|b| {
                    b.action().name() == action
                        && b.keystrokes()
                            .iter()
                            .map(|s| s.unparse(gpui::OperatingSystem::Windows))
                            .collect::<Vec<_>>()
                            == vec![want.clone()]
                });
                assert!(found, "{k} does not do {action}");
            }
        };
        bound(
            "slide_show::ShowNext",
            &["right", "down", "space", "enter", "pagedown"],
        );
        bound(
            "slide_show::ShowPrev",
            &["left", "up", "backspace", "pageup"],
        );
        bound("slide_show::ShowFirst", &["home"]);
        bound("slide_show::ShowLast", &["end"]);
        bound("slide_show::ShowExit", &["escape"]);
        bound("slide_show::ShowPresenter", &["v"]);
        bound("slide_show::ShowSlides", &["g", "-"]);
        bound("slide_show::ShowStop", &["s", "+"]);
        bound("slide_show::UseArrow", &["ctrl-a"]);
        bound("slide_show::UseLaser", &["ctrl-l"]);
        bound("slide_show::UsePen", &["ctrl-p"]);
        bound("slide_show::UseHighlighter", &["ctrl-i"]);
        bound("slide_show::UseEraser", &["ctrl-e"]);
        bound("slide_show::EraseInk", &["e"]);
    }

    #[test]
    fn slides_are_fitted_and_centred() {
        // A 16:9 slide on a 4:3 screen: full width, bars above and below.
        let (s, o) = fit(1024.0, 768.0, 1280.0, 720.0);
        assert_eq!(s, 0.8);
        assert_eq!(o, Point::new(0.0, (768.0 - 576.0) / 2.0));
        // A window with no size yet still gives a usable, non-negative scale.
        let (s, o) = fit(0.0, 0.0, 1280.0, 720.0);
        assert!(s > 0.0 && o.x >= 0.0 && o.y >= 0.0);
    }
}
