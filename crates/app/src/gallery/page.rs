//! The place for templates: all of them, and one at a closer look with its
//! next slides and its colors. The user's own can be changed there.

use std::path::PathBuf;

use ed_slides::design::Colors;
use ed_slides::template::{About, ours};
use ed_ui::controls::{heading, icon_button, muted, search_field, small_button};
use ed_ui::dialog::{Dialog, Input, Row};
use ed_ui::icons::icon;
use ed_ui::names::Named;
use ed_ui::theme::{self, rgb};
use gpui::{
    AnyElement, App, Context, Div, KeyDownEvent, SharedString, Stateful, Window, canvas, div, img,
    prelude::*, px,
};

use super::*;

/// Of the pictures in the list, in logical pixels.
pub(super) const CARD: (f32, f32) = (232., 131.);
const GAP: f32 = 20.;
const SIDE: f32 = 32.;
/// The picture at a closer look, and those of the next slides.
const LARGE: f32 = 760.;
const SMALL: (f32, f32) = (116., 66.);

pub(super) fn sign(kind: Kind) -> (&'static str, u32) {
    match kind {
        Kind::Excel => ("sheet", theme::EXCEL),
        Kind::Presentation => ("presentation", theme::POWERPOINT),
        _ => ("file-text", theme::WORD),
    }
}

