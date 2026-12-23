//! The right-click menu of the Word page: first the words to put in place
//! of a wrong one, then what one does with text most.

use std::rc::Rc;

use ed_spell::Language;
use ed_ui::WordCommand;
use ed_ui::actions::{Copy, Cut, LayoutCommand, LayoutDialog, Paste, ReviewCommand, WordTable};
use ed_ui::names::Named;
use ed_ui::theme::{self, rgb};
use gpui::{
    AnyElement, Context, FocusHandle, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent,
    Pixels, Point, SharedString, Window, anchored, deferred, div, prelude::*, px,
};

use super::DocumentView;
use super::spell::Found;

type Does = Rc<dyn Fn(&mut DocumentView, &mut Window, &mut Context<DocumentView>)>;

enum Line {
    /// Words that only say something.
    Note(SharedString),
    Rule,
    Item {
        name: SharedString,
        keys: &'static str,
        /// A word to put into the text.
        word: bool,
        enabled: bool,
        does: Does,
    },
}

pub(super) struct Menu {
    at: Point<Pixels>,
    lines: Vec<Line>,
    /// By the arrow keys.
    chosen: Option<usize>,
    focus: FocusHandle,
}

/// More suggestions than these make the list long and are hardly right.
const SUGGESTED: usize = 5;

fn item(
    name: impl Into<SharedString>,
    keys: &'static str,
    does: impl Fn(&mut DocumentView, &mut Window, &mut Context<DocumentView>) + 'static,
) -> Line {
    Line::Item {
        name: name.into(),
        keys,
        word: false,
        enabled: true,
        does: Rc::new(does),
    }
}

fn command(name: &'static str, keys: &'static str, command: WordCommand) -> Line {
    item(name, keys, move |v, w, cx| v.word_command(command, w, cx))
}

fn when(mut line: Line, on: bool) -> Line {
    if let Line::Item { enabled, .. } = &mut line {
        *enabled = on;
    }
    line
}

/// What can be done about something wrong.
fn mending(f: &Found, suggestions: Vec<String>) -> Vec<Line> {
    let mut out = vec![Line::Note(f.problem.message.to_string().into())];
    for s in &suggestions {
        let (found, with) = (f.clone(), s.clone());
        out.push(Line::Item {
            name: f.label(s).into(),
            keys: "",
            word: true,
            enabled: true,
            does: Rc::new(move |v, w, cx| v.correct_word(&found, &with, w, cx)),
        });
    }
    if suggestions.is_empty() {
        out.push(Line::Note("No suggestions".into()));
    }
    out.push(Line::Rule);
    let found = f.clone();
    out.push(item("Ignore", "", move |v, _, cx| {
        v.ignore_once(&found, cx)
    }));
    let word = f.word.clone();
    if f.is_word() {
        let all = word.clone();
        out.push(item("Ignore All", "", move |v, _, cx| {
            v.ignore_all(&all, cx)
        }));
        out.push(item("Add to Dictionary", "", move |v, _, cx| {
            v.add_to_dictionary(&word, cx)
        }));
    } else {
        let kind = f.problem.kind;
        out.push(item("Do Not Check This Again", "", move |v, _, cx| {
            v.stop_checking(kind, cx)
        }));
    }
    out.push(Line::Rule);
    out
}

impl DocumentView {
    /// What the spelling suggests for something found.
    pub(super) fn suggestions(&self, f: &Found) -> Vec<String> {
        let mut all = f.problem.suggestions.clone();
        if all.is_empty() && f.is_word() {
            let checker = self.checker();
            all = checker.map_or(all, |c| c.0.suggest(&f.word, f.problem.language));
        }
        all.truncate(SUGGESTED);
        all
    }

