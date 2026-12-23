//! The Slide Show tab: how the show goes, custom shows and practicing.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use ed_model::doc::Color;
use ed_model::slides::{CustomShow, SlideError, SlideId};
use ed_model::slides::{ShowKind, ShowRange, ShowSettings};
use ed_ui::actions::{SlideShowCommand, SlideShowState};
use ed_ui::color_picker::Colors;
use ed_ui::colors::Paint;
use ed_ui::dialog::{Dialog, Form, Input, Row};
use gpui::{Context, SharedString, Window};

use super::SlidesView;
use super::actions::slides;
use crate::show::{Start, elapsed};

const KINDS: [ShowKind; 3] = [ShowKind::Speaker, ShowKind::Window, ShowKind::Kiosk];

impl SlidesView {
    pub(super) fn show_state(&self) -> SlideShowState {
        let show = &self.editor.presentation().show;
        SlideShowState {
            shows: show.shows.iter().map(|s| (s.id, s.name.clone())).collect(),
            timings: show.timings,
            timed: self.editor.has_timings(),
            again: show.again,
        }
    }

    /// The show as it is set up, from this slide or the first one.
    pub(super) fn show_from(&self, from: Option<usize>) -> Start {
        let show = &self.editor.presentation().show;
        Start {
            from,
            range: show.range,
            kind: show.kind,
            presenter: self.presenter,
            rehearsed: None,
            beside: self.played.folder(),
        }
    }

    pub(super) fn slide_show(
        &mut self,
        command: SlideShowCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), SlideError> {
        use SlideShowCommand as C;
        let mut show = self.editor.presentation().show.clone();
        match command {
            C::Custom(id) => {
                self.show = Some(Start {
                    range: ShowRange::Custom(id),
                    ..self.show_from(None)
                });
            }
            C::NewCustom => self.ask_custom(None, window, cx),
            C::EditCustom(id) => self.ask_custom(show.show(id).cloned(), window, cx),
            C::DeleteCustom(id) => return self.editor.delete_custom_show(id),
            C::SetUp => self.ask_set_up(window, cx),
            C::Rehearse => {
                let view = cx.weak_entity();
                let window = window.window_handle();
                let start = self.show_from(None);
                self.show = Some(Start {
                    kind: ShowKind::Speaker,
                    presenter: false,
                    rehearsed: Some(Box::new(move |times, cx| {
                        let ask = |_, window: &mut Window, cx: &mut gpui::App| {
                            view.update(cx, |v, cx| v.ask_times(times, window, cx)).ok();
                        };
                        window.update(cx, ask).ok();
                    })),
                    ..start
                });
            }
            C::ClearTimings => return self.editor.clear_timings(),
            C::UseTimings(on) => {
                show.timings = on;
                return self.editor.set_show("Use Timings", show);
            }
            C::Again(on) => {
                show.again = on;
                return self.editor.set_show("Loop until Esc", show);
            }
        }
        Ok(())
    }

    /// After practicing: whether to keep the times.
    fn ask_times(
        &mut self,
        times: Vec<(SlideId, u32)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let total: u64 = times.iter().map(|t| u64::from(t.1)).sum();
        let total = elapsed(Duration::from_millis(total));
        let view = cx.entity();
        Dialog::new("Slide Timings")
            .rows([Row::note(format!(
                "The show took {total}. Keep how long each slide was there, \
                 so that the show goes on by itself?"
            ))])
            .confirm("Keep")
            .on_ok(move |_, window, cx| {
                view.update(cx, |v, cx| {
                    let r = v.editor.set_timings(&times);
                    v.report(r, window, cx);
                });
                Ok(())
            })
            .open(window, cx);
    }

