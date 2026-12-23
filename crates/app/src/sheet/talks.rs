//! All comments of the workbook beside the sheet, to go to, answer and
//! settle them.

use std::collections::HashMap;

use ed_grid::nav::cell_name;
use ed_grid::{SheetView, TalkLine};
use ed_model::sheet::CellRef;
use ed_ui::controls::{muted, small_button};
use ed_ui::pane::{self, Pane};
use ed_ui::theme::{self, rgb};
use gpui::{
    App, Context, Div, Entity, EntityId, FocusHandle, Focusable, FontWeight, Global, MouseButton,
    Stateful, Subscription, WeakEntity, Window, div, prelude::*, px,
};

const ID: &str = "sheet-comments";
/// So many are drawn; nobody reads more at once.
const LISTED: usize = 300;

/// A comment: its sheet and cell, whether it is settled, and what was said.
type Talk = (usize, CellRef, bool, Vec<TalkLine>);

pub(super) struct TalksPane {
    sheet: Entity<SheetView>,
    focus: FocusHandle,
    all: Vec<Talk>,
    made: Option<u64>,
    /// Settled ones are left out.
    only_open: bool,
    _watch: Subscription,
}

/// The open pane of each spreadsheet.
#[derive(Default)]
struct Open(HashMap<EntityId, WeakEntity<TalksPane>>);

impl Global for Open {}

pub(super) fn is_open(sheet: EntityId, cx: &App) -> bool {
    let open = cx.try_global::<Open>();
    open.is_some_and(|o| o.0.get(&sheet).is_some_and(|p| p.upgrade().is_some()))
}

pub(super) fn toggle(sheet: &Entity<SheetView>, window: &mut Window, cx: &mut App) {
    let id = sheet.entity_id();
    if is_open(id, cx) {
        pane::hide(ID, window, cx);
    } else {
        let view = cx.new(|cx| TalksPane::new(sheet.clone(), cx));
        cx.default_global::<Open>().0.insert(id, view.downgrade());
        let own = sheet.downgrade();
        let pane = Pane::new(ID, "Comments", "message-square", view, cx);
        let pane = pane.on_close(move |_, cx| {
            // The button in the ribbon is no longer pressed.
            let _ = own.update(cx, |_, cx| cx.notify());
        });
        pane::show(pane, window, cx);
    }
    sheet.update(cx, |_, cx| cx.notify());
}

impl TalksPane {
    fn new(sheet: Entity<SheetView>, cx: &mut Context<Self>) -> Self {
        let watch = cx.observe(&sheet, |_, _, cx| cx.notify());
        TalksPane {
            sheet,
            focus: cx.focus_handle(),
            all: Vec::new(),
            made: None,
            only_open: false,
            _watch: watch,
        }
    }

    fn refresh(&mut self, cx: &App) {
        let book = self.sheet.read(cx).book();
        let version = Some(book.version());
        if self.made == version {
            return;
        }
        self.made = version;
        let shown = (0..book.sheet_count()).filter(|i| book.tab(*i).is_shown());
        let all = shown.flat_map(|i| book.talks(i).map(move |(at, r, lines)| (i, at, r, lines)));
        self.all = all.collect();
    }

    fn render_talk(&self, nth: usize, talk: &Talk, cx: &mut Context<Self>) -> Stateful<Div> {
        let (sheet, at, resolved, lines) = talk;
        let (sheet, at, resolved) = (*sheet, *at, *resolved);
        let view = self.sheet.read(cx);
        let on = view.sheet_index() == sheet && view.selection().active == at;
        let said = lines.iter().enumerate().map(|(i, line)| {
            div()
                .flex()
                .flex_col()
                .when(i > 0, |d| {
                    d.pl_2().border_l_2().border_color(rgb(theme::BORDER))
                })
                .child(muted(line.by.clone()))
                .child(line.text.clone())
        });
        let state = if resolved { ", resolved" } else { "" };
        let button = |id: &'static str, name: &'static str| small_button((id, nth), name, false);
        let answer = (!resolved).then(|| {
            button("answer", "Reply").on_click(cx.listener(move |p, _, w, cx| {
                cx.stop_propagation();
                p.sheet.update(cx, |v, cx| {
                    v.go_to_comment(sheet, at, cx);
                    v.write_comment(cx);
                });
                w.focus(&p.sheet.focus_handle(cx), cx);
            }))
        });
        let settle = if resolved { "Reopen" } else { "Resolve" };
        let settle = button("settle", settle).on_click(cx.listener(move |p, _, _, cx| {
            cx.stop_propagation();
            p.sheet
                .update(cx, |v, cx| v.resolve_comment(sheet, at, !resolved, cx));
        }));
        let delete = button("delete", "Delete").on_click(cx.listener(move |p, _, _, cx| {
            cx.stop_propagation();
            p.sheet.update(cx, |v, cx| {
                v.go_to_comment(sheet, at, cx);
                v.delete_comments(cx);
            });
        }));
        div()
            .id(("talk", nth))
            .flex()
            .flex_col()
            .gap_2()
            .p_2()
            .rounded_md()
            .border_1()
            .border_color(rgb(if on { theme::FOCUS } else { theme::BORDER }))
            .bg(rgb(theme::SURFACE))
            .when(resolved, |d| d.text_color(rgb(theme::MUTED)))
            .cursor_pointer()
            .hover(|d| d.bg(rgb(theme::HOVER)))
            .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
            .on_click(cx.listener(move |p, _, w, cx| {
                p.sheet.update(cx, |v, cx| v.go_to_comment(sheet, at, cx));
                w.focus(&p.sheet.focus_handle(cx), cx);
            }))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("{}{state}", cell_name(at))),
            )
            .children(said)
            .child(
                div()
                    .flex()
                    .gap_1()
                    .children(answer)
                    .child(settle)
                    .child(delete),
            )
    }
}

impl Focusable for TalksPane {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for TalksPane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh(cx);
        let mut rows = Vec::new();
        let mut before = None;
        let listed = self.all.iter().filter(|t| !(self.only_open && t.2));
        for (nth, talk) in listed.take(LISTED).enumerate() {
            if before.replace(talk.0) != Some(talk.0) {
                let sheet = self.sheet.read(cx).book().sheet(talk.0);
                let name = sheet.map(|s| s.name.clone()).unwrap_or_default();
                rows.push(muted(name).into_any_element());
            }
            rows.push(self.render_talk(nth, talk, cx).into_any_element());
        }
        let none = rows.is_empty().then(|| {
            muted(match self.all.is_empty() {
                true => "Nobody has written a comment yet. New Comment begins one.",
                false => "All comments are resolved.",
            })
        });
        let some_resolved = self.all.iter().any(|t| t.2).then(|| {
            let name = match self.only_open {
                true => "Show resolved ones",
                false => "Hide resolved ones",
            };
            div()
                .flex()
                .child(small_button("resolved", name, false).on_click(cx.listener(
                    |p, _, _, cx| {
                        p.only_open = !p.only_open;
                        cx.notify();
                    },
                )))
        });
        div()
            .id(ID)
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .gap_2()
            .size_full()
            .p_2()
            .overflow_y_scroll()
            .text_size(px(13.))
            .text_color(rgb(theme::TEXT))
            .children(some_resolved)
            .children(none)
            .children(rows)
    }
}