    pub(super) fn right_click(
        &mut self,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = self.local(ev.position);
        let Some(e) = self.word_mut() else { return };
        e.end_trial();
        if let Some(object) = e.object_under(at) {
            e.select_object(object);
        } else {
            let place = e.place_at(at);
            if !e.is_selected(place) {
                e.click(at, false);
            }
        }
        self.selection_changed(window, cx);
        self.open_menu(ev.position, window, cx);
    }

    /// The same from the keyboard, at the caret.
    pub(super) fn menu_at_caret(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (origin, zoom) = (self.origin, self.zoom);
        let Some(e) = self.word_mut() else { return };
        let caret = e.caret_box();
        let below = gpui::point(px(caret.x * zoom), px((caret.y + caret.h) * zoom));
        self.open_menu(origin + below, window, cx);
    }

    fn open_menu(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.word() else { return };
        let mut lines = Vec::new();
        let caret = e.selection().head;
        let object = e.selected_object().is_some();
        let (can_edit, selected) = (e.can_edit(), e.has_selection());
        if !object && can_edit {
            let found = self.problems_in(caret.block).into_iter();
            let here = |f: &Found| f.range.start <= caret.offset && caret.offset <= f.range.end;
            if let Some(f) = found.into_iter().find(here) {
                lines = mending(&f, self.suggestions(&f));
            }
        }
        if !object && can_edit && e.change_here() {
            let review = |r| WordCommand::Review(r);
            lines.push(command("Accept Change", "", review(ReviewCommand::Accept)));
            lines.push(command("Reject Change", "", review(ReviewCommand::Reject)));
            lines.push(Line::Rule);
        }
        let some = selected || object;
        lines.push(when(
            item("Cut", "Ctrl+X", |v, w, cx| v.cut(&Cut, w, cx)),
            some && can_edit,
        ));
        lines.push(when(
            item("Copy", "Ctrl+C", |v, w, cx| v.copy(&Copy, w, cx)),
            some,
        ));
        lines.push(when(
            item("Paste", "Ctrl+V", |v, w, cx| v.paste(&Paste, w, cx)),
            can_edit,
        ));
        if !object {
            self.text_lines(can_edit, &mut lines);
        }
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.proof.menu = Some(Menu {
            at,
            lines,
            chosen: None,
            focus,
        });
        cx.notify();
    }

    /// The part of the menu that text has and pictures have not.
    fn text_lines(&self, can_edit: bool, lines: &mut Vec<Line>) {
        let Some(e) = self.word() else { return };
        if can_edit && e.table_state().is_some() {
            let table = |name, t| command(name, "", WordCommand::Table(t));
            lines.push(Line::Rule);
            lines.push(table("Insert Row Above", WordTable::RowAbove));
            lines.push(table("Insert Row Below", WordTable::RowBelow));
            lines.push(table("Insert Column to the Left", WordTable::ColumnLeft));
            lines.push(table("Insert Column to the Right", WordTable::ColumnRight));
            lines.push(table("Delete Rows", WordTable::DeleteRows));
            lines.push(table("Delete Columns", WordTable::DeleteColumns));
        }
        lines.push(Line::Rule);
        let english = |w: &str| w.chars().any(|c| c.is_ascii_alphabetic());
        if e.words_here().is_some_and(|w| english(&w.2)) {
            lines.push(command(
                "Synonyms",
                "Shift+F7",
                WordCommand::Review(ReviewCommand::Thesaurus),
            ));
        }
        if can_edit {
            let layout = WordCommand::Layout(LayoutCommand::Dialog(LayoutDialog::Paragraph));
            lines.push(command(
                "Language...",
                "",
                WordCommand::Review(ReviewCommand::Language),
            ));
            lines.push(command("Paragraph...", "", layout));
            lines.push(command("Link...", "Ctrl+K", WordCommand::Link));
        }
        lines.push(when(
            command(
                "New Comment",
                "Ctrl+Alt+M",
                WordCommand::Review(ReviewCommand::NewComment),
            ),
            e.can_comment(),
        ));
    }

