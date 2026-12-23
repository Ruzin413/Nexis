//! What makes the workbook hard to use for some people, beside the sheet,
//! each with a button that mends it.

use std::collections::HashMap;
use std::time::Duration;

use ed_grid::{AccessFinding, AccessKind, SheetView};
use ed_ui::controls::{field, muted, small_button};
use ed_ui::pane::{self, Pane};
use ed_ui::prompt::{Prompt, Submitted};
use ed_ui::theme::{self, rgb};
use gpui::{
    App, Context, Div, Entity, EntityId, FocusHandle, Focusable, FontWeight, Global, MouseButton,
    Stateful, Subscription, WeakEntity, Window, div, prelude::*, px,
};

use super::review::grouped;

const ID: &str = "sheet-accessibility";
/// So many of a kind are listed; the others follow when these are mended.
const LISTED: usize = 40;
const PAUSE: Duration = Duration::from_millis(500);

const KINDS: [AccessKind; 7] = [
    AccessKind::NoDescription,
    AccessKind::NoHeaderRow,
    AccessKind::HardToRead,
    AccessKind::OnlyRed,
    AccessKind::MergedCells,
    AccessKind::SheetName,
    AccessKind::LinkText,
];

/// The name of a kind, why it matters, and what its button says.
fn words(kind: AccessKind) -> [&'static str; 3] {
    match kind {
        AccessKind::NoDescription => [
            "Objects without a description",
            "People who cannot see a picture or chart hear its description instead.",
            "Add description",
        ],
        AccessKind::NoHeaderRow => [
            "Tables without a header row",
            "With a header row, people hear which column a value belongs to.",
            "Show the header row",
        ],
        AccessKind::HardToRead => [
            "Text that is hard to see",
            "The color of the text is too close to the one behind it.",
            "Use a clearer color",
        ],
        AccessKind::OnlyRed => [
            "Negative numbers that are only red",
            "Who does not see red takes them for positive ones.",
            "Add a minus sign",
        ],
        AccessKind::MergedCells => [
            "Merged cells",
            "Moving through merged cells with the keyboard is hard to follow.",
            "Unmerge",
        ],
        AccessKind::SheetName => [
            "Sheets without a name of their own",
            "A name says what is in the sheet before one opens it.",
            "Rename",
        ],
        AccessKind::LinkText => [
            "Links that do not say where they go",
            "Hearing a long address read aloud helps nobody.",
            "Change the text",
        ],
    }
}

/// What the user has to write for it, if anything.
fn asks(kind: AccessKind) -> Option<&'static str> {
    match kind {
        AccessKind::NoDescription => Some("What does it show?"),
        AccessKind::SheetName => Some("What is in the sheet?"),
        AccessKind::LinkText => Some("Where does it go?"),
        _ => None,
    }
}

struct Asked {
    finding: AccessFinding,
    prompt: Entity<Prompt>,
    _sent: Subscription,
}

pub(super) struct AccessPane {
    sheet: Entity<SheetView>,
    focus: FocusHandle,
    found: Vec<AccessFinding>,
    /// The version of the workbook the list was made of.
    made: Option<u64>,
    waiting: bool,
    chosen: Option<AccessFinding>,
    asked: Option<Asked>,
    _watch: Subscription,
}

/// The open pane of each spreadsheet.
#[derive(Default)]
struct Open(HashMap<EntityId, WeakEntity<AccessPane>>);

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
        let view = cx.new(|cx| AccessPane::new(sheet.clone(), cx));
        cx.default_global::<Open>().0.insert(id, view.downgrade());
        let own = sheet.downgrade();
        let pane = Pane::new(ID, "Accessibility", "accessibility", view, cx);
        let pane = pane.on_close(move |_, cx| {
            // The button in the ribbon is no longer pressed.
            let _ = own.update(cx, |_, cx| cx.notify());
        });
        pane::show(pane, window, cx);
    }
    sheet.update(cx, |_, cx| cx.notify());
}

impl AccessPane {
    fn new(sheet: Entity<SheetView>, cx: &mut Context<Self>) -> Self {
        let watch = cx.observe(&sheet, |_, _, cx| cx.notify());
        AccessPane {
            sheet,
            focus: cx.focus_handle(),
            found: Vec::new(),
            made: None,
            waiting: false,
            chosen: None,
            asked: None,
            _watch: watch,
        }
    }

