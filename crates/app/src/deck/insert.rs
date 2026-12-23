//! Dialogs of the Insert tab: Header & Footer and Date & Time.

use ed_model::slides::{Clock, DateField, FooterDate, Footers, SlideField, slide_char};
use ed_shapes::EndKind;
use ed_slides::{NewShape, headers};
use ed_ui::actions::InsertCommand;
use ed_ui::prompt::Prompt;
use ed_ui::theme;
use gpui::{
    AnyElement, Context, Div, ElementId, Entity, Focusable, KeyBinding, MouseButton, Stateful,
    Window, actions, div, prelude::*, px as gpx, rgb,
};

use super::SlidesView;
use super::bar::button;

const DIALOG: &str = "SlideDialog";

actions!(slide_dialog, [DialogOk, DialogClose, DialogNext]);

pub fn key_bindings() -> Vec<KeyBinding> {
    let mut v = Vec::new();
    // More telling than the box's own keys, for when the caret is in one.
    for c in ["SlideDialog", "SlideDialog > Prompt"] {
        v.push(KeyBinding::new("enter", DialogOk, Some(c)));
        v.push(KeyBinding::new("escape", DialogClose, Some(c)));
        v.push(KeyBinding::new("tab", DialogNext, Some(c)));
        v.push(KeyBinding::new("shift-tab", DialogNext, Some(c)));
    }
    v
}

/// What the Insert tab keeps.
#[derive(Default)]
pub struct Insert {
    dialog: Option<Dialog>,
    /// The language of the dates chosen last.
    nepali: bool,
}

enum Dialog {
    Headers(Headers),
    Date(DatePick),
}

struct DatePick {
    format: u8,
    nepali: bool,
    /// A field that follows the clock, not just its text now.
    updating: bool,
}

impl DatePick {
    fn field(&self) -> DateField {
        DateField::new(self.format, self.nepali)
    }
}

struct Headers {
    date: bool,
    pick: DatePick,
    fixed: Entity<Prompt>,
    number: bool,
    footer: bool,
    text: Entity<Prompt>,
    not_title: bool,
    /// Whether the slide's layout shows a date, a footer and a number.
    places: [bool; 3],
}