    fn ask_set_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pres = self.editor.presentation();
        let show = pres.show.clone();
        let count = pres.slide_ids().len();
        let here = self.editor.current_slide();
        let theme = here.and_then(|id| pres.colors(id)).map(|c| c.0.colors);
        let theme = theme.unwrap_or_default();
        let pen = here.map_or(0xFF0000, |id| pres.rgb(id, &show.pen));
        let (first, last) = match show.range {
            ShowRange::Slides(a, b) => (a, b),
            _ => (1, count as u32),
        };
        let custom = match show.range {
            ShowRange::Custom(id) => show.shows.iter().position(|s| s.id == id),
            _ => (!show.shows.is_empty()).then_some(0),
        };
        let range = match show.range {
            ShowRange::All => 0,
            ShowRange::Slides(..) => 1,
            ShowRange::Custom(_) => 2,
        };
        let mut ranges = vec!["All slides", "Some slides"];
        if !show.shows.is_empty() {
            ranges.push("Custom show");
        }
        let names: Vec<_> = show.shows.iter().map(|s| s.name.clone()).collect();
        let kind = KINDS.iter().position(|k| *k == show.kind);
        let number = |id, value: u32| {
            Input::number(id, f64::from(value))
                .range(1.0, count.max(1) as f64)
                .step(1.0)
                .width(70.)
        };
        let is = |n| move |f: &Form| f.chosen("range") == Some(n);
        let view = cx.entity();
        Dialog::new("Set Up Show")
            .rows([
                Row::new(
                    "Shown",
                    Input::pick(
                        "kind",
                        [
                            "On the whole screen",
                            "In a window",
                            "By itself, over and over",
                        ],
                        kind,
                    ),
                ),
                Row::new("Slides", Input::pick("range", ranges, range)),
                Row::of(
                    "First, last",
                    [number("first", first), number("last", last)],
                )
                .when(is(1)),
                Row::new("Custom show", Input::pick("custom", names, custom)).when(is(2)),
                Row::new(
                    "Next slide",
                    Input::choice(
                        "timings",
                        ["By hand", "After its time"],
                        usize::from(show.timings),
                    ),
                ),
                Row::wide(Input::check(
                    "again",
                    "Begin again after the last slide, until Esc",
                    show.again,
                )),
                Row::wide(Input::check(
                    "plain",
                    "Show without animations",
                    !show.animation,
                )),
                Row::new(
                    "Pen color",
                    Input::color("pen", Colors::new(theme, Paint::Rgb(pen))),
                ),
            ])
            .on_ok(move |form, window, cx| {
                let to = set_up(form, &show, &theme, pen)?;
                view.update(cx, |v, cx| {
                    let r = v.editor.set_show("Set Up Show", to);
                    v.report(r, window, cx);
                });
                Ok(())
            })
            .open(window, cx);
    }

    /// The dialog that puts a custom show together: all slides at the left,
    /// those of the show in their order at the right.
    fn ask_custom(&mut self, old: Option<CustomShow>, window: &mut Window, cx: &mut Context<Self>) {
        let pres = self.editor.presentation();
        let ids: Rc<[SlideId]> = pres.slide_ids().into();
        let names: Rc<[SharedString]> = slides(pres).into();
        let (id, name, chosen) = match old {
            Some(s) => (s.id, s.name, s.slides),
            None => {
                let id = pres.show.free_id();
                (id, format!("Custom Show {}", id + 1), Vec::new())
            }
        };
        let place = |s: &SlideId| ids.iter().position(|id| id == s);
        // Slides that are gone fall out here: what is shown is what is kept.
        let list = Rc::new(RefCell::new(Picked {
            slides: chosen.iter().filter_map(place).collect(),
        }));
        let shown = list.borrow().names(&names);
        let button = |id: &'static str,
                      name: &'static str,
                      does: fn(&mut Picked, &Form) -> Option<usize>| {
            let (list, names) = (list.clone(), names.clone());
            Input::button(id, name, move |form, _, cx| {
                let at = does(&mut list.borrow_mut(), form);
                let shown = list.borrow().names(&names);
                form.set_options("in", shown, at, cx);
            })
        };
        let has = |id| move |f: &Form| f.chosen(id).is_some();
        let buttons = [
            button("add", "Add", |p, f| p.add(f.chosen("all")?, f.chosen("in")))
                .enabled(has("all")),
            button("remove", "Remove", |p, f| p.remove(f.chosen("in")?)).enabled(has("in")),
            button("up", "Up", |p, f| p.shift(f.chosen("in")?, false)).enabled(has("in")),
            button("down", "Down", |p, f| p.shift(f.chosen("in")?, true)).enabled(has("in")),
        ];
        let view = cx.entity();
        let all = names.to_vec();
        let picked = list.clone();
        Dialog::new("Custom Show")
            .width(620.)
            .rows([
                Row::new("Name", Input::text("name", name)),
                Row::wides([
                    Input::list("all", all, 0, 260.).width(280.),
                    Input::list("in", shown, None, 260.).width(280.),
                ]),
                Row::wides(buttons),
                Row::note("All slides are at the left, those of the show at the right."),
            ])
            .on_ok(move |form, window, cx| {
                let name = form.text("name").trim().to_owned();
                if name.is_empty() {
                    return Err("Give the show a name.".into());
                }
                let slides: Vec<_> = picked.borrow().slides.iter().map(|i| ids[*i]).collect();
                if slides.is_empty() {
                    return Err("Add a slide first.".into());
                }
                view.update(cx, |v, cx| {
                    let r = v.editor.keep_custom_show(CustomShow { id, name, slides });
                    v.report(r, window, cx);
                });
                Ok(())
            })
            .open(window, cx);
    }
}

