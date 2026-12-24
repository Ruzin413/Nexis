//! The right-click menu of the slides: first the words to put in place of a
//! wrong one, then what one does most with what was clicked.

use std::rc::Rc;

use ed_model::slides::{TextLoc, TextPos};
use ed_render::Point;
use ed_ui::SlideCommand;
use ed_ui::actions::{
    Copy, Cut, InsertCommand, Paste, SectionCommand, SlidePageCommand, SlideReviewCommand,
    TableCommand,
};
use ed_ui::names::Named;
use ed_ui::prompt;
use ed_ui::theme::{self, rgb};
use gpui::{
    Action, AnyElement, Context, FocusHandle, Focusable, FontWeight, KeyDownEvent, MouseButton,
    MouseDownEvent, Pixels, SharedString, Window, anchored, deferred, div, prelude::*, px,
};

use super::spelling::{OpenMenu, Place};
use super::{NewSlideKey, SlidesView};
use crate::view::spell::Found;

type Does = Rc<dyn Fn(&mut SlidesView, &mut Window, &mut Context<SlidesView>)>;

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
    at: gpui::Point<Pixels>,
    lines: Vec<Line>,
    /// By the arrow keys.
    chosen: Option<usize>,
    focus: FocusHandle,
    /// What gets the keys again when the menu closes.
    back: FocusHandle,
}

/// More suggestions than these make the menu long and are hardly right.
const SUGGESTED: usize = 5;

fn item(
    name: impl Into<SharedString>,
    keys: &'static str,
    does: impl Fn(&mut SlidesView, &mut Window, &mut Context<SlidesView>) + 'static,
) -> Line {
    Line::Item {
        name: name.into(),
        keys,
        word: false,
        enabled: true,
        does: Rc::new(does),
    }
}

fn command(name: &'static str, keys: &'static str, command: SlideCommand) -> Line {
    item(name, keys, move |v, w, cx| {
        v.command(command.clone(), w, cx)
    })
}

fn when(mut line: Line, on: bool) -> Line {
    if let Line::Item { enabled, .. } = &mut line {
        *enabled = on;
    }
    line
}

