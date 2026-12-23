//! The pane of a diagram: its list, its kind and its colors. What is typed
//! shows on the slide at once.

use ed_model::slides::slide_char;
use ed_shapes::{Diagram, DiagramGroup, Entry};
use ed_slides::diagram::DiagramList;
use ed_ui::actions::{Redo, Undo};
use ed_ui::controls::{check, muted};
use ed_ui::diagram_picker::Preview;
use ed_ui::pane::{self, Pane};
use ed_ui::prompt::{Indent, LEVEL, Outdent, Prompt};
use ed_ui::theme;
use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, KeyBinding, Subscription, WeakEntity,
    Window, div, prelude::*, px as gpx, rgb,
};

use super::SlidesView;

pub const PANE: &str = "slide-diagram";

pub fn key_bindings() -> Vec<KeyBinding> {
    let c = Some("SlideDiagram > Prompt");
    vec![
        KeyBinding::new("tab", Indent, c),
        KeyBinding::new("shift-tab", Outdent, c),
        KeyBinding::new("ctrl-z", Undo, c),
        KeyBinding::new("ctrl-y", Redo, c),
        KeyBinding::new("ctrl-shift-z", Redo, c),
    ]
}

pub(crate) fn to_lines(list: &DiagramList) -> String {
    let line = |e: &Entry| LEVEL.repeat(e.level.into()) + &e.text;
    let lines: Vec<String> = list.entries.iter().map(line).collect();
    lines.join("\n")
}

pub(crate) fn to_entries(text: &str) -> Vec<Entry> {
    let line = |mut l: &str| {
        let mut out = String::new();
        while let Some(rest) = l.strip_prefix(LEVEL).or(l.strip_prefix('\t')) {
            out.push('\t');
            l = rest;
        }
        // One space more or less before a line is no level.
        out.extend(l.trim_start().chars().filter(|c| slide_char(*c)));
        out
    };
    let lines: Vec<String> = text.split('\n').map(line).collect();
    DiagramList::entries_of(&lines.join("\n"))
}

pub struct DiagramPane {
    deck: WeakEntity<SlidesView>,
    text: Entity<Prompt>,
    /// The list the pictures are of: only its levels matter.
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
    fn new(deck: &Entity<SlidesView>, cx: &mut Context<Self>) -> Self {
        let text = cx.new(|cx| Prompt::new("Type a list, a line for each part", cx).keeps_levels());
        let _watch = [
            cx.observe(&text, |this: &mut Self, _, cx| this.typed(cx)),
            cx.observe(deck, |this, _, cx| this.sync(cx)),
        ];
        let mut this = Self {
            deck: deck.downgrade(),
            text,
            form: Vec::new(),
            pictures: Vec::new(),
            _watch,
        };
        this.sync(cx);
        this
    }

    fn list(&self, cx: &App) -> Option<DiagramList> {
        let deck = self.deck.upgrade()?;
        deck.read(cx).editor.diagram().map(|d| d.1)
    }

    /// Shows the list of the diagram selected now: another one, or changed
    /// by an undo or on the slide.
    fn sync(&mut self, cx: &mut Context<Self>) {
        if let Some(list) = self.list(cx) {
            if to_entries(self.text.read(cx).text()) != list.entries {
                let text = to_lines(&list);
                self.text.update(cx, |t, cx| t.set_text(&text, cx));
            }
            let form: Vec<u8> = list.entries.iter().map(|e| e.level).collect();
            if form != self.form {
                self.pictures = Diagram::all()
                    .map(|kind| Preview::new(kind, &list.entries))
                    .collect();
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
        let Some(deck) = self.deck.upgrade() else {
            return;
        };
        deck.update(cx, |v, cx| {
            let Some((id, old)) = v.editor.diagram() else {
                return;
            };
            let mut list = old.clone();
            f(&mut list);
            if list == old {
                return;
            }
            if let Err(e) = v.editor.set_diagram(id, &list, typing) {
                eprintln!("the diagram could not be changed: {e}");
            }
            cx.notify();
        });
    }
}

impl Render for DiagramPane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = div().size_full().flex().flex_col().gap_3().px_3().pb_3();
        let body = body.text_size(gpx(13.)).text_color(rgb(theme::TEXT));
        let Some(list) = self.list(cx) else {
            return body
                .id("diagram-pane")
                .child(muted("Select a diagram to change its list."));
        };
        let undo = cx.listener(|this, a: &Undo, w, cx| {
            let _ = this.deck.update(cx, |v, cx| v.undo(a, w, cx));
        });
        let redo = cx.listener(|this, a: &Redo, w, cx| {
            let _ = this.deck.update(cx, |v, cx| v.redo(a, w, cx));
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
            groups.push(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(muted(g.label()))
                    .child(div().flex().flex_wrap().gap_1().children(tiles)),
            );
        }
        let colors = check("diagram-colors", "Many colors", list.many_colors);
        body.id("diagram-pane")
            .overflow_y_scroll()
            .child(
                div()
                    .key_context("SlideDiagram")
                    .on_action(undo)
                    .on_action(redo)
                    .flex_none()
                    .p_2()
                    .rounded_sm()
                    .border_1()
                    .border_color(rgb(theme::BORDER))
                    .bg(rgb(theme::SURFACE))
                    .child(self.text.clone()),
            )
            .child(muted(
                "Tab moves a line below the one before, Shift+Tab back.",
            ))
            .child(colors.on_click(cx.listener(|this, _, _, cx| {
                this.change(false, cx, |l| l.many_colors = !l.many_colors)
            })))
            .children(groups)
    }
}

impl SlidesView {
    /// Opens the pane; `fresh` is a new diagram, whose text the first letter
    /// typed replaces.
    pub(super) fn show_diagram(&mut self, fresh: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.editor.diagram().is_none() {
            return;
        }
        let deck = cx.entity();
        // The pane reads the presentation, which is being changed here.
        w.defer(cx, move |w, cx| {
            let view = cx.new(|cx| DiagramPane::new(&deck, cx));
            let text = view.read(cx).text.clone();
            pane::show(Pane::new(PANE, "Diagram", "network", view, cx), w, cx);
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
        let list = DiagramList {
            kind: Diagram::Tree,
            entries: list,
            many_colors: false,
        };
        assert_eq!(to_entries(&to_lines(&list)), list.entries);
    }
}