/// A round button of a group of which one is chosen, or a box to tick.
fn tick(id: &'static str, label: &'static str, on: bool, round: bool) -> Stateful<Div> {
    let mark = div()
        .size(gpx(14.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .border_1()
        .border_color(rgb(if on { theme::FOCUS } else { theme::MUTED }))
        .map(|d| {
            if round {
                d.rounded_full()
            } else {
                d.rounded_sm()
            }
        })
        .when(on, |d| {
            let dot = div().size(gpx(8.)).bg(rgb(theme::FOCUS));
            d.child(if round {
                dot.rounded_full()
            } else {
                dot.rounded_sm()
            })
        });
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_2()
        .py_0p5()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
        .child(mark)
        .child(label)
}

/// A one-line text box.
fn field(prompt: &Entity<Prompt>) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .px_2()
        .py_1()
        .border_1()
        .border_color(rgb(theme::BORDER))
        .bg(rgb(theme::SURFACE))
        .child(prompt.clone())
}

fn main_button(id: impl Into<ElementId>, label: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .px_2()
        .py_0p5()
        .rounded_sm()
        .border_1()
        .border_color(rgb(theme::FOCUS))
        .bg(rgb(theme::FOCUS))
        .text_color(rgb(theme::ON_FOCUS))
        .cursor_pointer()
        .hover(|s| s.opacity(0.9))
        .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
        .child(label)
}

fn today() -> Clock {
    headers::now().unwrap_or_else(|| Clock::from_unix(0))
}

impl SlidesView {
    pub(super) fn insert_command(
        &mut self,
        command: InsertCommand,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            InsertCommand::SlideNumber if self.editing() => {
                let r = self.editor.insert_field(SlideField::Number).map(|_| ());
                self.report(r, w, cx);
            }
            InsertCommand::DateTime if self.editing() => {
                let nepali = self.insert.nepali;
                self.open_dialog(
                    Dialog::Date(DatePick {
                        format: 1,
                        nepali,
                        updating: true,
                    }),
                    w,
                    cx,
                );
            }
            InsertCommand::Action => self.ask_action(w, cx),
            InsertCommand::Fancy(i) => self.fancy(i, w, cx),
            InsertCommand::Bend(form) => {
                let r = self.editor.set_warp(form);
                self.report(r, w, cx);
            }
            InsertCommand::LetterLine(rgb) => {
                let r = self.letter_line(rgb);
                self.report(r, w, cx);
            }
            InsertCommand::LetterShadow(on) => {
                let r = self.letter_shadow(on);
                self.report(r, w, cx);
            }
            InsertCommand::Diagram(kind) => {
                let r = self.editor.insert_diagram(kind).map(|_| ());
                self.open_object_tab();
                self.report(r, w, cx);
                self.show_diagram(true, w, cx);
            }
            InsertCommand::TextToDiagram(kind) => {
                let r = self.editor.text_to_diagram(kind).map(|_| ());
                self.report(r, w, cx);
                self.show_diagram(false, w, cx);
            }
            InsertCommand::DiagramList => {
                if ed_ui::pane::is_shown(super::diagram::PANE, w, cx) {
                    ed_ui::pane::hide(super::diagram::PANE, w, cx);
                } else {
                    self.show_diagram(false, w, cx);
                }
            }
            InsertCommand::Symbol(text) => {
                let r = self.editor.paste_text(&text, None);
                self.report(r, w, cx);
            }
            InsertCommand::Shape(p) => {
                let (preset, arrows) = (p.preset, p.arrows);
                self.draw_next(NewShape::Form { preset, arrows }, cx);
            }
            InsertCommand::Icon(name) => self.draw_next(NewShape::Icon(name), cx),
            InsertCommand::ChangeShape(preset) => {
                let r = self.editor.change_form(preset);
                self.report(r, w, cx);
            }
            InsertCommand::Arrows(on) => {
                let kind = |on| if on { EndKind::Triangle } else { EndKind::None };
                let r = self
                    .editor
                    .set_line_ends(Some(kind(on[0])), Some(kind(on[1])));
                self.report(r, w, cx);
            }
            _ => self.open_headers(w, cx),
        }
    }

    fn open_dialog(&mut self, d: Dialog, w: &mut Window, cx: &mut Context<Self>) {
        self.insert.dialog = Some(d);
        w.focus(&self.dialog_focus, cx);
        cx.notify();
    }

    fn open_headers(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(slide) = self.editor.current_slide() else {
            return;
        };
        let now = self.editor.footers();
        let (pick, fixed) = match &now.date {
            Some(FooterDate::Updating(d)) => ((d.format(), d.nepali, true), String::new()),
            Some(FooterDate::Fixed(t)) => ((1, false, false), t.clone()),
            None => ((1, self.insert.nepali, true), String::new()),
        };
        let one_line = |text: &str| text.replace('\n', " ");
        let prompt = |hint: &'static str, text: String, cx: &mut Context<Self>| {
            cx.new(|cx| {
                let mut p = Prompt::search(hint, cx);
                p.set_text(&text, cx);
                p
            })
        };
        let pres = self.editor.presentation();
        let (places, not_title) = (pres.footer_places(slide), pres.no_title_footers);
        let footer = now.footer.clone().unwrap_or_default();
        let headers = Headers {
            date: now.date.is_some(),
            pick: DatePick {
                format: pick.0,
                nepali: pick.1,
                updating: pick.2,
            },
            fixed: prompt("Date as text", one_line(&fixed), cx),
            number: now.number,
            footer: now.footer.is_some(),
            text: prompt("Footer text", one_line(&footer), cx),
            not_title,
            places,
        };
        self.open_dialog(Dialog::Headers(headers), w, cx);
    }

    fn close_dialog(&mut self, _: &DialogClose, w: &mut Window, cx: &mut Context<Self>) {
        self.insert.dialog = None;
        w.focus(&self.focus, cx);
        cx.notify();
    }

    /// Tab goes to the next text box of the dialog.
    fn next_box(&mut self, _: &DialogNext, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(Dialog::Headers(h)) = &self.insert.dialog {
            let (a, b) = (h.fixed.focus_handle(cx), h.text.focus_handle(cx));
            let to = if a.is_focused(w) || h.pick.updating || !h.date {
                b
            } else {
                a
            };
            w.focus(&to, cx);
        }
    }

    fn dialog_ok(&mut self, _: &DialogOk, w: &mut Window, cx: &mut Context<Self>) {
        match &self.insert.dialog {
            Some(Dialog::Headers(_)) => self.apply_headers(false, w, cx),
            Some(Dialog::Date(_)) => self.insert_date(w, cx),
            None => {}
        }
    }

    fn apply_headers(&mut self, all: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(Dialog::Headers(h)) = &self.insert.dialog else {
            return;
        };
        let typed = |p: &Entity<Prompt>| {
            let text = p.read(cx).text();
            text.chars().filter(|c| slide_char(*c)).collect::<String>()
        };
        let f = Footers {
            date: h.date.then(|| match h.pick.updating {
                true => FooterDate::Updating(h.pick.field()),
                false => FooterDate::Fixed(typed(&h.fixed)),
            }),
            number: h.number,
            footer: h.footer.then(|| typed(&h.text)),
        };
        let not_title = h.not_title;
        let r = match all {
            true => self.editor.set_all_footers(&f, not_title),
            false => self.editor.set_footers(&f),
        };
        self.close_dialog(&DialogClose, w, cx);
        self.report(r, w, cx);
    }

    fn insert_date(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(Dialog::Date(d)) = &self.insert.dialog else {
            return;
        };
        let field = d.field();
        let r = match d.updating {
            true => self
                .editor
                .insert_field(SlideField::Date(field))
                .map(|_| ()),
            false => self.editor.paste_text(&field.show(&today()), None),
        };
        self.close_dialog(&DialogClose, w, cx);
        self.report(r, w, cx);
    }

    fn pick(&mut self) -> Option<&mut DatePick> {
        match self.insert.dialog.as_mut()? {
            Dialog::Headers(h) => Some(&mut h.pick),
            Dialog::Date(d) => Some(d),
        }
    }

    /// The date formats as today shows in them, and the language.
    fn render_formats(&self, d: &DatePick, cx: &mut Context<Self>) -> Div {
        let now = today();
        let rows = (1..=DateField::COUNT).map(|i| {
            div()
                .id(("date-format", usize::from(i)))
                .px_2()
                .py_0p5()
                .cursor_pointer()
                .when(i == d.format, |x| x.bg(rgb(theme::PRESSED)))
                .hover(|s| s.bg(rgb(theme::HOVER)))
                .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                .on_click(cx.listener(move |v, _, _, cx| {
                    if let Some(p) = v.pick() {
                        p.format = i;
                    }
                    cx.notify();
                }))
                .child(DateField::new(i, d.nepali).show(&now))
        });
        let language = |id: &'static str, label: &'static str, nepali: bool| {
            button(id, label, d.nepali == nepali).on_click(cx.listener(move |v, _, _, cx| {
                if let Some(p) = v.pick() {
                    p.nepali = nepali;
                }
                v.insert.nepali = nepali;
                cx.notify();
            }))
        };
        let languages = div()
            .flex()
            .gap_1()
            .child(language("date-english", "English", false))
            .child(language("date-nepali", "नेपाली", true));
        let list = div()
            .id("date-formats")
            .h(gpx(150.))
            .overflow_y_scroll()
            .border_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::SURFACE))
            .children(rows.collect::<Vec<_>>());
        div().flex().flex_col().gap_1().child(languages).child(list)
    }

    fn render_headers(&self, h: &Headers, cx: &mut Context<Self>) -> Div {
        fn set(
            cx: &mut Context<SlidesView>,
            change: impl Fn(&mut Headers) + 'static,
        ) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
            cx.listener(move |v, _, _, cx| {
                if let Some(Dialog::Headers(h)) = &mut v.insert.dialog {
                    change(h);
                }
                cx.notify();
            })
        }
        let missing = |here: bool| {
            (!here).then(|| {
                div()
                    .text_size(gpx(11.))
                    .text_color(rgb(theme::MUTED))
                    .child("This slide's layout has no place for it; other slides may.")
            })
        };
        let dates = h.date.then(|| {
            let updating = tick(
                "date-updating",
                "Update automatically",
                h.pick.updating,
                true,
            );
            let fixed = tick("date-fixed", "Fixed", !h.pick.updating, true);
            div()
                .flex()
                .flex_col()
                .gap_1()
                .pl_6()
                .child(updating.on_click(set(cx, |h| h.pick.updating = true)))
                .children(h.pick.updating.then(|| self.render_formats(&h.pick, cx)))
                .child(fixed.on_click(set(cx, |h| h.pick.updating = false)))
                .children((!h.pick.updating).then(|| field(&h.fixed)))
        });
        let row = |label: &'static str, all: bool| {
            let b = match all {
                false => main_button("headers-apply", label),
                true => button("headers-all", label, false),
            };
            b.on_click(cx.listener(move |v, _, w, cx| v.apply_headers(all, w, cx)))
        };
        let buttons = div()
            .flex()
            .justify_end()
            .gap_2()
            .pt_2()
            .child(row("Apply", false))
            .child(row("Apply to All", true))
            .child(self.cancel(cx));
        let date = tick("headers-date", "Date and time", h.date, false);
        let number = tick("headers-number", "Slide number", h.number, false);
        let footer = tick("headers-footer", "Footer", h.footer, false);
        let title = tick(
            "headers-title",
            "Don't show on title slide",
            h.not_title,
            false,
        );
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(date.on_click(set(cx, |h| h.date = !h.date)))
            .children(missing(h.places[0]))
            .children(dates)
            .child(number.on_click(set(cx, |h| h.number = !h.number)))
            .children(missing(h.places[2]))
            .child(footer.on_click(set(cx, |h| h.footer = !h.footer)))
            .children(missing(h.places[1]))
            .children(h.footer.then(|| div().pl_6().flex().child(field(&h.text))))
            .child(title.on_click(set(cx, |h| h.not_title = !h.not_title)))
            .child(buttons)
    }

    fn cancel(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        button("dialog-cancel", "Cancel", false)
            .on_click(cx.listener(|v, _, w, cx| v.close_dialog(&DialogClose, w, cx)))
    }

    fn render_date(&self, d: &DatePick, cx: &mut Context<Self>) -> Div {
        let updating = tick("date-updating", "Update automatically", d.updating, false);
        let updating = updating.on_click(cx.listener(|v, _, _, cx| {
            if let Some(p) = v.pick() {
                p.updating = !p.updating;
            }
            cx.notify();
        }));
        let insert = main_button("date-insert", "Insert")
            .on_click(cx.listener(|v, _, w, cx| v.insert_date(w, cx)));
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(self.render_formats(d, cx))
            .child(updating)
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(insert)
                    .child(self.cancel(cx)),
            )
    }

    /// The open dialog, over the slides.
    pub(super) fn render_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (title, body) = match self.insert.dialog.as_ref()? {
            Dialog::Headers(h) => ("Header & Footer", self.render_headers(h, cx)),
            Dialog::Date(d) => ("Date & Time", self.render_date(d, cx)),
        };
        let card = div()
            .key_context(DIALOG)
            .track_focus(&self.dialog_focus)
            .on_action(cx.listener(Self::dialog_ok))
            .on_action(cx.listener(Self::close_dialog))
            .on_action(cx.listener(Self::next_box))
            .occlude()
            .w(gpx(380.))
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .rounded_md()
            .border_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::PANEL))
            .shadow_lg()
            .text_size(gpx(13.))
            .text_color(rgb(theme::TEXT))
            .child(div().text_size(gpx(15.)).child(title))
            .child(body);
        let over = div().absolute().top_0().left_0().size_full().flex();
        Some(
            over.items_center()
                .justify_center()
                .occlude()
                .child(card)
                .into_any_element(),
        )
    }

    /// The next drag on the slide draws this.
    fn draw_next(&mut self, kind: NewShape, cx: &mut Context<Self>) {
        self.inserting = Some(kind);
        self.editor.select_shapes(Vec::new());
        cx.notify();
    }
}