/// What can be done about something wrong.
fn mending(place: Place, f: &Found, suggestions: Vec<String>) -> Vec<Line> {
    let mut out = vec![Line::Note(f.problem.message.to_string().into())];
    for s in suggestions.iter().take(SUGGESTED) {
        let (found, with) = (f.clone(), s.clone());
        out.push(Line::Item {
            name: f.label(s).into(),
            keys: "",
            word: true,
            enabled: true,
            does: Rc::new(move |v, w, cx| v.correct_word(place, &found, &with, w, cx)),
        });
    }
    if suggestions.is_empty() {
        out.push(Line::Note("No suggestions".into()));
    }
    out.push(Line::Rule);
    let found = f.clone();
    out.push(item("Ignore", "", move |v, _, cx| {
        v.ignore_once(place, &found, cx)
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

impl SlidesView {
    pub(super) fn right_click(
        &mut self,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        self.end_preview(window);
        if self.press.is_some() || self.inserting.take().is_some() || self.is_viewing_proposed() {
            return;
        }
        let Some(g) = self.geometry else { return };
        let at = self.local(ev.position);
        if self.editor.slide_count() == 0 {
            return;
        }
        let lines = if at.x < g.strip && self.outline.is_none() {
            let strip = self.strip(&g);
            let Some(i) = strip.thumb_at(at, self.strip_scroll) else {
                return;
            };
            self.strip_active = true;
            self.editor.go_to(i);
            self.followed = Some(i);
            self.slide_lines()
        } else if at.x < g.strip {
            if !self.in_outline() || self.editor.text_selection().is_none_or(|(a, h)| a == h) {
                self.outline_down(ev, at, window, cx);
                self.press = None;
            }
            match self.in_outline() {
                true => self.text_lines(),
                false => self.slide_lines(),
            }
        } else if g.sheet.is_some() {
            return;
        } else {
            self.leave_outline();
            self.strip_active = false;
            self.choose_under(g.to_slide(at));
            match (self.editing(), self.editor.selected_shapes().is_empty()) {
                (true, _) => self.text_lines(),
                (false, false) => self.shape_lines(),
                (false, true) => self.slide_lines(),
            }
        };
        self.changed(window, cx);
        self.open_menu(ev.position, lines, window, cx);
    }

    /// Puts the caret into the text at a point of the slide, or selects the
    /// shape there. What is selected already stays so.
    fn choose_under(&mut self, p: Point) {
        let scene = self.editor.scene(self.editor.current());
        let top = scene.as_ref().and_then(|s| s.shape_at(p, 2.0));
        let Some(id) = top.map(|b| b.id) else {
            self.editor.select_shapes(Vec::new());
            return;
        };
        if self.editor.selected_shapes().contains(&id) && !self.editing() {
            return;
        }
        match self.editor.text_under(p).filter(|t| self.on_text(*t)) {
            Some(t) if self.is_selected(t) => {}
            Some(t) => self.editor.edit_text_at(t),
            None => self.editor.select_shapes(vec![id]),
        }
    }

    /// A right click in the speaker notes.
    pub(super) fn notes_menu(
        &mut self,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        let Some(text) = self.notes.as_ref().map(|n| n.text.clone()) else {
            return;
        };
        let at = text.read(cx).place_under(ev.position);
        let selected = text.read(cx).selection();
        if !(selected.start <= at && at <= selected.end) || selected.is_empty() {
            text.update(cx, |t, cx| t.select(at..at, cx));
        }
        let some = !text.read(cx).selection().is_empty();
        let mut lines = Vec::new();
        if let Some((place, at)) = self.line_of_notes(at) {
            let here = |f: &Found| f.range.start <= at && at <= f.range.end;
            if let Some(f) = self.problems_in(place).into_iter().find(here) {
                lines = mending(place, &f, self.suggestions(&f));
            }
        }
        let press = |name: &'static str, keys, action: fn() -> Box<dyn Action>| {
            item(name, keys, move |_, w, cx| w.dispatch_action(action(), cx))
        };
        lines.extend([
            when(press("Cut", "Ctrl+X", || Box::new(prompt::Cut)), some),
            when(press("Copy", "Ctrl+C", || Box::new(prompt::Copy)), some),
            press("Paste", "Ctrl+V", || Box::new(prompt::Paste)),
        ]);
        self.open_menu(ev.position, lines, window, cx);
        if let Some(menu) = &mut self.spelling.menu {
            menu.back = text.focus_handle(cx);
        }
    }

    fn on_text(&self, t: TextPos) -> bool {
        let text = self.editor.presentation().text(t.loc);
        text.is_some_and(|b| b.paragraphs.iter().any(|p| !p.text.is_empty()))
    }

    fn is_selected(&self, t: TextPos) -> bool {
        let Some((a, h)) = self.editor.text_selection() else {
            return false;
        };
        let of = |p: TextPos| (p.para, p.offset);
        let (from, to) = (of(a).min(of(h)), of(a).max(of(h)));
        a.loc == t.loc && from != to && (from..=to).contains(&of(t))
    }

    /// The same from the keyboard, at the caret or the shape.
    pub(super) fn open_menu_key(
        &mut self,
        _: &OpenMenu,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(g) = self.geometry else { return };
        let lines = match (self.editing(), self.editor.selected_shapes().is_empty()) {
            (true, _) => self.text_lines(),
            (false, false) => self.shape_lines(),
            (false, true) => self.slide_lines(),
        };
        let at = match self.editing() {
            true => self.editor.bounds_utf16(0..0),
            false => self.selection_union(),
        };
        let at = at.and_then(|r| self.window_rect(r));
        let middle = gpui::point(px(g.slide.x + 40.0), px(g.slide.y + 40.0));
        let at = at.map_or(self.origin + middle, |b| b.bottom_left());
        self.open_menu(at, lines, window, cx);
    }

    fn clipboard_lines(&self, some: bool) -> Vec<Line> {
        vec![
            when(item("Cut", "Ctrl+X", |v, w, cx| v.cut(&Cut, w, cx)), some),
            when(
                item("Copy", "Ctrl+C", |v, w, cx| v.copy(&Copy, w, cx)),
                some,
            ),
            item("Paste", "Ctrl+V", |v, w, cx| v.paste(&Paste, w, cx)),
        ]
    }

    fn text_lines(&mut self) -> Vec<Line> {
        let mut lines = Vec::new();
        let Some((a, h)) = self.editor.text_selection() else {
            return lines;
        };
        let place: Place = (h.loc, h.para);
        let found = self.problems_in(place).into_iter();
        let here = |f: &Found| f.range.start <= h.offset && h.offset <= f.range.end;
        if let Some(f) = found.into_iter().find(here) {
            lines = mending(place, &f, self.suggestions(&f));
        }
        lines.extend(self.clipboard_lines(a != h));
        lines.push(Line::Rule);
        if let TextLoc { cell: Some(_), .. } = h.loc {
            let table = |name, t| command(name, "", SlideCommand::Table(t));
            lines.extend([
                table("Insert Row Above", TableCommand::RowAbove),
                table("Insert Row Below", TableCommand::RowBelow),
                table("Insert Column to the Left", TableCommand::ColumnLeft),
                table("Insert Column to the Right", TableCommand::ColumnRight),
                table("Delete Row", TableCommand::DeleteRow),
                table("Delete Column", TableCommand::DeleteColumn),
                Line::Rule,
            ]);
        }
        lines.push(item("Language...", "", |v, w, cx| v.ask_language(w, cx)));
        let link = command("Link...", "Ctrl+K", SlideCommand::EditLink);
        lines.push(when(link, self.editor.can_link()));
        lines.push(self.comment_line());
        lines
    }

    fn comment_line(&self) -> Line {
        let new = SlideCommand::Review(SlideReviewCommand::NewComment);
        when(command("New Comment", "", new), self.masters.is_none())
    }

    fn shape_lines(&mut self) -> Vec<Line> {
        let mut lines = self.clipboard_lines(true);
        let e = &self.editor;
        lines.extend([
            item("Duplicate", "Ctrl+D", |v, w, cx| {
                v.duplicate(&super::DuplicateKey, w, cx)
            }),
            Line::Rule,
            when(
                command("Group", "Ctrl+G", SlideCommand::Group),
                e.can_group(),
            ),
            when(
                command("Ungroup", "Ctrl+Shift+G", SlideCommand::Ungroup),
                e.can_ungroup(),
            ),
            command("Bring to Front", "", SlideCommand::BringToFront),
            command("Send to Back", "", SlideCommand::SendToBack),
            Line::Rule,
        ]);
        let link = command("Link...", "Ctrl+K", SlideCommand::EditLink);
        lines.push(when(link, e.can_link()));
        let action = SlideCommand::Place(InsertCommand::Action);
        lines.push(when(
            command("Action...", "", action),
            self.masters.is_none(),
        ));
        lines.push(self.comment_line());
        lines
    }

    fn slide_lines(&mut self) -> Vec<Line> {
        let can_delete = self.editor.slide_count() > 0;
        let master = self.masters.is_some();
        let new = match master {
            true => "Insert Layout",
            false => "New Slide",
        };
        let mut lines = vec![item("Paste", "Ctrl+V", |v, w, cx| v.paste(&Paste, w, cx))];
        lines.push(Line::Rule);
        lines.push(item(new, "Ctrl+M", |v, w, cx| {
            v.new_slide(&NewSlideKey, w, cx)
        }));
        lines.push(command("Duplicate", "", SlideCommand::Duplicate));
        lines.push(when(
            command("Delete", "", SlideCommand::Delete),
            can_delete,
        ));
        if master {
            return lines;
        }
        let hidden = self.editor.is_hidden(self.editor.current());
        let hide = match hidden {
            true => "Show in the Slide Show",
            false => "Hide in the Slide Show",
        };
        lines.push(command(hide, "", SlideCommand::Hide));
        lines.push(Line::Rule);
        let page = |p| SlideCommand::Page(p);
        let section = page(SlidePageCommand::Section(SectionCommand::Add));
        lines.push(command("Add Section...", "", section));
        let reset = page(SlidePageCommand::Reset);
        lines.push(command("Reset Slide", "", reset));
        lines.push(self.comment_line());
        lines
    }

    fn open_menu(
        &mut self,
        at: gpui::Point<Pixels>,
        lines: Vec<Line>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.spelling.menu = Some(Menu {
            at,
            lines,
            chosen: None,
            focus,
            back: self.focus.clone(),
        });
        cx.notify();
    }

    /// The key context: that of an open menu, which gets the arrows and Esc
    /// for itself.
    pub(super) fn keys(&self, usual: &'static str) -> &'static str {
        match self.spelling.menu {
            Some(_) => "SlideMenu",
            None => usual,
        }
    }

    fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(menu) = self.spelling.menu.take() {
            window.focus(&menu.back, cx);
            cx.notify();
        }
    }

    fn use_line(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let menu = self.spelling.menu.as_ref();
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
        let Some(menu) = &mut self.spelling.menu else {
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
            "escape" => self.close_menu(window, cx),
            _ => {}
        }
        cx.notify();
    }

    pub(super) fn render_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.spelling.menu.as_ref()?;
        let muted = rgb(theme::MUTED);
        let line = |(i, line): (usize, &Line)| match line {
            Line::Rule => div()
                .my_1()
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
                .id(("slide-menu", i))
                .named_as(gpui::Role::MenuItem, name.clone())
                .flex()
                .items_center()
                .gap_4()
                .px_3()
                .py_1()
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
            .id("slide-menu-list")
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
            .on_mouse_down_out(cx.listener(|v, _, w, cx| v.close_menu(w, cx)));
        let list = anchored().position(menu.at).snap_to_window().child(list);
        Some(deferred(list).with_priority(1).into_any_element())
    }
}
