//! The drop-down for a font: every font of the PC, each shown in itself. The
//! list draws only what is seen, so that 500 fonts open at once.

use std::ops::Range;
use std::rc::Rc;

use gpui::{
    App, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, Global, KeyDownEvent,
    ScrollStrategy, SharedString, Subscription, UniformListScrollHandle, Window, div, prelude::*,
    px, uniform_list,
};

use crate::controls::{muted, search_field};
use crate::prompt::{Pressed, Prompt};
use crate::theme::{self, rgb};

/// The names of the PC's fonts by the alphabet, read once.
#[derive(Clone)]
struct Installed(Rc<Vec<SharedString>>);

impl Global for Installed {}

pub fn installed(cx: &mut App) -> Rc<Vec<SharedString>> {
    if let Some(list) = cx.try_global::<Installed>() {
        return list.0.clone();
    }
    let list = Rc::new(tidy(cx.text_system().all_font_names()));
    cx.set_global(Installed(list.clone()));
    list
}

/// Without doubles, and without the names that are not for people: "@" marks
/// a font turned for writing downwards, "." one of the system.
fn tidy(names: Vec<String>) -> Vec<SharedString> {
    let mut names: Vec<String> = names
        .into_iter()
        .filter(|n| !n.is_empty() && !n.starts_with(['@', '.']))
        .collect();
    names.sort_by_cached_key(|n| n.to_lowercase());
    names.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    names.into_iter().map(Into::into).collect()
}

/// Fonts used last, the newest first. The app keeps them in its settings.
#[derive(Clone, Default, PartialEq)]
pub struct Recent(pub Vec<SharedString>);

impl Global for Recent {}

const KEPT: usize = 8;