/// The settings a filled in Set Up dialog asks for.
fn set_up(
    form: &Form,
    old: &ShowSettings,
    theme: &[u32; 12],
    pen: u32,
) -> Result<ShowSettings, SharedString> {
    let mut to = old.clone();
    let kind = form.chosen("kind").and_then(|i| KINDS.get(i));
    to.kind = kind.copied().unwrap_or(old.kind);
    to.range = match form.chosen("range") {
        Some(1) => {
            let (Some(a), Some(b)) = (form.number("first"), form.number("last")) else {
                return Err("Give the first and the last slide.".into());
            };
            if a > b {
                return Err("The first slide comes after the last one.".into());
            }
            ShowRange::Slides(a.round() as u32, b.round() as u32)
        }
        Some(2) => match form.chosen("custom").and_then(|i| old.shows.get(i)) {
            Some(s) => ShowRange::Custom(s.id),
            None => return Err("Choose a custom show.".into()),
        },
        _ => ShowRange::All,
    };
    to.timings = form.chosen("timings") == Some(1);
    to.again = form.is_on("again");
    to.animation = !form.is_on("plain");
    // A pen of the theme stays one as long as nobody chooses another.
    if let Some(rgb) = form.paint("pen").rgb(theme).filter(|c| *c != pen) {
        to.pen = Color::Rgb(rgb);
    }
    Ok(to)
}

/// The slides of a custom show while its dialog is open, by index.
struct Picked {
    slides: Vec<usize>,
}

/// Each says which one is chosen afterwards.
impl Picked {
    fn names(&self, all: &[SharedString]) -> Vec<SharedString> {
        let name = |i: &usize| all.get(*i).cloned();
        self.slides.iter().filter_map(name).collect()
    }

    /// Puts a slide after the one at `after`, or last.
    fn add(&mut self, slide: usize, after: Option<usize>) -> Option<usize> {
        let at = after.map_or(self.slides.len(), |a| (a + 1).min(self.slides.len()));
        self.slides.insert(at, slide);
        Some(at)
    }

    fn remove(&mut self, at: usize) -> Option<usize> {
        if at < self.slides.len() {
            self.slides.remove(at);
        }
        let last = self.slides.len().checked_sub(1)?;
        Some(at.min(last))
    }

    fn shift(&mut self, at: usize, down: bool) -> Option<usize> {
        let to = if down { at + 1 } else { at.wrapping_sub(1) };
        if to >= self.slides.len() {
            return Some(at);
        }
        self.slides.swap(at, to);
        Some(to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_custom_show_is_put_together_slide_by_slide() {
        let mut p = Picked { slides: Vec::new() };
        assert_eq!(p.add(4, None), Some(0));
        assert_eq!(p.add(2, Some(0)), Some(1));
        // The same slide again, between the two.
        assert_eq!(p.add(4, Some(0)), Some(1));
        assert_eq!(p.slides, [4, 4, 2]);
        assert_eq!(p.shift(2, false), Some(1));
        assert_eq!(p.slides, [4, 2, 4]);
        assert_eq!(p.shift(2, true), Some(2));
        assert_eq!(p.shift(0, true), Some(1));
        assert_eq!(p.shift(0, false), Some(0));
        assert_eq!(p.slides, [2, 4, 4]);
        assert_eq!(p.remove(2), Some(1));
        assert_eq!(p.remove(0), Some(0));
        assert_eq!(p.remove(0), None);
        assert!(p.slides.is_empty());
    }
}