    /// Searches again when the workbook changed, after a pause unless `now`.
    fn refresh(&mut self, now: bool, cx: &mut Context<Self>) {
        let book = self.sheet.read(cx).book();
        let state = Some(book.version());
        if self.made == state {
            return;
        }
        if self.made.is_some() && !now {
            if !std::mem::replace(&mut self.waiting, true) {
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(PAUSE).await;
                    let _ = this.update(cx, |pane, cx| {
                        pane.waiting = false;
                        pane.refresh(true, cx);
                        cx.notify();
                    });
                })
                .detach();
            }
            return;
        }
        self.found = book.access_findings();
        self.made = state;
    }

    fn go_to(&mut self, f: &AccessFinding, w: &mut Window, cx: &mut Context<Self>) {
        self.chosen = Some(f.clone());
        self.sheet.update(cx, |v, cx| v.go_to_finding(f, cx));
        window_focus(&self.sheet, w, cx);
        cx.notify();
    }

    fn mend(&mut self, f: &AccessFinding, w: &mut Window, cx: &mut Context<Self>) {
        self.go_to(f, w, cx);
        let Some(hint) = asks(f.kind) else {
            return self.fix(f, "", w, cx);
        };
        let prompt = cx.new(|cx| Prompt::new(hint, cx));
        let sent = cx.subscribe_in(&prompt, w, |pane, _, s: &Submitted, w, cx| {
            if !s.0.trim().is_empty()
                && let Some(asked) = pane.asked.take()
            {
                pane.fix(&asked.finding, &s.0, w, cx);
            }
        });
        w.focus(&prompt.focus_handle(cx), cx);
        self.asked = Some(Asked {
            finding: f.clone(),
            prompt,
            _sent: sent,
        });
    }

    fn fix(&mut self, f: &AccessFinding, text: &str, w: &mut Window, cx: &mut Context<Self>) {
        self.asked = None;
        self.sheet.update(cx, |v, cx| v.fix_finding(f, text, cx));
        window_focus(&self.sheet, w, cx);
        self.refresh(true, cx);
        cx.notify();
    }

    fn fix_all(&mut self, kind: AccessKind, cx: &mut Context<Self>) {
        self.asked = None;
        self.sheet.update(cx, |v, cx| v.fix_findings(kind, cx));
        self.refresh(true, cx);
        cx.notify();
    }

    fn render_kind(&self, kind: AccessKind, cx: &mut Context<Self>) -> Option<Div> {
        let these = self.found.iter().enumerate();
        let these: Vec<_> = these.filter(|(_, f)| f.kind == kind).collect();
        if these.is_empty() {
            return None;
        }
        let [title, why, _] = words(kind);
        let all = (asks(kind).is_none() && these.len() > 1).then(|| {
            small_button(("fix-all", kind as usize), "Mend all", false)
                .on_click(cx.listener(move |v, _, _, cx| v.fix_all(kind, cx)))
        });
        let head = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("{title} ({})", grouped(these.len()))),
            )
            .children(all);
        let more = these.len().saturating_sub(LISTED);
        let more = (more > 0).then(|| muted(format!("and {} more", grouped(more))).px_2());
        let rows = these.iter().take(LISTED);
        let rows: Vec<_> = rows.map(|(i, f)| self.render_finding(*i, f, cx)).collect();
        Some(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(head)
                .child(muted(why))
                .children(rows)
                .children(more),
        )
    }

    fn render_finding(&self, i: usize, f: &AccessFinding, cx: &mut Context<Self>) -> Stateful<Div> {
        let on = self.chosen.as_ref() == Some(f);
        let asked = self.asked.as_ref().filter(|a| a.finding == *f);
        let (go, mend) = (f.clone(), f.clone());
        let fix = asked.is_none().then(|| {
            small_button(("fix", i), words(f.kind)[2], false).on_click(cx.listener(
                move |v, _, w, cx| {
                    cx.stop_propagation();
                    v.mend(&mend, w, cx);
                },
            ))
        });
        let answer = asked.map(|a| {
            let prompt = a.prompt.clone();
            div()
                .flex()
                .items_center()
                .gap_1()
                // The box keeps the keyboard.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(field(a.prompt.clone()))
                .child(
                    small_button(("answer", i), "OK", false).on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        prompt.update(cx, |p, cx| p.submit(cx));
                    }),
                )
        });
        let book = self.sheet.read(cx).book();
        let several = book.sheet_count() > 1 && f.kind != AccessKind::SheetName;
        let sheet = book.sheet(f.sheet).filter(|_| several);
        let name = match sheet {
            Some(s) => format!("{}: {}", s.name, f.text),
            None => f.text.clone(),
        };
        div()
            .id(("finding", i))
            .flex()
            .flex_col()
            .gap_1()
            .px_2()
            .py_1()
            .rounded_md()
            .cursor_pointer()
            .map(|d| match on {
                true => d.bg(rgb(theme::SELECTED)),
                false => d.hover(|d| d.bg(rgb(theme::HOVER))),
            })
            .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
            .on_click(cx.listener(move |v, _, w, cx| v.go_to(&go, w, cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(div().flex_1().min_w_0().truncate().child(name))
                    .children(fix),
            )
            .children(answer)
    }
}

fn window_focus(sheet: &Entity<SheetView>, window: &mut Window, cx: &mut App) {
    window.focus(&sheet.focus_handle(cx), cx);
}

impl Focusable for AccessPane {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for AccessPane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh(false, cx);
        let parts: Vec<Div> = KINDS
            .into_iter()
            .filter_map(|kind| self.render_kind(kind, cx))
            .collect();
        let good = parts
            .is_empty()
            .then(|| muted("Nothing to mend. Everybody can use this workbook well."));
        div()
            .id(ID)
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .gap_4()
            .size_full()
            .p_2()
            .overflow_y_scroll()
            .text_size(px(13.))
            .text_color(rgb(theme::TEXT))
            .children(good)
            .children(parts)
    }
}