impl Gallery {
    /// The picture in a box of this size; the sign of the program until it is
    /// drawn, and for those that have none.
    pub(super) fn thumb(
        &self,
        entry: &Entry,
        (set, at): (usize, usize),
        (w, h): (f32, f32),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        // In steps, so that a resized window does not draw all anew.
        let across = (w * window.scale_factor()).ceil() as usize;
        let key = Key {
            id: entry.id.clone(),
            set,
            at,
            across,
        };
        let image = self.pictures.get(&key).cloned().flatten();
        let missing = image.is_none();
        let draft = missing && matches!(entry.source, Source::Draft(_));
        let old = draft.then(|| self.before.get(&(at, across)).cloned());
        let image = image.or(old.flatten());
        let (name, color) = sign(entry.kind);
        let this = cx.entity().downgrade();
        let ask = missing.then(|| {
            canvas(
                move |bounds, window, cx| {
                    if bounds.intersects(&window.content_mask().bounds) {
                        let _ = this.update(cx, |this, cx| {
                            this.picture(key, cx);
                        });
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_full()
        });
        div()
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w(px(w))
            .h(px(h))
            .overflow_hidden()
            .bg(rgb(theme::PANEL))
            .children(image.map(|i| img(i).max_w_full().max_h_full()))
            .when(missing && !draft, |d| {
                let size = (h * 0.34).min(44.);
                d.child(icon(name, size, color).opacity(0.7))
            })
            .children(ask)
    }

    fn card(
        &self,
        i: usize,
        entry: &Entry,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (_, color) = sign(entry.kind);
        let id = entry.id.clone();
        let on = i == self.at && self.focus.is_focused(window);
        let note = match entry.about.description.as_str() {
            "" => "No description yet.".to_owned(),
            text => text.to_owned(),
        };
        div()
            .id(("template", i))
            .named(entry.about.name.clone())
            .flex()
            .flex_col()
            .w(px(CARD.0 + 2.))
            .rounded_lg()
            .overflow_hidden()
            .border_1()
            .border_color(rgb(if on { theme::FOCUS } else { theme::BORDER }))
            .when(on, |d| d.shadow_md())
            .bg(rgb(theme::SURFACE))
            .cursor_pointer()
            .hover(move |s| s.border_color(rgb(color)).shadow_md())
            .child(self.thumb(entry, (0, 0), CARD, window, cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .px_3()
                    .py_2()
                    .border_t_1()
                    .border_color(rgb(theme::BORDER))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(icon(sign(entry.kind).0, 14., color))
                            .child(
                                heading(entry.about.name.clone())
                                    .flex_1()
                                    .min_w_0()
                                    .truncate(),
                            ),
                    )
                    .child(
                        muted(note)
                            .line_height(px(17.))
                            .h(px(34.))
                            .line_clamp(2)
                            .text_ellipsis(),
                    ),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.at = i;
                this.choose(id.clone(), window, cx);
            }))
    }

    fn chip(&self, name: &'static str, to: Filter, cx: &mut Context<Self>) -> Stateful<Div> {
        let on = self.filter == to;
        div()
            .id(name)
            .named_as(gpui::Role::Tab, name)
            .px_3()
            .py_1()
            .rounded_full()
            .border_1()
            .cursor_pointer()
            .border_color(rgb(if on { theme::FOCUS } else { theme::BORDER }))
            .bg(rgb(if on { theme::SELECTED } else { theme::SURFACE }))
            .hover(|s| s.border_color(rgb(theme::FOCUS)))
            .child(name)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.filter = to;
                this.at = 0;
                cx.notify();
            }))
    }

    pub(super) fn bar(&self, title: SharedString, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .px(px(SIDE - 8.))
            .py_3()
            .border_b_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::SURFACE))
            .child(
                icon_button("templates-back", "arrow-left").on_click(cx.listener(
                    |this, _, window, cx| {
                        if this.creator.is_some() {
                            this.end_creator(cx);
                        } else if this.chosen.take().is_none() {
                            this.close(window, cx);
                        }
                        cx.notify();
                    },
                )),
            )
            .child(
                heading(title)
                    .text_size(px(20.))
                    .flex_1()
                    .min_w_0()
                    .truncate(),
            )
    }

    fn list(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let shown = self.shown(self.first(cx), cx);
        self.at = self.at.min(shown.len().saturating_sub(1));
        let read = !self.entries.is_empty();
        let mut cards = Vec::new();
        for (i, e) in shown.iter().enumerate() {
            cards.push(self.card(i, e, window, cx));
        }
        let nothing = cards.is_empty() && read;
        let own = self.filter == Filter::Own;
        let folder = self.folder.to_string_lossy().into_owned();
        let bar = self
            .bar("Templates".into(), cx)
            .child(search_field(self.search.clone()).w(px(280.)))
            .child(
                small_button("template-new", "Create a template", true)
                    .on_click(cx.listener(|this, _, window, cx| this.begin_creator(0, window, cx))),
            )
            .child(
                small_button("template-keep", "Save the open file as a template", false).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.command(TemplateCommand::Keep, cx);
                    }),
                ),
            );
        let chips = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .px(px(SIDE))
            .pt_4()
            .child(self.chip("All", Filter::All, cx))
            .child(self.chip("Presentations", Filter::Of(Kind::Presentation), cx))
            .child(self.chip("Documents", Filter::Of(Kind::Word), cx))
            .child(self.chip("Workbooks", Filter::Of(Kind::Excel), cx))
            .child(self.chip("My own", Filter::Own, cx));
        let about_own = own.then(|| {
            div()
                .flex()
                .items_center()
                .gap_3()
                .pb_4()
                .child(
                    muted(format!("Your own templates are files in {folder}"))
                        .min_w_0()
                        .truncate(),
                )
                .child(
                    small_button("template-folder", "Choose another folder", false)
                        .flex_none()
                        .on_click(
                            cx.listener(|this, _, _, cx| this.command(TemplateCommand::Folder, cx)),
                        ),
                )
        });
        let words = match own {
            true => {
                "Nothing here yet. Copy one of the templates and change it, or save an open \
                 file as a template."
            }
            false => "No template has these words.",
        };
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(bar)
            .child(chips)
            .child(
                div()
                    .id("templates")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .px(px(SIDE))
                    .py_4()
                    .children(about_own)
                    .child(div().flex().flex_wrap().gap(px(GAP)).children(cards))
                    .when(nothing, |d| d.child(muted(words))),
            )
    }

    /// Four letters, background and accents of a set of colors.
    fn swatch(
        &self,
        i: usize,
        name: &str,
        colors: &Colors,
        on: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let dots = colors[4..8]
            .iter()
            .map(|c| div().size(px(12.)).rounded_full().bg(gpui::rgb(*c)));
        div()
            .id(("template-colors", i))
            .named(format!("Colors {name}"))
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .px_2()
            .py_1p5()
            .rounded_md()
            .border_2()
            .border_color(rgb(if on { theme::FOCUS } else { theme::BORDER }))
            .bg(gpui::rgb(colors[1]))
            .text_color(gpui::rgb(colors[0]))
            .cursor_pointer()
            .hover(|s| s.border_color(rgb(theme::FOCUS)))
            .child(heading("Aa"))
            .children(dots)
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(c) = &mut this.chosen {
                    c.set = i;
                }
                cx.notify();
            }))
    }

    fn closer(
        &mut self,
        chosen: Chosen,
        entry: Entry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let count = self.count(&chosen).unwrap_or(1).max(1);
        let slides = entry.kind == Kind::Presentation;
        // What is left beside the words and below the small ones.
        let view = window.viewport_size();
        let w = (f32::from(view.width) - 2. * SIDE - 340.).clamp(320., LARGE);
        let h = (w * 9. / 16.).min((f32::from(view.height) - 260.).max(180.));
        let w = (h * 16. / 9.).round();
        let page = |chosen: &Chosen, i: usize| (chosen.set, i);
        let large = self
            .thumb(&entry, page(&chosen, chosen.at), (w, h), window, cx)
            .border_1()
            .border_color(rgb(theme::BORDER))
            .shadow_md();
        let mut small = Vec::new();
        let more = if slides { count.min(40) } else { 0 };
        for i in 0..more {
            let on = i == chosen.at;
            let thumb = self.thumb(&entry, page(&chosen, i), SMALL, window, cx);
            small.push(
                div()
                    .id(("template-slide", i))
                    .named(format!("Slide {}", i + 1))
                    .flex_none()
                    .border_2()
                    .border_color(rgb(if on { theme::FOCUS } else { theme::BORDER }))
                    .cursor_pointer()
                    .child(thumb)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(c) = &mut this.chosen {
                            c.at = i;
                        }
                        cx.notify();
                    })),
            );
        }
        let step = |id, name, by: isize, cx: &mut Context<Self>| {
            icon_button(id, name).on_click(cx.listener(move |this, _, _, cx| this.step(by, cx)))
        };
        let steps = slides.then(|| {
            div()
                .flex()
                .items_center()
                .justify_center()
                .gap_3()
                .child(step("slide-before", "chevron-left", -1, cx))
                .child(muted(format!("Slide {} of {count}", chosen.at + 1)))
                .child(step("slide-after", "chevron-right", 1, cx))
        });
        let mut sets = Vec::new();
        for (i, (name, colors)) in entry.sets.iter().enumerate() {
            sets.push(self.swatch(i, name, colors, i == chosen.set, cx));
        }
        let color_name = entry.sets.get(chosen.set).map(|s| s.0.clone());
        let tags = entry.about.good_for.iter().map(|t| {
            div()
                .px_2()
                .py_0p5()
                .rounded_full()
                .bg(rgb(theme::HOVER))
                .text_size(px(12.))
                .child(t.clone())
        });
        let about = &entry.about;
        let words = div()
            .id("template-words")
            .flex()
            .flex_col()
            .flex_none()
            .w(px(300.))
            .h_full()
            .overflow_y_scroll()
            .gap_4()
            .child(heading(about.name.clone()).text_size(px(20.)))
            .child(match about.description.as_str() {
                "" => muted("This template does not say what it is for."),
                text => div().child(text.to_owned()),
            })
            .child(div().flex().flex_wrap().gap_1p5().children(tags))
            .when(!sets.is_empty(), |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(muted(format!("Colors: {}", color_name.unwrap_or_default())))
                        .child(div().flex().flex_wrap().gap_2().children(sets)),
                )
            })
            .child(self.create_button(cx))
            .child(self.other_buttons(&entry, cx));
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(self.bar("Templates".into(), cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .gap_8()
                    .px(px(SIDE))
                    .py_5()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .w(px(w + 2.))
                            .flex_none()
                            .child(large)
                            .children(steps)
                            .child(
                                div()
                                    .id("template-slides")
                                    .flex()
                                    .gap_2()
                                    .pb_2()
                                    .overflow_x_scroll()
                                    .children(small),
                            ),
                    )
                    .child(words),
            )
    }

    fn create_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        div()
            .id("template-create")
            .named("Create")
            .flex()
            .items_center()
            .justify_center()
            .py_2()
            .rounded_md()
            .cursor_pointer()
            .bg(rgb(theme::FOCUS))
            .text_color(rgb(theme::ON_FOCUS))
            .text_size(px(15.))
            .hover(|s| s.opacity(0.9))
            .child("Create")
            .on_click(cx.listener(|this, _, _, cx| this.create(cx)))
    }

    fn other_buttons(&self, entry: &Entry, cx: &mut Context<Self>) -> Div {
        let copy = small_button("template-copy", "Copy to my own", false)
            .on_click(cx.listener(|this, _, window, cx| this.copy(window, cx)));
        let row = div().flex().flex_wrap().gap_2().child(copy);
        let Some(path) = entry.path().map(PathBuf::from) else {
            let design = ours::all().iter().position(|o| o.id() == entry.id);
            return row.children(design.map(|base| {
                small_button("template-change", "Make my own of it", false).on_click(
                    cx.listener(move |this, _, window, cx| this.begin_creator(base, window, cx)),
                )
            }));
        };
        let edit =
            small_button("template-edit", "Change it", false).on_click(cx.listener(
                move |this, _, _, cx| this.command(TemplateCommand::Edit(path.clone()), cx),
            ));
        row.child(edit)
            .child(
                small_button("template-about", "Name and description", false)
                    .on_click(cx.listener(|this, _, window, cx| this.rename(window, cx))),
            )
            .child(
                small_button("template-delete", "Delete", false)
                    .on_click(cx.listener(|this, _, window, cx| this.delete(window, cx))),
            )
    }

    // ---- What the buttons do ----

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let count = self.chosen.as_ref().and_then(|c| self.count(c));
        if let (Some(c), Some(n)) = (&mut self.chosen, count) {
            c.at = c.at.saturating_add_signed(by).min(n.saturating_sub(1));
            cx.notify();
        }
    }

    fn create(&mut self, cx: &mut Context<Self>) {
        if let Some(c) = self.chosen.take() {
            let id = c.id.0;
            self.command(TemplateCommand::Use { id, set: c.set }, cx);
        }
    }

    fn chosen_entry(&self) -> Option<(Entry, usize)> {
        let c = self.chosen.as_ref()?;
        Some((self.entry(&c.id)?.clone(), c.set))
    }

    /// Does this away from the window, reads the folder again and tells what
    /// went wrong.
    pub(super) fn work(
        &mut self,
        what: &'static str,
        work: impl FnOnce() -> Result<(), String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            let done = cx.background_executor().spawn(async move { work() }).await;
            let _ = this.update(cx, |this, cx| {
                if let Err(why) = done {
                    let notice = format!("{what} {why}");
                    let _ = this
                        .shell
                        .update(cx, |s, cx| s.set_notice(Some(notice.into()), cx));
                }
                this.reload(cx);
            });
        })
        .detach();
    }

    fn copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((entry, set)) = self.chosen_entry() else {
            return;
        };
        let folder = self.folder.clone();
        let mut about = entry.about.clone();
        about.name = format!("{} (copy)", about.name);
        let this = cx.entity().downgrade();
        ask_about("Copy the Template", about, window, cx, move |about, cx| {
            let (folder, entry) = (folder.clone(), entry.clone());
            let _ = this.update(cx, |this, cx| {
                this.chosen = None;
                this.filter = Filter::Own;
                let copy = move || shelf::copied(&folder, &entry, set, &about).map(drop);
                this.work("The template was not copied.", copy, cx);
            });
        });
    }

    fn rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((entry, _)) = self.chosen_entry() else {
            return;
        };
        let Some(path) = entry.path().map(PathBuf::from) else {
            return;
        };
        let this = cx.entity().downgrade();
        let title = "Name and Description";
        ask_about(title, entry.about.clone(), window, cx, move |about, cx| {
            let path = path.clone();
            let _ = this.update(cx, |this, cx| {
                this.chosen = None;
                let tell = move || shelf::tell(&path, &about).map(drop);
                this.work("The template was not changed.", tell, cx);
            });
        });
    }

    fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((entry, _)) = self.chosen_entry() else {
            return;
        };
        let Some(path) = entry.path().map(PathBuf::from) else {
            return;
        };
        let this = cx.entity().downgrade();
        let dialog = Dialog::new("Delete the Template")
            .rows([
                Row::note(format!(
                    "Delete \u{201c}{}\u{201d}? Its file is deleted for good.",
                    entry.about.name
                )),
                Row::note("What you made from it stays as it is."),
            ])
            .confirm("Delete")
            .on_ok(move |_, _, cx| {
                let path = path.clone();
                let _ = this.update(cx, |this, cx| {
                    this.chosen = None;
                    let delete = move || std::fs::remove_file(&path).map_err(|e| e.to_string());
                    this.work("The template was not deleted.", delete, cx);
                });
                Ok(())
            });
        window.defer(cx, move |window, cx| {
            dialog.open(window, cx);
        });
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keys = &event.keystroke;
        if keys.modifiers.control || keys.modifiers.alt || keys.modifiers.platform {
            return;
        }
        let looks = self.chosen.is_some();
        let searching = self.search.focus_handle(cx).is_focused(window);
        let first = self.first(cx);
        let room = f32::from(window.viewport_size().width) - 2. * SIDE + GAP;
        let cols = ((room / (CARD.0 + 2. + GAP)) as isize).max(1);
        if self.creator.is_some() {
            // Letters go to the field for a color.
            if !self.focus.is_focused(window) && keys.key != "escape" {
                return;
            }
            match keys.key.as_str() {
                "escape" => self.end_creator(cx),
                "left" | "up" => self.creator_step(-1, cx),
                "right" | "down" => self.creator_step(1, cx),
                _ => return,
            }
            return cx.stop_propagation();
        }
        match keys.key.as_str() {
            "escape" if looks => self.chosen = None,
            "escape" => return self.close(window, cx),
            "left" | "up" if looks => return self.step(-1, cx),
            "right" | "down" if looks => return self.step(1, cx),
            "enter" if looks => return self.create(cx),
            "enter" => self.enter(window, cx),
            key @ ("left" | "right" | "up" | "down") if !searching => {
                let by = match key {
                    "left" => -1,
                    "right" => 1,
                    "up" if (self.at as isize) < cols => {
                        window.focus(&self.search.focus_handle(cx), cx);
                        0
                    }
                    "up" => -cols,
                    _ => cols,
                };
                let last = self.shown(first, cx).len().saturating_sub(1);
                self.at = self.at.saturating_add_signed(by).min(last);
                // The row the keyboard is on stays in view.
                let row = (self.at as isize / cols) as f32;
                let high = CARD.1 + 84. + GAP;
                let view = f32::from(self.scroll.bounds().size.height);
                let now = -f32::from(self.scroll.offset().y);
                let (top, bottom) = (row * high, (row + 1.) * high);
                let to = now.min(top).max(bottom - view.max(high));
                self.scroll.set_offset(gpui::point(px(0.), px(-to.max(0.))));
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }
}

