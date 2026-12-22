//! The pane of a diagram in a document: its list, its kind and its colors.
//! What is typed shows on the page at once. The one for slides is
//! [`crate::deck`]'s.

use ed_editor::rich::{DocDiagram, MOST_ENTRIES};
use ed_model::doc::clean_text;
use ed_shapes::{Diagram, DiagramGroup, Entry};
use ed_ui::actions::{Redo, Undo};
use ed_ui::controls::{check, muted};
use ed_ui::diagram_picker::Preview;
use ed_ui::pane::{self, Pane};
use ed_ui::prompt::{Indent, LEVEL, Outdent, Prompt};
use ed_ui::theme::{self, rgb};
use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, KeyBinding, Subscription, WeakEntity,
    Window, div, prelude::*, px as gpx,
};

use super::DocumentView;

const PANE: &str = "word-diagram";

pub fn key_bindings() -> Vec<KeyBinding> {
    let c = Some("WordDiagram > Prompt");
    vec![
        KeyBinding::new("tab", Indent, c),
        KeyBinding::new("shift-tab", Outdent, c),
        KeyBinding::new("ctrl-z", Undo, c),
        KeyBinding::new("ctrl-y", Redo, c),
        KeyBinding::new("ctrl-shift-z", Redo, c),
    ]
}

fn to_lines(entries: &[Entry]) -> String {
    let line = |e: &Entry| LEVEL.repeat(e.level.into()) + &e.text;
    let lines: Vec<String> = entries.iter().map(line).collect();
    lines.join("\n")
}

fn to_entries(text: &str) -> Vec<Entry> {
    let entry = |mut l: &str| {
        let mut level = 0u8;
        while let Some(rest) = l.strip_prefix(LEVEL).or(l.strip_prefix('\t')) {
            level = (level + 1).min(8);
            l = rest;
        }
        // One space more or less before a line is no level.
        Entry {
            text: clean_text(l.trim()).replace('\t', " "),
            level,
        }
    };
    text.split('\n').take(MOST_ENTRIES).map(entry).collect()
}

struct DiagramPane {
    view: WeakEntity<DocumentView>,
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
    fn new(view: &Entity<DocumentView>, cx: &mut Context<Self>) -> Self {
        let text = cx.new(|cx| Prompt::new("Type a list, a line for each part", cx).keeps_levels());
        let _watch = [
            cx.observe(&text, |this: &mut Self, _, cx| this.typed(cx)),
            cx.observe(view, |this, _, cx| this.sync(cx)),
        ];
        let mut this = Self {
            view: view.downgrade(),
            text,
            form: Vec::new(),
            pictures: Vec::new(),
            _watch,
        };
        this.sync(cx);
        this
    }

    fn list(&self, cx: &App) -> Option<DocDiagram> {
        self.view.upgrade()?.read(cx).word()?.diagram()
    }

    /// Shows the list of the diagram selected now: another one, or changed
    /// by an undo or on the page.
    fn sync(&mut self, cx: &mut Context<Self>) {
        if let Some(list) = self.list(cx) {
            if to_entries(self.text.read(cx).text()) != list.entries {
                let text = to_lines(&list.entries);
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

    fn change(&self, typing: bool, cx: &mut Context<Self>, f: impl FnOnce(&mut DocDiagram)) {
        let Some(view) = self.view.upgrade() else {
            return;
        };
        view.update(cx, |v, cx| {
            let Some(e) = v.word_mut() else {
                return;
            };
            let Some(old) = e.diagram() else {
                return;
            };
            let mut list = old.clone();
            f(&mut list);
            if list != old {
                e.set_diagram(&list, typing);
                cx.notify();
            }
        });
    }
}

impl Render for DiagramPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = div().size_full().flex().flex_col().gap_3().px_3().pb_3();
        let body = body.text_size(gpx(13.)).text_color(rgb(theme::TEXT));
        let Some(list) = self.list(cx) else {
            // Keys go on to the page when the list goes away, as by an undo.
            if self.text.focus_handle(cx).is_focused(window) {
                let page = self.view.upgrade().map(|v| v.focus_handle(cx));
                window.defer(cx, move |w, cx| {
                    if let Some(page) = page {
                        w.focus(&page, cx);
                    }
                });
            }
            return body
                .id("word-diagram-pane")
                .child(muted("Select a diagram to change its list."));
        };
        let undo = cx.listener(|this, a: &Undo, w, cx| {
            let _ = this.view.update(cx, |v, cx| v.undo(a, w, cx));
        });
        let redo = cx.listener(|this, a: &Redo, w, cx| {
            let _ = this.view.update(cx, |v, cx| v.redo(a, w, cx));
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
            let tiles = div()
                .flex()
                .flex_wrap()
                .gap_1()
                .children(tiles.collect::<Vec<_>>());
            let group = div().flex().flex_col().gap_1();
            groups.push(group.child(muted(g.label())).child(tiles));
        }
        let colors = check("word-diagram-colors", "Many colors", list.many_colors);
        let colors =
            colors.on_click(cx.listener(|this, _, _, cx| {
                this.change(false, cx, |l| l.many_colors = !l.many_colors)
            }));
        let text = div()
            .key_context("WordDiagram")
            .on_action(undo)
            .on_action(redo)
            .flex_none()
            .p_2()
            .rounded_sm()
            .border_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::SURFACE))
            .child(self.text.clone());
        body.id("word-diagram-pane")
            .overflow_y_scroll()
            .child(text)
            .child(muted(
                "Tab moves a line below the one before, Shift+Tab back.",
            ))
            .child(colors)
            .children(groups)
    }
}

impl DocumentView {
    /// The pane shows and goes.
    pub(super) fn toggle_diagram(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        match pane::is_shown(PANE, w, cx) {
            true => {
                pane::hide(PANE, w, cx);
                w.focus(&self.focus_handle(cx), cx);
            }
            false => self.show_diagram(false, w, cx),
        }
    }

    /// Opens the pane; `fresh` is a new diagram, whose text the first letter
    /// typed replaces.
    pub(super) fn show_diagram(&mut self, fresh: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.word().is_none_or(|e| e.diagram().is_none()) {
            return;
        }
        let this = cx.entity();
        // The pane reads the document, which is being changed here.
        w.defer(cx, move |w, cx| {
            let view = cx.new(|cx| DiagramPane::new(&this, cx));
            let text = view.read(cx).text.clone();
            let page = this.focus_handle(cx);
            let pane = Pane::new(PANE, "Diagram", "network", view, cx);
            pane::show(pane.on_close(move |w, cx| w.focus(&page, cx)), w, cx);
            if fresh {
                text.update(cx, |t, cx| t.select_all(cx));
            }
            pane::focus(PANE, w, cx);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_with_spaces_or_tabs_have_levels() {
        let list = to_entries("One\n    Two\n\t\tThree\n  Four\n        पाँच");
        let levels: Vec<u8> = list.iter().map(|e| e.level).collect();
        assert_eq!(levels, [0, 1, 2, 0, 2]);
        assert_eq!(list[4].text, "पाँच");
        assert_eq!(list[3].text, "Four");
        assert_eq!(to_entries(&to_lines(&list)), list);
    }
}
