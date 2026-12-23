//! The pane of a diagram over the cells: its list, its kind and its colors.
//! What is typed shows on the sheet at once.

use ed_grid::SheetView;
use ed_shapes::{Diagram, DiagramGroup};
use ed_slides::diagram::DiagramList;
use ed_ui::actions::{Redo, Undo};
use ed_ui::controls::{check, muted};
use ed_ui::diagram_picker::Preview;
use ed_ui::pane::{self, Pane};
use ed_ui::prompt::{Indent, Outdent, Prompt};
use ed_ui::theme::{self, rgb};
use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, KeyBinding, Subscription, WeakEntity,
    Window, div, prelude::*, px,
};

use crate::deck::diagram::{to_entries, to_lines};

const PANE: &str = "sheet-diagram";

pub(crate) fn key_bindings() -> Vec<KeyBinding> {
    let c = Some("SheetDiagram > Prompt");
    vec![
        KeyBinding::new("tab", Indent, c),
        KeyBinding::new("shift-tab", Outdent, c),
        KeyBinding::new("ctrl-z", Undo, c),
        KeyBinding::new("ctrl-y", Redo, c),
        KeyBinding::new("ctrl-shift-z", Redo, c),
    ]
}

struct DiagramPane {
    sheet: WeakEntity<SheetView>,
    text: Entity<Prompt>,
    /// The levels of the list the pictures are of.
    form: Vec<u8>,
    pictures: Vec<Preview>,
    _watch: [Subscription; 2],
}

impl Focusable for DiagramPane {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.text.focus_handle(cx)
    }
}

impl DiagramPane {
    fn new(sheet: &Entity<SheetView>, cx: &mut Context<Self>) -> Self {
        let text = cx.new(|cx| Prompt::new("Type a list, a line for each part", cx).keeps_levels());
        let _watch = [
            cx.observe(&text, |this: &mut Self, _, cx| this.typed(cx)),
            cx.observe(sheet, |this, _, cx| this.sync(cx)),
        ];
        let mut this = Self {
            sheet: sheet.downgrade(),
            text,
            form: Vec::new(),
            pictures: Vec::new(),
            _watch,
        };
        this.sync(cx);
        this
    }

    fn list(&self, cx: &App) -> Option<DiagramList> {
        self.sheet.upgrade()?.read(cx).diagram()
    }

    /// Shows the list of the diagram selected now: another one, or changed
    /// by an undo or on the sheet.
    fn sync(&mut self, cx: &mut Context<Self>) {
        if let Some(list) = self.list(cx) {
            if to_entries(self.text.read(cx).text()) != list.entries {
                let text = to_lines(&list);
                self.text.update(cx, |t, cx| t.set_text(&text, cx));
            }
            let form: Vec<u8> = list.entries.iter().map(|e| e.level).collect();
            if form != self.form {
                let kinds = Diagram::all();
                self.pictures = kinds.map(|k| Preview::new(k, &list.entries)).collect();
                self.form = form;
            }
        }
        cx.notify();
    }

    fn typed(&mut self, cx: &mut Context<Self>) {
        let entries = to_entries(self.text.read(cx).text());
        self.change(true, cx, |list| list.entries = entries);
    }

    fn change(&self, typing: bool, cx: &mut Context<Self>, f: impl FnOnce(&mut DiagramList)) {
        let Some(sheet) = self.sheet.upgrade() else {
            return;
        };
        sheet.update(cx, |s, cx| {
            let Some(old) = s.diagram() else {
                return;
            };
            let mut list = old.clone();
            f(&mut list);
            if list != old {
                s.set_diagram(&list, typing, cx);
            }
        });
    }
}

impl Render for DiagramPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = div().size_full().flex().flex_col().gap_3().px_3().pb_3();
        let body = body.text_size(px(13.)).text_color(rgb(theme::TEXT));
        let Some(list) = self.list(cx) else {
            // Keys go on to the cells when the list goes away, as by an undo.
            if self.text.focus_handle(cx).is_focused(window) {
                let cells = self.sheet.upgrade().map(|s| s.focus_handle(cx));
                window.defer(cx, move |w, cx| {
                    if let Some(cells) = cells {
                        w.focus(&cells, cx);
                    }
                });
            }
            return body
                .id("sheet-diagram-pane")
                .child(muted("Select a diagram to change its list."));
        };
        let undo = cx.listener(|this, _: &Undo, _, cx| {
            let _ = this.sheet.update(cx, |s, cx| s.undo(cx));
        });
        let redo = cx.listener(|this, _: &Redo, _, cx| {
            let _ = this.sheet.update(cx, |s, cx| s.redo(cx));
        });
        let mut groups = Vec::new();
        for g in DiagramGroup::ALL {
            let own = self.pictures.iter().filter(|p| p.kind.group() == g);
            let tiles = own.map(|p| {
                let kind = p.kind;
                p.tile(kind == list.kind).on_click(
                    cx.listener(move |this, _, _, cx| this.change(false, cx, |l| l.kind = kind)),
                )
            });
            let tiles: Vec<_> = tiles.collect();
            let tiles = div().flex().flex_wrap().gap_1().children(tiles);
            let group = div().flex().flex_col().gap_1();
            groups.push(group.child(muted(g.label())).child(tiles));
        }
        let colors = check("sheet-diagram-colors", "Many colors", list.many_colors);
        let colors =
            colors.on_click(cx.listener(|this, _, _, cx| {
                this.change(false, cx, |l| l.many_colors = !l.many_colors)
            }));
        let text = div()
            .key_context("SheetDiagram")
            .on_action(undo)
            .on_action(redo)
            .flex_none()
            .p_2()
            .rounded_sm()
            .border_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::SURFACE))
            .child(self.text.clone());
        body.id("sheet-diagram-pane")
            .overflow_y_scroll()
            .child(text)
            .child(muted(
                "Tab moves a line below the one before, Shift+Tab back.",
            ))
            .child(colors)
            .children(groups)
    }
}

/// Opens the pane, or closes it. `fresh` is a new diagram, whose text the
/// first letter typed replaces.
pub(super) fn open(sheet: &Entity<SheetView>, fresh: bool, window: &mut Window, cx: &mut App) {
    let cells = sheet.focus_handle(cx);
    if !fresh && pane::is_shown(PANE, window, cx) {
        pane::hide(PANE, window, cx);
        return window.focus(&cells, cx);
    }
    if sheet.read(cx).diagram().is_none() {
        return;
    }
    let view = cx.new(|cx| DiagramPane::new(sheet, cx));
    let text = view.read(cx).text.clone();
    let pane = Pane::new(PANE, "Diagram", "network", view, cx);
    pane::show(pane.on_close(move |w, cx| w.focus(&cells, cx)), window, cx);
    if fresh {
        text.update(cx, |t, cx| t.select_all(cx));
    }
    pane::focus(PANE, window, cx);
}