    /// `true` if the menu was open.
    pub(super) fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let was = self.proof.menu.take().is_some();
        if was {
            window.focus(&self.focus, cx);
            cx.notify();
        }
        was
    }

    fn use_line(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let menu = self.proof.menu.as_ref();
        let line = menu.and_then(|m| m.lines.get(i));
        let Some(Line::Item {
            enabled: true,
            does,
            ..
        }) = line
        else {
            return;
        };
        let does = does.clone();
        self.close_menu(window, cx);
        does(self, window, cx);
    }

    fn menu_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = &mut self.proof.menu else {
            return;
        };
        cx.stop_propagation();
        let n = menu.lines.len();
        let can = |i: &usize| matches!(menu.lines[*i], Line::Item { enabled: true, .. });
        let now = menu.chosen;
        match ev.keystroke.key.as_str() {
            "down" => {
                let from = now.map_or(0, |i| i + 1);
                menu.chosen = (from..n).chain(0..from.min(n)).find(can);
            }
            "up" => {
                let to = now.unwrap_or(0);
                menu.chosen = (0..to).rev().chain((to..n).rev()).find(can);
            }
            "enter" | "space" => {
                if let Some(i) = now {
                    return self.use_line(i, window, cx);
                }
            }
            "escape" => {
                self.close_menu(window, cx);
            }
            _ => {}
        }
        cx.notify();
    }

    pub(super) fn render_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.proof.menu.as_ref()?;
        let muted = rgb(theme::MUTED);
        let line = |(i, line): (usize, &Line)| match line {
            Line::Rule => div()
                .my(px(3.))
                .h(px(1.))
                .bg(rgb(theme::BORDER))
                .into_any_element(),
            Line::Note(text) => div()
                .px_3()
                .py_1()
                .max_w(px(320.))
                .text_size(px(12.))
                .text_color(muted)
                .child(text.clone())
                .into_any_element(),
            Line::Item {
                name,
                keys,
                word,
                enabled,
                ..
            } => div()
                .id(("word-menu", i))
                .named_as(gpui::Role::MenuItem, name.clone())
                .flex()
                .items_center()
                .gap_4()
                .px_3()
                .py(px(1.))
                .rounded_sm()
                .when(*word, |d| d.font_weight(FontWeight::SEMIBOLD))
                .when(menu.chosen == Some(i), |d| d.bg(rgb(theme::HOVER)))
                .map(|d| match enabled {
                    true => d.cursor_pointer().hover(|d| d.bg(rgb(theme::HOVER))),
                    false => d.text_color(muted),
                })
                .child(div().flex_1().whitespace_nowrap().child(name.clone()))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(muted)
                        .child(SharedString::from(*keys)),
                )
                .on_click(cx.listener(move |v, _, w, cx| v.use_line(i, w, cx)))
                .into_any_element(),
        };
        let lines: Vec<AnyElement> = menu.lines.iter().enumerate().map(line).collect();
        let list = div()
            .id("word-menu-list")
            .track_focus(&menu.focus)
            .on_key_down(cx.listener(Self::menu_key))
            .occlude()
            .min_w(px(220.))
            .max_h(px(620.))
            .overflow_y_scroll()
            .p_1()
            .rounded_md()
            .border_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::SURFACE))
            .shadow_lg()
            .text_size(px(13.))
            .text_color(rgb(theme::TEXT))
            .children(lines)
            .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
            .on_mouse_down_out(cx.listener(|v, _, w, cx| {
                v.close_menu(w, cx);
            }));
        let list = anchored().position(menu.at).snap_to_window().child(list);
        Some(deferred(list).with_priority(1).into_any_element())
    }
}

/// The language of a word for the thesaurus.
pub(super) fn english_of(cx: &gpui::App) -> Language {
    let speller = cx.try_global::<super::spell_words::Speller>();
    speller.map_or(Language::EnglishUs, |s| s.chosen().english)
}