/// Asks what a template is called and what it is for.
pub(crate) fn ask_about(
    title: &'static str,
    about: About,
    window: &mut Window,
    cx: &mut App,
    done: impl Fn(About, &mut App) + 'static,
) {
    let language = about.language.clone();
    let dialog = Dialog::new(title)
        .rows([
            Row::new("Name", Input::text("name", about.name)),
            Row::new(
                "What it is for",
                Input::text("description", about.description)
                    .lines(4)
                    .hint("For whom, and for what occasion? One or two sentences."),
            ),
            Row::new(
                "Good for",
                Input::text("uses", about.good_for.join("; ")).hint("wedding; invitation"),
            ),
            Row::new(
                "How it looks",
                Input::text("look", about.look).hint("calm, dark green, serif"),
            ),
            Row::note("The search and the assistant find a template by these words. All but the name may stay empty."),
        ])
        .on_ok(move |form, _, cx| {
            if form.text("name").trim().is_empty() {
                return Err("The template needs a name.".into());
            }
            let uses = form.text("uses").split([';', ',']).map(str::to_owned);
            let about = About {
                name: form.text("name").to_owned(),
                description: form.text("description").to_owned(),
                good_for: uses.collect(),
                language: language.clone(),
                look: form.text("look").to_owned(),
            };
            done(about.tidy(), cx);
            Ok(())
        });
    // The dialog asks for the window's layer, which may be drawing now.
    window.defer(cx, move |window, cx| {
        dialog.open(window, cx);
    });
}

impl Render for Gallery {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.need(cx);
        let chosen = self.chosen.clone();
        let entry = chosen.as_ref().and_then(|c| self.entry(&c.id)).cloned();
        let page: AnyElement = match (chosen, entry) {
            _ if self.creator.is_some() => self.creator_page(window, cx),
            (Some(c), Some(e)) => self.closer(c, e, window, cx).into_any_element(),
            _ => self.list(window, cx).into_any_element(),
        };
        div()
            .track_focus(&self.focus)
            .key_context("Templates")
            .on_key_down(cx.listener(Self::on_key))
            .size_full()
            .bg(rgb(theme::PANEL))
            .text_color(rgb(theme::TEXT))
            .text_size(px(13.))
            .child(page)
    }
}