/// Remembers a font that was chosen, whichever way.
pub fn used(name: &SharedString, cx: &mut App) {
    let list = &mut cx.default_global::<Recent>().0;
    if list.first() != Some(name) {
        list.retain(|n| n != name);
        list.insert(0, name.clone());
        list.truncate(KEPT);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Picked {
    /// Show it on the page.
    Try(SharedString),
    /// Take back what was shown.
    Leave,
    Choose(SharedString),
}

#[derive(Clone, PartialEq, Debug)]
enum Line {
    Heading(&'static str),
    /// The font, and what it is used for: "Headings", "Text".
    Font(SharedString, &'static str),
}

pub struct FontPicker {
    find: Entity<Prompt>,
    /// The fonts of the document's theme: for headings and for text.
    theme: Option<[SharedString; 2]>,
    now: SharedString,
    lines: Rc<Vec<Line>>,
    at: Option<usize>,
    tried: bool,
    scroll: UniformListScrollHandle,
    _watch: [Subscription; 2],
}

impl EventEmitter<Picked> for FontPicker {}
impl EventEmitter<DismissEvent> for FontPicker {}

impl Focusable for FontPicker {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.find.focus_handle(cx)
    }
}

const LINE: f32 = 28.;
const SEEN: f32 = 13.;

fn lines(
    query: &str,
    theme: Option<&[SharedString; 2]>,
    recent: &[SharedString],
    all: &[SharedString],
) -> Vec<Line> {
    let query = query.trim().to_lowercase();
    if !query.is_empty() {
        // Those that begin with it first, then those with it anywhere.
        let named = |test: &dyn Fn(&str) -> bool| -> Vec<Line> {
            all.iter()
                .filter(|n| test(&n.to_lowercase()))
                .map(|n| Line::Font(n.clone(), ""))
                .collect()
        };
        let mut found = named(&|n| n.starts_with(&query));
        found.extend(named(&|n| !n.starts_with(&query) && n.contains(&query)));
        return found;
    }
    let mut lines = Vec::with_capacity(all.len() + KEPT + 5);
    if let Some([headings, text]) = theme {
        lines.push(Line::Heading("Fonts of the theme"));
        lines.push(Line::Font(headings.clone(), "Headings"));
        lines.push(Line::Font(text.clone(), "Text"));
    }
    if !recent.is_empty() {
        lines.push(Line::Heading("Used last"));
        lines.extend(recent.iter().map(|n| Line::Font(n.clone(), "")));
    }
    lines.push(Line::Heading("All fonts"));
    lines.extend(all.iter().map(|n| Line::Font(n.clone(), "")));
    lines
}

/// The next font up or down; headings are passed over.
fn next(lines: &[Line], at: Option<usize>, by: isize) -> Option<usize> {
    let is_font = |i: &usize| matches!(lines[*i], Line::Font(..));
    let mut found = at;
    for _ in 0..by.unsigned_abs() {
        let step = match (found, by > 0) {
            (None, _) => (0..lines.len()).find(is_font),
            (Some(i), true) => (i + 1..lines.len()).find(is_font),
            (Some(i), false) => (0..i).rev().find(is_font),
        };
        match step {
            Some(i) => found = Some(i),
            None => break,
        }
    }
    found
}

impl FontPicker {
    pub fn new(
        now: impl Into<SharedString>,
        theme: Option<[SharedString; 2]>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let find = cx.new(|cx| Prompt::search("Find a font", cx));
        let _watch = [
            cx.observe(&find, |this, _, cx| {
                this.fill(cx);
                this.at = match this.find.read(cx).is_empty() {
                    true => None,
                    false => next(&this.lines, None, 1),
                };
                this.scroll.scroll_to_item(0, ScrollStrategy::Top);
                cx.notify();
            }),
            cx.subscribe_in(&find, window, |this, _, key: &Pressed, _, cx| match key {
                Pressed::Enter => {
                    if let Some(i) = this.at {
                        this.choose(i, cx);
                    }
                }
                Pressed::Up => this.go(-1, cx),
                Pressed::Down => this.go(1, cx),
            }),
        ];
        let mut this = Self {
            find,
            theme,
            now: now.into(),
            lines: Rc::default(),
            at: None,
            tried: false,
            scroll: UniformListScrollHandle::new(),
            _watch,
        };
        this.fill(cx);
        this
    }

    fn fill(&mut self, cx: &mut Context<Self>) {
        let all = installed(cx);
        let recent = cx.try_global::<Recent>().cloned().unwrap_or_default().0;
        let query = self.find.read(cx).text();
        self.lines = Rc::new(lines(query, self.theme.as_ref(), &recent, &all));
    }

    fn go(&mut self, by: isize, cx: &mut Context<Self>) {
        self.at = next(&self.lines, self.at, by);
        if let Some(i) = self.at {
            self.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
            self.attempt(i, cx);
        }
        cx.notify();
    }

    fn attempt(&mut self, i: usize, cx: &mut Context<Self>) {
        if let Some(Line::Font(name, _)) = self.lines.get(i) {
            self.tried = true;
            cx.emit(Picked::Try(name.clone()));
        }
    }

    fn choose(&mut self, i: usize, cx: &mut Context<Self>) {
        if let Some(Line::Font(name, _)) = self.lines.get(i).cloned() {
            used(&name, cx);
            self.tried = false;
            cx.emit(Picked::Choose(name));
            cx.emit(DismissEvent);
        }
    }

    fn leave(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.tried) {
            cx.emit(Picked::Leave);
        }
    }

    fn key(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        match e.keystroke.key.as_str() {
            "escape" => {
                self.leave(cx);
                cx.emit(DismissEvent);
            }
            "pagedown" => self.go(SEEN as isize - 1, cx),
            "pageup" => self.go(1 - SEEN as isize, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn line(&self, i: usize, cx: &mut Context<Self>) -> gpui::AnyElement {
        let row = div()
            .flex()
            .items_center()
            .w_full()
            .h(px(LINE))
            .px_2()
            .gap_2();
        match &self.lines[i] {
            Line::Heading(text) => row
                .items_end()
                .text_size(px(11.))
                .text_color(rgb(theme::MUTED))
                .child(*text)
                .into_any_element(),
            Line::Font(name, note) => {
                let on = self.at == Some(i);
                row.id(i)
                    .rounded_sm()
                    .cursor_pointer()
                    .when(on, |d| d.bg(rgb(theme::SELECTED)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(16.))
                            .when(*name == self.now, |d| {
                                d.font_weight(gpui::FontWeight::SEMIBOLD)
                            })
                            .font_family(name.clone())
                            .child(name.clone()),
                    )
                    // A font of signs has no letters for its own name.
                    .when(is_signs(name), |d| {
                        d.child(div().flex_none().child(muted(name.clone())))
                    })
                    .when(!note.is_empty(), |d| {
                        d.child(div().flex_none().child(muted(*note)))
                    })
                    .on_hover(cx.listener(move |this, inside: &bool, _, cx| {
                        if *inside && this.at != Some(i) {
                            this.at = Some(i);
                            this.attempt(i, cx);
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| this.choose(i, cx)))
                    .into_any_element()
            }
        }
    }
}

fn is_signs(name: &str) -> bool {
    let name = name.to_lowercase();
    [
        "symbol",
        "wingdings",
        "webdings",
        "marlett",
        "mdl2",
        "icons",
        "extra",
    ]
    .iter()
    .any(|w| name.contains(w))
}

impl Render for FontPicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.lines.len();
        let list = uniform_list(
            "fonts",
            count,
            cx.processor(|this, range: Range<usize>, _, cx| {
                range.map(|i| this.line(i, cx)).collect()
            }),
        )
        .track_scroll(&self.scroll)
        .h(px(LINE * (count as f32).min(SEEN)))
        .w_full();
        div()
            .id("font-picker")
            .key_context("FontPicker")
            .on_key_down(cx.listener(Self::key))
            .on_hover(cx.listener(|this, inside: &bool, _, cx| {
                if !inside {
                    this.leave(cx);
                }
            }))
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .w(px(320.))
            .text_size(px(13.))
            .text_color(rgb(theme::TEXT))
            .child(search_field(self.find.clone()))
            .child(list)
            .when(count == 0, |d| {
                d.child(muted("No font on this PC has that in its name."))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> Vec<SharedString> {
        tidy(
            [
                "Kokila",
                "@Batang",
                "arial",
                "Batang",
                "Arial",
                ".System",
                "Nirmala UI",
                "",
                "Aparajita",
            ]
            .map(String::from)
            .to_vec(),
        )
    }

    #[test]
    fn names_are_sorted_without_doubles() {
        assert_eq!(all().len(), 5);
        assert_eq!(all()[0], "Aparajita");
        assert!(all()[1].eq_ignore_ascii_case("arial"));
    }

    #[test]
    fn a_search_shows_beginnings_first() {
        let found = lines("a", None, &["Kokila".into()], &all());
        let names: Vec<_> = found
            .iter()
            .map(|l| match l {
                Line::Font(n, _) => n.to_lowercase(),
                Line::Heading(h) => panic!("{h}"),
            })
            .collect();
        let want = ["aparajita", "arial", "batang", "kokila", "nirmala ui"];
        assert_eq!(names, want);
    }

    #[test]
    fn arrow_keys_pass_over_headings() {
        let theme = ["Calibri Light".into(), "Calibri".into()];
        let l = lines("", Some(&theme), &["Kokila".into()], &all());
        assert_eq!(l[0], Line::Heading("Fonts of the theme"));
        assert_eq!(next(&l, None, 1), Some(1));
        assert_eq!(next(&l, Some(2), 1), Some(4));
        assert_eq!(next(&l, Some(4), 1), Some(6));
        assert_eq!(next(&l, Some(4), -1), Some(2));
        assert_eq!(next(&l, Some(1), -1), Some(1));
        assert_eq!(next(&l, Some(6), 50), Some(l.len() - 1));
    }
}