impl Insert {
    pub fn close(&mut self) {
        self.dialog = None;
    }
}

/// Seconds the local time is ahead of UTC, from the time at `unix_ms`.
fn offset(unix_ms: i64) -> Option<i32> {
    let local = ed_store::local_time(unix_ms)?;
    let utc = Clock::from_unix(unix_ms.div_euclid(1000));
    let (h, m) = local.time.split_once(':')?;
    let local_minutes: i32 = h.parse::<i32>().ok()? * 60 + m.parse::<i32>().ok()?;
    let utc_minutes = i32::from(utc.hour) * 60 + i32::from(utc.minute);
    let utc_date = format!("{:04}-{:02}-{:02}", utc.year, utc.month, utc.day);
    let day = match local.date.as_str().cmp(utc_date.as_str()) {
        std::cmp::Ordering::Less => -1440,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1440,
    };
    Some((day + local_minutes - utc_minutes) * 60)
}

/// Tells the slides the local time, for the dates on them.
pub(super) fn set_clock() {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let now = now.ok().and_then(|d| i64::try_from(d.as_millis()).ok());
    if let Some(ahead) = now.and_then(offset) {
        headers::set_local_offset(ahead);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_offset_leads_to_the_local_time() {
        // Around midnight in every time zone there is.
        for hour in 0..24 {
            let ms = 1_797_940_800_000 + hour * 3_600_000 + 1_234_000;
            let local = ed_store::local_time(ms).unwrap();
            let c = Clock::from_unix(ms / 1000 + i64::from(offset(ms).unwrap()));
            let date = format!("{:04}-{:02}-{:02}", c.year, c.month, c.day);
            assert_eq!(date, local.date);
            assert_eq!(format!("{:02}:{:02}", c.hour, c.minute), local.time);
        }
    }
}
